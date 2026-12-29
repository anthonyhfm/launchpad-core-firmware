// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister
use super::*;

pub(super) fn file_reader<'a>(dev: &'a mut Device, cat: &'a Catalog, file: File) -> Reader<'a> {
    Reader {
        dev,
        inline: if file.first == INLINE {
            &cat.bytes[file.end - file.size as usize..file.end]
        } else {
            &[]
        },
        block: file.first,
        left: file.size,
        offset: 0,
        crc: !0,
        error: None,
    }
}

impl Reader<'_> {
    pub(crate) fn remaining(&self) -> usize {
        self.left as usize
    }
    pub(crate) fn xip(&self) -> Option<usize> {
        #[cfg(any(feature = "launchpad-pro", feature = "launchpad-mk2"))]
        if extent(self.block) {
            return Some(XIP_BASE + ((self.block - XIP) * SIZE) as usize);
        }
        None
    }
    pub(crate) fn exact(&mut self, out: &mut [u8]) -> Result<()> {
        if self.read(out)? != out.len() {
            return Err(Error::Corrupt);
        }
        Ok(())
    }
}

impl File {
    fn blocks(self) -> u32 {
        if self.first >= DIR {
            0
        } else {
            self.size
                .div_ceil(if extent(self.first) { SIZE } else { PAYLOAD })
        }
    }
}
impl Free {
    fn run(&self, need: u32) -> (u32, u32) {
        let (mut current, mut best, mut start) = (0, 0, 0);
        for i in 0..COUNT {
            if self.bits[(i / 32) as usize] & (1 << (i % 32)) != 0 {
                current = 0;
                continue;
            }
            current += 1;
            if current > best {
                best = current;
                start = i + 1 - current;
            }
            if best >= need {
                break;
            }
        }
        (start, best)
    }
}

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
            capacity: COUNT * SIZE,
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
            let k = [
                b"/apps/".as_slice(),
                b"/data/",
                b"/novation-components/",
                b"/palettes/",
                b"/settings/",
            ]
            .iter()
            .position(|prefix| name.starts_with(prefix))
            .unwrap_or(5);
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

pub(crate) fn stat(path: &str) -> Result<(u32, Item)> {
    access(path, |v, c| {
        Ok((v.generation, item(c.find(path.as_bytes())?)))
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
        visit(name, item(file))
    })
}

// Read file prefixes or a selected file during the same catalog traversal.
// A nested read_stream would try to acquire the already borrowed volume.
pub(crate) fn visit_files(
    path: &str,
    mut visit: impl FnMut(&[u8], &mut Reader<'_>) -> bool,
) -> Result<()> {
    walk(path, 0, 0, &mut |name, file, dev, catalog| {
        file.first == DIR || visit(name, &mut file_reader(dev, catalog, file))
    })
    .map(|_| ())
}

#[inline(never)]
fn walk(
    path: &str,
    generation: u32,
    skip: u32,
    visit: &mut dyn FnMut(&[u8], File, &mut Device, &Catalog) -> bool,
) -> Result<u32> {
    access(path, |v, cat| {
        if generation != 0 && generation != v.generation {
            return Err(Error::Stale);
        }
        cat.directory(path.as_bytes())?;
        let mut pos = HEADER;
        let mut n = 0;
        while let Some((name, f)) = cat.next(&mut pos)? {
            if let Some(part) = child(path.as_bytes(), name)
                && !part.contains(&b'/')
            {
                if n >= skip && !visit(part, f, &mut v.dev, cat) {
                    break;
                }
                n += 1;
            }
        }
        Ok(v.generation)
    })
}

pub(crate) struct Plan {
    free: Free,
    dst: u32,
    first: u32,
    size: u32,
    pub blocks: u32,
    pub spare: u32,
    pub replacing: bool,
    generation: u32,
}

fn prepare(cat: &mut Catalog, path: &[u8]) -> Result<bool> {
    let old = match cat.find(path) {
        Ok(f) if f.first == DIR => return Err(Error::IsDirectory),
        Ok(f) => Some(f),
        Err(Error::NotFound) => None,
        Err(e) => return Err(e),
    };
    cat.detach(old);
    // Create the namespace root in the same commit, never during PREFLIGHT.
    if path.starts_with(b"/apps/") {
        cat.ensure_parent(path)?;
    } else {
        cat.ensure_parent(b"/data/file")?;
        cat.directory(&path[..path.iter().rposition(|&b| b == b'/').unwrap()])?;
    }
    cat.user_room(path)?;
    Ok(old.is_some())
}

#[inline(never)]
pub(crate) fn preflight(path: &str, size: u32) -> Result<Plan> {
    writable()?;
    let app = path.starts_with("/apps/");
    if !app && !path.starts_with("/data/") {
        return Err(Error::InvalidPath);
    }
    let xip = INTERNAL && app;
    if xip && !(1..=8192).contains(&size) {
        return Err(Error::TooLarge);
    }
    access(path, |v, cat| {
        let replacing = prepare(cat, path.as_bytes())?;
        let mut free = v.free;
        let blocks = size.div_ceil(if xip { SIZE } else { PAYLOAD });
        if free.count <= blocks {
            return Err(Error::NoSpace);
        }
        let spare = free.count - blocks - 1;
        let mut first = INLINE;
        if xip {
            let (start, n) = free.run(blocks);
            if n < blocks {
                return Err(Error::Fragmented);
            }
            for i in 0..blocks {
                free.claim(start + i)?;
            }
            first = XIP + start;
        }
        let dst = free.take()?;
        Ok(Plan {
            first,
            free,
            dst,
            size,
            blocks,
            spare,
            replacing,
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
    block: u32,
    block_crc: u32,
    crc: u32,
    pub offset: u32,
}

impl Drop for Upload {
    fn drop(&mut self) {
        UPLOADING.store(false, Ordering::Relaxed);
    }
}
impl Upload {
    #[inline(never)]
    pub(crate) fn begin(path: &str, size: u32) -> Result<Self> {
        let plan = preflight(path, size)?;
        let mut buf = [0; 127];
        buf[..path.len()].copy_from_slice(path.as_bytes());
        UPLOADING.store(true, Ordering::Relaxed);
        Ok(Self {
            plan,
            path: buf,
            len: path.len() as u8,
            block: INLINE,
            block_crc: !0,
            crc: !0,
            offset: 0,
        })
    }

    pub(crate) fn path(&self) -> &str {
        core::str::from_utf8(&self.path[..self.len as usize]).unwrap()
    }

    #[inline(never)]
    pub(crate) fn push(&mut self, mut bytes: &[u8]) -> Result<()> {
        let mut session = Session::mounted()?;
        let v = session.volume()?;
        if v.generation != self.plan.generation {
            return Err(Error::Stale);
        }
        let n = bytes.len() as u32;
        if n == 0
            || n > self.plan.size - self.offset
            || (n % 4 != 0 && self.offset + n != self.plan.size)
        {
            return Err(Error::Bounds);
        }
        self.crc = update_crc(self.crc, bytes);
        let xip = extent(self.plan.first);
        let payload = if xip { SIZE } else { PAYLOAD };
        while !bytes.is_empty() {
            let at = self.offset % payload;
            let len = bytes.len().min((payload - at) as usize);
            let part = &bytes[..len];
            if at == 0 {
                let next = if xip {
                    // A raw extent must never impersonate a catalog during
                    // root scanning, even before its upload is committed.
                    if part.starts_with(b"ROOT") {
                        return Err(Error::Corrupt);
                    }
                    self.plan.first - XIP + self.offset / SIZE
                } else {
                    self.plan.free.take()?
                };
                if !xip {
                    if self.block == INLINE {
                        self.plan.first = next;
                    } else {
                        finish_block(&mut v.dev, self.block, !self.block_crc, next)?;
                    }
                }
                v.dev.erase(next)?;
                self.block = next;
                self.block_crc = !0;
            }
            if !xip {
                self.block_crc = update_crc(self.block_crc, part);
            }
            v.dev
                .program(self.block, at + if xip { 0 } else { HEADER as u32 }, part)?;
            self.offset += len as u32;
            bytes = &bytes[len..];
        }
        Ok(())
    }

    #[inline(never)]
    pub(crate) fn commit(
        self,
        expected: u32,
        verify: impl FnOnce(&str, &mut Reader<'_>) -> Result<()>,
    ) -> Result<()> {
        if self.offset != self.plan.size || !self.crc != expected {
            return Err(Error::Corrupt);
        }
        let path = self.path();
        access(path, |v, cat| {
            if v.generation != self.plan.generation {
                return Err(Error::Stale);
            }
            if extent(self.plan.first) {
                if self.offset % 2 != 0 {
                    v.dev.program(self.block, 0, &[])?;
                }
            } else if self.block != INLINE {
                finish_block(&mut v.dev, self.block, !self.block_crc, INLINE)?;
            }
            prepare(cat, path.as_bytes())?;
            cat.append(path.as_bytes(), self.plan.first, self.offset, &[])?;
            let mut reader = file_reader(&mut v.dev, cat, cat.find(path.as_bytes())?);
            verify(path, &mut reader)?;
            cat.publish(v, self.plan.dst, &mut || {})
        })
    }
}

// Cache only the chain position, never a borrow into the catalog. A new
// generation or a seek invalidates it. Sequential READ is linear in file size.
#[derive(Default)]
pub(crate) struct ReadCursor {
    generation: u32,
    first: u32,
    pos: u32,
    block: u32,
    offset: u32,
    crc: u32,
}

impl ReadCursor {
    #[inline(never)]
    pub(crate) fn read(
        &mut self,
        path: &str,
        generation: u32,
        pos: u32,
        out: &mut [u8],
    ) -> Result<usize> {
        access(path, |v, cat| {
            if generation != v.generation {
                return Err(Error::Stale);
            }
            let f = cat.find(path.as_bytes())?;
            if f.first == DIR {
                return Err(Error::IsDirectory);
            }
            if pos > f.size {
                return Err(Error::Bounds);
            }
            let mut r = file_reader(&mut v.dev, cat, f);
            if f.first == INLINE {
                r.inline = &r.inline[pos as usize..];
                r.left -= pos;
            } else if extent(f.first) {
                r.offset = pos;
                r.left -= pos;
            } else if self.generation == generation && self.first == f.first && self.pos == pos {
                r.block = self.block;
                r.offset = self.offset;
                r.crc = self.crc;
                r.left -= pos;
            } else {
                let mut skip = pos;
                while skip >= PAYLOAD {
                    r.block = link(r.dev, r.block)?.0;
                    r.left -= PAYLOAD;
                    skip -= PAYLOAD;
                }
                while skip != 0 {
                    let n = (skip as usize).min(out.len());
                    r.exact(&mut out[..n])?;
                    skip -= n as u32;
                }
            }
            let n = r.read(out)?;
            *self = Self {
                generation,
                first: f.first,
                pos: pos + n as u32,
                block: r.block,
                offset: r.offset,
                crc: r.crc,
            };
            Ok(n)
        })
    }
}
