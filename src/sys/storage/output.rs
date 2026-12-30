// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

use super::*;

// On NOR, copy one logical page per program. The smaller internal
// devices work in halfwords and have less room on the stack.
const SCRATCH: usize = if INTERNAL { 128 } else { STEP as usize };

// A writer accepts a single pass over the input. Matching bytes remain in
// the previous file until a difference forces us to copy them. A matching
// run of whole DATA blocks at EOF can keep its existing links. This works
// across both callback boundaries and separate USB upload requests.
pub(super) struct Output {
    pub free: Free,
    pub first: u32,
    pub offset: u32,
    written: u32,
    block: u32,
    crc: u32,
    // Source cursor for comparison and start of the deferred run.
    source: u32,
    size: u32,
    check: u32,
    tail: u32,
}

// No borrow or stack buffer lives across USB messages.
pub struct Writer<'a> {
    dev: &'a mut Device,
    cursor: &'a mut u32,
    poll: &'a mut dyn FnMut(),
    inline: &'a [u8],
    out: &'a mut Output,
    error: Option<Error>,
}

impl Output {
    pub fn new(free: Free, first: u32, old: Option<File>) -> Self {
        let source = old.map_or(DIR, |f| f.first);
        Self {
            free,
            first,
            offset: 0,
            written: 0,
            block: INLINE,
            crc: !0,
            source,
            size: old.map_or(0, |f| f.size),
            check: !0,
            tail: source,
        }
    }

    pub fn writer<'a>(
        &'a mut self,
        v: &'a mut Volume,
        inline: &'a [u8],
        poll: &'a mut dyn FnMut(),
    ) -> Writer<'a> {
        Writer {
            dev: &mut v.dev,
            cursor: &mut v.free.cursor,
            poll,
            inline,
            out: self,
            error: None,
        }
    }

    pub fn unchanged(&self) -> bool {
        self.source != DIR && self.offset == self.size && self.written == 0
    }

    pub fn inline_source(&self) -> bool {
        self.source == INLINE && self.size > self.offset
    }

    pub fn seal(&self, dev: &mut Device) -> Result<()> {
        if extent(self.first) {
            if !self.offset.is_multiple_of(2) {
                dev.program(self.block, 0, &[])?;
            }
        } else if self.block != INLINE {
            let next = if self.written == self.offset {
                INLINE
            } else {
                self.tail
            };
            finish_block(dev, self.block, !self.crc, next)?;
        }
        Ok(())
    }
}

impl Writer<'_> {
    // Program only bytes already known to belong in fresh blocks.
    #[inline(never)]
    fn put(&mut self, mut data: &[u8]) -> Result<()> {
        let o = &mut *self.out;
        let xip = extent(o.first);
        let payload = if xip { SIZE } else { PAYLOAD };
        while !data.is_empty() {
            let at = o.written % payload;
            let n = data.len().min((payload - at) as usize);
            let part = &data[..n];
            if at == 0
                && o.block == INLINE
                && !xip
                && o.first != INLINE
                && self.dev.blank(o.first & MASK, o.first >> 12, self.poll)?
            {
                // The old record and this new record occupy disjoint
                // pages. Nothing changes in the catalog before commit.
                o.block = o.first;
            } else if at == 0 {
                let next = if xip {
                    // A raw extent must never impersonate a catalog.
                    if part.starts_with(b"ROOT") {
                        return Err(Error::Corrupt);
                    }
                    o.first - XIP + o.written / SIZE
                } else {
                    let next = o.free.data()?;
                    if o.block == INLINE {
                        o.first = next;
                    } else {
                        finish_block(self.dev, o.block, !o.crc, next)?;
                    }
                    next
                };
                // Even an aborted or rejected upload must move the
                // search on. No flash write is needed for an abort.
                *self.cursor = next;
                self.dev.erase_with(next, self.poll)?;
                o.block = next;
                o.crc = !0;
            }
            if !xip {
                o.crc = update_crc(o.crc, part);
            }
            self.dev.program_with(
                o.block & MASK,
                data_offset(o.block) + at + if xip { 0 } else { HEADER as u32 },
                part,
                self.poll,
            )?;
            o.written += n as u32;
            data = &data[n..];
        }
        Ok(())
    }

    fn source(&mut self, block: u32, at: u32, buf: &mut [u8]) -> Result<()> {
        read_data(self.dev, self.inline, block, at, buf)?;
        (self.poll)();
        Ok(())
    }

    // Only verified bytes preceding the current fragment are deferred.
    #[inline(never)]
    fn replay(&mut self, buf: &mut [u8]) -> Result<()> {
        while self.out.written < self.out.offset {
            let at = self.out.written;
            let block = self.out.tail;
            let payload = if extent(block) { SIZE } else { PAYLOAD };
            // The first NOR page also contains the sector and DATA headers.
            let limit =
                if FIRST_PAGE_PREFIX != 0 && at == 0 && (MASK + 1..DIR).contains(&self.out.first) {
                    STEP - HEADER as u32
                } else if !INTERNAL && at.is_multiple_of(payload) {
                    PAYLOAD % STEP
                } else {
                    buf.len() as u32
                };
            let n = (self.out.offset - at)
                .min(payload - at % payload)
                .min(limit);
            let part = &mut buf[..n as usize];
            self.source(block, at, part)?;
            self.put(part)?;
            if block < DIR && !extent(block) && self.out.written.is_multiple_of(PAYLOAD) {
                self.out.tail = link(self.dev, block)?.0;
            }
        }
        Ok(())
    }

    #[inline(never)]
    fn consume(&mut self, mut data: &[u8]) -> Result<()> {
        let mut buf = [0; SCRATCH];
        while !data.is_empty() {
            let at = self.out.offset;
            if at >= self.out.size {
                self.replay(&mut buf)?;
                self.out.tail = INLINE;
                self.put(data)?;
                self.out.offset += data.len() as u32;
                break;
            }
            let block = self.out.source;
            let payload = if extent(block) { SIZE } else { PAYLOAD };
            let n = (self.out.size - at)
                .min(payload - at % payload)
                .min(data.len() as u32);
            let part = &data[..n as usize];
            let end = at + n;
            // A linked suffix can start only at a block boundary. Raw
            // executable extents must stay contiguous on internal flash.
            let mut equal = self.out.written == 0
                || (block < DIR && !extent(block) && self.out.written.is_multiple_of(PAYLOAD));
            if equal {
                let mut pos = at;
                for chunk in part.chunks(buf.len()) {
                    let bytes = &mut buf[..chunk.len()];
                    self.source(block, pos, bytes)?;
                    if chunk != bytes {
                        equal = false;
                        break;
                    }
                    pos += chunk.len() as u32;
                }
            }
            if block < DIR && !extent(block) {
                if equal {
                    self.out.check = update_crc(self.out.check, part);
                }
                if end.is_multiple_of(PAYLOAD) || end == self.out.size {
                    let (next, crc) = link(self.dev, block)?;
                    if (end == self.out.size) != (next == INLINE) {
                        return Err(Error::Corrupt);
                    }
                    equal &= !self.out.check == crc;
                    self.out.source = next;
                    self.out.check = !0;
                }
            }
            if !equal {
                self.replay(&mut buf)?;
                self.put(part)?;
                self.out.tail = self.out.source;
            }
            self.out.offset = end;
            data = &data[n as usize..];
        }
        Ok(())
    }

    pub fn write(&mut self, data: &[u8]) -> Result<()> {
        if let Some(e) = self.error {
            return Err(e);
        }
        let result = self.consume(data);
        self.error = result.err();
        result
    }

    pub(super) fn finish(&mut self) -> Result<()> {
        if let Some(e) = self.error {
            return Err(e);
        }
        if self.out.offset != self.out.size {
            self.replay(&mut [0; SCRATCH])?;
            self.out.tail = INLINE;
        }
        self.out.seal(self.dev)
    }
}

fn finish_block(dev: &mut Device, block: u32, crc: u32, next: u32) -> Result<()> {
    let mut h = [0; HEADER];
    h[..4].copy_from_slice(&DATA.to_le_bytes());
    h[4..8].copy_from_slice(&crc.to_le_bytes());
    h[8..12].copy_from_slice(&next.to_le_bytes());
    h[12..].copy_from_slice(&(!next).to_le_bytes());
    dev.program(block & MASK, data_offset(block), &h)
}
