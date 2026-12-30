// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

use super::*;
use core::num::NonZeroU16;

#[derive(Clone, Copy)]
pub(super) struct File {
    pub(super) first: u32,
    pub(super) size: u32,
    // Every record ends at or beyond HEADER, including the synthetic root.
    // Keep Option<File> as small as File on the embedded targets.
    start: u16,
    end: NonZeroU16,
}

const _: () = assert!(SIZE <= u16::MAX as u32);

impl File {
    fn end(self) -> usize {
        self.end.get() as usize
    }
    pub(super) fn len(self) -> usize {
        self.end() - self.start as usize
    }
}

pub(crate) struct Catalog {
    // First byte changed by the transaction (zero for a clean catalog).
    pub(super) dirty: usize,
    pub(super) until: usize,
    pub(super) bytes: [u8; SIZE as usize],
    pub(super) end: usize,
}

impl Catalog {
    pub(super) fn empty() -> Self {
        Self {
            bytes: [0; SIZE as usize],
            dirty: 0,
            until: 0,
            end: HEADER,
        }
    }

    #[inline(always)]
    pub(super) fn inline(&self, f: File) -> &[u8] {
        if f.first == INLINE {
            &self.bytes[f.end() - f.size as usize..f.end()]
        } else {
            &[]
        }
    }

    #[inline(never)]
    fn changed(&mut self, at: usize, until: usize) {
        if self.dirty == 0 || at < self.dirty {
            self.dirty = at;
        }
        self.until = self.until.max(until);
    }

    // Same-size records can stay in place. Keep only the span from
    // the first changed byte through the last, including across groups.
    #[inline(never)]
    pub(super) fn patch(&mut self, file: File, data: &[u8]) -> bool {
        if file.first != INLINE || file.size as usize != data.len() {
            return false;
        }
        for (i, &byte) in (file.end() - data.len()..).zip(data) {
            if self.bytes[i] != byte {
                self.changed(i, i + 1);
                self.bytes[i] = byte;
            }
        }
        true
    }

    #[inline(never)]
    pub(super) fn next(&self, pos: &mut usize) -> Result<Option<(&[u8], File)>> {
        if *pos == self.end {
            return Ok(None);
        }
        let bytes = &self.bytes[*pos..self.end];
        if bytes.len() < 7 {
            return Err(Error::Corrupt);
        }
        let size = word(bytes);
        let first = u16::from_le_bytes([bytes[4], bytes[5]]) as u32;
        let n = 7 + bytes[6] as usize;
        let len = if first == INLINE { size as usize } else { 0 };
        if n > bytes.len()
            || len > bytes.len() - n
            || (first > MASK
                && first < DIR
                && !extent(first)
                && size > PAYLOAD.saturating_sub(data_offset(first)))
        {
            return Err(Error::Corrupt);
        }
        let start = *pos;
        *pos += n + len;
        Ok(Some((
            &bytes[7..n],
            File {
                first,
                size,
                start: start as u16,
                end: NonZeroU16::new(*pos as u16).ok_or(Error::Corrupt)?,
            },
        )))
    }

    #[inline(never)]
    pub(super) fn find(&self, path: &[u8]) -> Result<File> {
        if path == b"/" {
            return Ok(File {
                first: DIR,
                size: 0,
                start: HEADER as u16,
                end: NonZeroU16::new(HEADER as u16).unwrap(),
            });
        }
        let mut pos = HEADER;
        while let Some((name, file)) = self.next(&mut pos)? {
            if path == name {
                return Ok(file);
            }
        }
        Err(Error::NotFound)
    }

    pub(super) fn directory(&self, path: &[u8]) -> Result<()> {
        if self.find(path)?.first != DIR {
            return Err(Error::NotDirectory);
        }
        Ok(())
    }

    pub(super) fn detach(&mut self, old: Option<File>) {
        if let Some(old) = old {
            self.changed(old.start as usize, SIZE as usize);
            self.bytes
                .copy_within(old.end()..self.end, old.start as usize);
            self.end -= old.len();
        }
    }
    fn room(&self, path: &[u8]) -> Result<usize> {
        self.bytes
            .len()
            .checked_sub(self.end + 7 + path.len())
            .ok_or(Error::NoSpace)
    }
    fn append(&mut self, path: &[u8], first: u32, size: u32, inline: &[u8]) -> Result<()> {
        self.replace(path, None, first, size, inline)
    }
    #[inline(never)]
    pub(super) fn replace(
        &mut self,
        path: &[u8],
        old: Option<File>,
        first: u32,
        size: u32,
        inline: &[u8],
    ) -> Result<()> {
        // Linked files and extents have fixed-length metadata.
        // Leave the path and the rest of the catalog untouched.
        let start = if let Some(f) = old
            && f.first < DIR
            && first < DIR
        {
            f.start as usize
        } else {
            self.detach(old);
            if inline.len() > self.room(path)? {
                return Err(Error::NoSpace);
            }
            self.end
        };
        let row = &mut self.bytes[start..];
        row[..4].copy_from_slice(&size.to_le_bytes());
        row[4..6].copy_from_slice(&(first as u16).to_le_bytes());
        if start != self.end {
            self.changed(start, start + 6);
            return Ok(());
        }
        row[6] = path.len() as u8;
        row[7..7 + path.len()].copy_from_slice(path);
        self.end += 7 + path.len();
        self.bytes[self.end..self.end + inline.len()].copy_from_slice(inline);
        self.end += inline.len();
        self.changed(start, SIZE as usize);
        Ok(())
    }

    #[inline(never)]
    pub(crate) fn get_inline(&self, path: &str) -> Result<Option<&[u8]>> {
        match self.find(path.as_bytes()) {
            Ok(f) if f.first == INLINE => Ok(Some(self.inline(f))),
            Ok(_) => Err(Error::Corrupt),
            Err(Error::NotFound) => Ok(None),
            Err(e) => Err(e),
        }
    }

    #[inline(never)]
    pub(crate) fn set_inline(&mut self, name: &'static str, data: Option<&[u8]>) -> Result<()> {
        let path = name.as_bytes();
        match self.find(path) {
            Ok(f) if f.first != INLINE => return Err(Error::Corrupt),
            Ok(f) => {
                if let Some(bytes) = data
                    && self.patch(f, bytes)
                {
                    return Ok(());
                }
                self.detach(Some(f));
            }
            Err(Error::NotFound) => (),
            Err(e) => return Err(e),
        }
        if let Some(bytes) = data {
            self.ensure_parent(path)?;
            self.append(path, INLINE, bytes.len() as u32, bytes)?;
        }
        Ok(())
    }

    #[inline(never)]
    pub(super) fn ensure_parent(&mut self, path: &[u8]) -> Result<()> {
        let parent = parent(path);
        match self.directory(parent) {
            Err(Error::NotFound) => self.append(parent, DIR, 0, &[]),
            result => result,
        }
    }

    pub(super) fn user_capacity(&self) -> Result<usize> {
        let mut reserve = crate::sys::settings::CATALOG_BYTES;
        let mut pos = HEADER;
        while let Some((name, file)) = self.next(&mut pos)? {
            if settings_path(name) {
                reserve = reserve.saturating_sub(file.len());
            }
        }
        Ok((self.bytes.len() - self.end).saturating_sub(reserve))
    }

    pub(super) fn user_room(&self, path: &[u8], reclaim: usize) -> Result<usize> {
        (self.user_capacity()? + reclaim)
            .checked_sub(7 + path.len())
            .ok_or(Error::NoSpace)
    }
}
pub(super) fn child<'a>(parent: &[u8], name: &'a [u8]) -> Option<&'a [u8]> {
    let rest = if parent == b"/" {
        name
    } else {
        name.strip_prefix(parent)?
    };
    rest.strip_prefix(b"/")
}

type Visitor<'a> = dyn FnMut(&[u8], File, &mut Device, &Catalog) -> Result<bool> + 'a;

pub(super) fn walk(path: &str, generation: u32, skip: u32, visit: &mut Visitor<'_>) -> Result<u32> {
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
                if n >= skip && !visit(part, f, &mut v.dev, cat)? {
                    break;
                }
                n += 1;
            }
        }
        Ok(v.generation)
    })
}

#[inline(never)]
pub(super) fn parent(path: &[u8]) -> &[u8] {
    &path[..path.iter().rposition(|&b| b == b'/').unwrap().max(1)]
}
