// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister
use super::*;

pub(crate) struct Usage {
    pub generation: u32,
    pub capacity: u32,
    pub available: u32,
    pub reserved: u32,
    pub catalog_free: u32,
    pub contiguous: u32,
    // apps, data, components, palettes, settings, other, catalog
    pub allocated: [u32; 7],
    pub logical: [u32; 7],
}

pub(crate) fn usage() -> Result<Usage> {
    access("/", |v, cat| {
        let mut u = Usage {
            generation: v.generation,
            capacity: v.capacity(),
            available: (v.free.count - 1) * SIZE,
            reserved: SIZE,
            catalog_free: cat.user_capacity()? as u32,
            contiguous: if INTERNAL {
                v.free.run(COUNT).1.min(v.free.count - 1) * SIZE
            } else {
                0
            },
            allocated: [0; 7],
            logical: [0; 7],
        };
        u.allocated[6] = SIZE;
        u.logical[6] = cat.end as u32;
        let mut pos = HEADER;
        while let Some((name, f)) = cat.next(&mut pos)? {
            let k = namespace(name);
            u.allocated[k] += f.blocks() * SIZE;
            u.logical[k] += f.size;
            if f.first == INLINE {
                u.logical[6] -= f.size;
            }
        }
        Ok(u)
    })
}

pub(crate) struct Item {
    pub size: u32,
    pub allocated: u32,
    pub flags: u8,
}
fn item(f: File) -> Item {
    Item {
        size: f.size,
        allocated: f.blocks() * SIZE,
        flags: if f.first == DIR {
            1
        } else if f.first == INLINE {
            2
        } else if extent(f.first) {
            4
        } else {
            0
        },
    }
}

// Read metadata and payload under one catalog generation. A directory has no CRC.
pub(crate) fn stat(path: &str) -> Result<(u32, Item, u32)> {
    access(path, |v, cat| {
        let file = cat.find(path.as_bytes())?;
        let mut crc = !0;
        if file.first != DIR {
            let mut reader = file_reader(&mut v.dev, cat, file);
            let mut buf = [0; 128];
            while reader.remaining() != 0 {
                let n = reader.read(&mut buf)?;
                crc = update_crc(crc, &buf[..n]);
            }
        }
        Ok((v.generation, item(file), !crc))
    })
}

// A cursor counts immediate children. A zero generation starts a new listing.
pub(crate) fn page(
    path: &str,
    generation: u32,
    skip: u32,
    mut visit: impl FnMut(&[u8], Item) -> bool,
) -> Result<u32> {
    walk(path, generation, skip, &mut |name, file, _, _| {
        Ok(visit(name, item(file)))
    })
}

// Read file prefixes or a selected file during the same catalog traversal.
// A nested read_stream would try to acquire the already borrowed volume.
pub(crate) fn visit_files(
    path: &str,
    mut visit: impl FnMut(&[u8], &mut Reader<'_>) -> bool,
) -> Result<()> {
    walk(path, 0, 0, &mut |name, file, dev, catalog| {
        Ok(file.first == DIR || visit(name, &mut file_reader(dev, catalog, file)))
    })
    .map(|_| ())
}

pub(crate) struct Plan {
    out: Output,
    size: u32,
    pub blocks: u32,
    pub spare: u32,
    pub replacing: bool,
    generation: u32,
}

fn prepare(cat: &mut Catalog, path: &[u8]) -> Result<Option<File>> {
    match cat.find(path) {
        Ok(f) if f.first == DIR => return Err(Error::IsDirectory),
        Ok(f) => return Ok(Some(f)),
        Err(Error::NotFound) => (),
        Err(e) => return Err(e),
    }
    // Create the namespace root in the same commit, never during PREFLIGHT.
    if namespace(path) == APPS {
        cat.ensure_parent(path)?;
    } else {
        cat.ensure_parent(b"/data/file")?;
        cat.directory(parent(path))?;
    }
    cat.user_room(path, 0)?;
    Ok(None)
}

pub(crate) fn preflight(path: &str, size: u32) -> Result<Plan> {
    writable()?;
    let xip = match namespace(path.as_bytes()) {
        APPS => INTERNAL,
        DATA_FILES => false,
        _ => return Err(Error::InvalidPath),
    };
    if xip && !(1..=8192).contains(&size) {
        return Err(Error::TooLarge);
    }
    access(path, |v, cat| {
        let old = prepare(cat, path.as_bytes())?;
        let mut free = v.free;
        let blocks = size.div_ceil(if xip { SIZE } else { PAYLOAD });
        if free.count <= blocks {
            return Err(Error::NoSpace);
        }
        let spare = free.count - blocks - 1;
        let first = if xip {
            free.reserve_extent(blocks)?
        } else {
            placement(old, size)
        };
        Ok(Plan {
            out: Output::new(
                free,
                first,
                old.filter(|f| f.size == size && extent(f.first) == xip),
            ),
            size,
            blocks,
            spare,
            replacing: old.is_some(),
            generation: v.generation,
        })
    })
}

// Only the free bitmap and current block state live between USB messages.
// No session or borrow of the volume survives an ACK.
pub(crate) struct Upload {
    plan: Plan,
    path: [u8; 127],
    len: u8,
    crc: u32,
}

impl Drop for Upload {
    fn drop(&mut self) {
        UPLOADING.store(false, Ordering::Relaxed);
    }
}

#[inline(never)]
fn upload_path(path: &[u8; 127], len: u8) -> &str {
    core::str::from_utf8(&path[..len as usize]).unwrap()
}

impl Upload {
    pub(crate) fn begin(path: &str, size: u32) -> Result<Self> {
        let plan = preflight(path, size)?;
        let mut buf = [0; 127];
        buf[..path.len()].copy_from_slice(path.as_bytes());
        UPLOADING.store(true, Ordering::Relaxed);
        Ok(Self {
            plan,
            path: buf,
            len: path.len() as u8,
            crc: !0,
        })
    }

    pub(crate) fn path(&self) -> &str {
        upload_path(&self.path, self.len)
    }

    pub(crate) fn offset(&self) -> u32 {
        self.plan.out.offset
    }

    pub(crate) fn push(&mut self, bytes: &[u8]) -> Result<()> {
        let n = bytes.len() as u32;
        let left = self.plan.size - self.offset();
        if n == 0 || n > left || (!n.is_multiple_of(4) && n != left) {
            return Err(Error::Bounds);
        }
        self.crc = update_crc(self.crc, bytes);
        let plan = &mut self.plan;
        let was_inline = plan.out.inline_source();
        let mut push = |v: &mut Volume, inline: &[u8]| {
            if v.generation != plan.generation {
                return Err(Error::Stale);
            }
            plan.out.writer(v, inline, &mut || {}).write(bytes)
        };
        if was_inline {
            let path = upload_path(&self.path, self.len);
            with_catalog(path, &mut |v, cat| {
                push(v, cat.get_inline(path)?.ok_or(Error::Corrupt)?)
            })
        } else {
            push(Session::mounted()?.volume()?, &[])
        }
    }

    pub(crate) fn commit(
        mut self,
        expected: u32,
        verify: impl FnOnce(&str, &mut Reader<'_>) -> Result<()>,
    ) -> Result<()> {
        if self.offset() != self.plan.size || !self.crc != expected {
            return Err(Error::Corrupt);
        }
        let path = upload_path(&self.path, self.len);
        edit(path, |v, cat| {
            let plan = &mut self.plan;
            if v.generation != plan.generation {
                return Err(Error::Stale);
            }
            let same = plan.out.unchanged();
            if !same {
                plan.out.seal(&mut v.dev)?;
                let old = prepare(cat, path.as_bytes())?;
                cat.replace(path.as_bytes(), old, plan.out.first, plan.size, &[])?;
            }
            let mut reader = file_reader(&mut v.dev, cat, cat.find(path.as_bytes())?);
            verify(path, &mut reader)?;
            if same {
                Ok(())
            } else {
                cat.publish(v, &mut plan.out.free, &mut || {})
            }
        })
    }
}
