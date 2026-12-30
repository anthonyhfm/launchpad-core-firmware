// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

use super::*;

// Comparison and streaming use the same source addressing. For DATA chains
// the writer has a file offset, whereas the reader has a block offset.
#[inline(never)]
pub(super) fn read_data(
    dev: &mut Device,
    inline: &[u8],
    block: u32,
    at: u32,
    buf: &mut [u8],
) -> Result<()> {
    if block == INLINE {
        buf.copy_from_slice(&inline[at as usize..at as usize + buf.len()]);
        Ok(())
    } else if extent(block) {
        dev.read(block - XIP + at / SIZE, at % SIZE, buf)
    } else {
        dev.read(
            block & MASK,
            data_offset(block) + HEADER as u32 + at % PAYLOAD,
            buf,
        )
    }
}

#[inline(never)]
pub(super) fn link(dev: &mut Device, block: u32) -> Result<(u32, u32)> {
    let h = dev.header(block & MASK, block >> 12)?;
    let next = word(&h[8..]);
    if word(&h) != DATA || word(&h[12..]) != !next || (next >= COUNT && next != INLINE) {
        return Err(Error::Corrupt);
    }
    Ok((next, word(&h[4..])))
}

pub struct Reader<'a> {
    dev: &'a mut Device,
    inline: &'a [u8],
    block: u32,
    left: u32,
    offset: u32,
    crc: u32,
    error: Option<Error>,
}
impl Reader<'_> {
    pub fn read(&mut self, data: &mut [u8]) -> Result<usize> {
        if let Some(e) = self.error {
            return Err(e);
        }
        let result = self.read_chunk(data);
        self.error = result.err();
        result
    }

    fn read_chunk(&mut self, data: &mut [u8]) -> Result<usize> {
        let n = data.len().min(self.left as usize);
        let mut out = &mut data[..n];
        while !out.is_empty() {
            let linked = self.block != INLINE && !extent(self.block);
            let room = if linked {
                PAYLOAD - self.offset
            } else {
                SIZE - self.offset % SIZE
            };
            let count = out.len().min(room as usize);
            let (buf, rest) = out.split_at_mut(count);
            read_data(self.dev, self.inline, self.block, self.offset, buf)?;
            out = rest;
            self.offset += count as u32;
            self.left -= count as u32;
            if !linked {
                continue;
            }
            self.crc = update_crc(self.crc, buf);
            if self.offset == PAYLOAD || self.left == 0 {
                let (next, crc) = link(self.dev, self.block)?;
                if crc != !self.crc || ((self.left == 0) != (next == INLINE)) {
                    return Err(Error::Corrupt);
                }
                self.block = next;
                self.crc = !0;
                self.offset = 0;
            }
        }
        Ok(n)
    }
}

#[inline(never)]
pub(super) fn file_reader<'a>(dev: &'a mut Device, cat: &'a Catalog, file: File) -> Reader<'a> {
    Reader {
        dev,
        inline: cat.inline(file),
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

pub fn read_stream<T>(path: &str, f: impl FnOnce(&mut Reader<'_>) -> Result<T>) -> Result<T> {
    let mut once = Some(f);
    access(path, |v, cat| {
        let file = cat.find(path.as_bytes())?;
        if file.first == DIR {
            return Err(Error::IsDirectory);
        }
        let mut reader = file_reader(&mut v.dev, cat, file);
        let value = once.take().unwrap()(&mut reader)?;
        reader.error.map_or(Ok(value), Err)
    })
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
            // Seeking uses the output slice as scratch. An empty read
            // validates the position but does not advance the cursor.
            if out.is_empty() {
                return Ok(0);
            }
            let mut r = file_reader(&mut v.dev, cat, f);
            if f.first == INLINE || extent(f.first) {
                r.offset = pos;
            } else if self.generation == generation && self.first == f.first && self.pos == pos {
                r.block = self.block;
                r.offset = self.offset;
                r.crc = self.crc;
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
            r.left = f.size - pos;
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
