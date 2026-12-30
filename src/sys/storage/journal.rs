// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

use super::*;

// Keep each commit marker on one page. On X and Mini each physical
// page has 240 usable bytes. Internal flash only needs halfword alignment.
fn aligned(end: usize) -> usize {
    let mask = if INTERNAL { 1 } else { 15 };
    (end + mask) & !mask
}

impl Catalog {
    // The base and subsequent entries have a 16-byte header. The low
    // half gives the end of the changed range and the PATCH flag. The
    // high half gives its start. Zero marks a legacy root,
    // which must never receive an append invisible to older firmware.
    #[inline(never)]
    pub(super) fn load(&mut self, v: &mut Volume) -> Result<()> {
        let mount = v.tail == 0;
        let limit = if mount { SIZE as usize } else { v.tail };
        let b = &mut self.bytes[..limit];
        v.dev.read(v.root, 0, b)?;
        let mut pos = 0;
        let mut generation: u32 = 0;
        let mut cursor = v.root;
        while pos + HEADER <= limit {
            let h = &b[pos..];
            if word(h) != ROOT {
                // A failed program can leave a partly written marker.
                // Never append over such a tail, even after a reset.
                if word(h) & ROOT != ROOT {
                    return Err(Error::Corrupt);
                }
                break;
            }
            // The base generation orders sectors. Each append advances
            // exactly one generation. Bind the checksum to its position
            // and spend the redundant word on the allocation cursor.
            let field = word(&h[8..]);
            let seed = !generation;
            if pos == 0 {
                generation = !field;
                if generation == 0 || (mount && generation != v.generation) {
                    return Err(Error::Corrupt);
                }
            } else {
                cursor = field;
                generation = generation.checked_add(1).ok_or(Error::Corrupt)?;
            }
            let len = word(&h[12..]) as usize;
            let end = len & (PATCH - 1);
            let start = len >> 16;
            let split = if start == 0 { HEADER } else { start };
            if !(HEADER..=self.end).contains(&split)
                || end < split
                || end - split > h.len() - HEADER
                || cursor >= COUNT
                || (pos != 0 && start == 0)
            {
                return Err(Error::Corrupt);
            }
            let n = HEADER + end - split;
            if !update_crc(seed, &h[8..n]) != word(&h[4..]) {
                return Err(Error::Corrupt);
            }
            // The reconstructed catalog cannot grow past the physical
            // end of this entry. No second catalog or heap is needed.
            if pos != 0 {
                b.copy_within(pos + HEADER..pos + n, split);
            }
            if len & PATCH == 0 {
                self.end = end;
            } else if pos == 0 || end > self.end {
                return Err(Error::Corrupt);
            }
            pos = aligned(pos + n);
            if start == 0 {
                pos = limit;
                break;
            }
        }
        if generation == 0 || (!mount && generation != v.generation) {
            return Err(Error::Corrupt);
        }
        if mount {
            v.generation = generation;
            v.free.cursor = cursor;
            v.tail = if b[pos..].iter().all(|&x| x == 0xff) {
                pos
            } else {
                limit
            };
        }
        Ok(())
    }

    fn destination(&self, v: &Volume, free: &mut Free) -> Result<u32> {
        if v.tail + HEADER + self.until.min(self.end) - self.dirty <= SIZE as usize {
            Ok(v.root)
        } else {
            free.take()
        }
    }

    pub(super) fn commit(
        &mut self,
        v: &mut Volume,
        dst: u32,
        cursor: u32,
        poll: &mut dyn FnMut(),
    ) -> Result<()> {
        let generation = v.generation.checked_add(1).ok_or(Error::TooLarge)?;
        let append = dst == v.root && v.generation != 0;
        let (off, split, end) = if append {
            (v.tail, self.dirty, self.until.min(self.end))
        } else {
            (0, HEADER, self.end)
        };
        let len = (split << 16) | end | if end < self.end { PATCH } else { 0 };
        // The allocation walk has finished. Reuse the 16 bytes just
        // before the changed range for the journal header.
        let b = &mut self.bytes[split - HEADER..end];
        let field = if append { cursor } else { !generation };
        b[8..12].copy_from_slice(&field.to_le_bytes());
        b[12..16].copy_from_slice(&(len as u32).to_le_bytes());
        let crc = !update_crc(if append { !v.generation } else { !0 }, &b[8..]);
        b[4..8].copy_from_slice(&crc.to_le_bytes());
        if append {
            // Seal before touching flash. A failed operation may have
            // programmed part of this space without publishing ROOT.
            v.tail = SIZE as usize;
            #[cfg(any(feature = "launchpad-pro", feature = "launchpad-mk2"))]
            v.dev.discard_pending();
        } else {
            v.free.cursor = dst;
            v.dev.erase_with(dst, poll)?;
        }
        v.dev.program_with(dst, off as u32 + 4, &b[4..], poll)?;
        if let Err(e) = v.dev.program(dst, off as u32, &ROOT.to_le_bytes()) {
            MOUNTED.store(false, Ordering::Relaxed);
            return Err(e);
        }
        v.tail = aligned(off + b.len());
        v.root = dst;
        v.generation = generation;
        Ok(())
    }

    #[inline(never)]
    pub(super) fn publish_inline(&mut self, v: &mut Volume, poll: &mut dyn FnMut()) -> Result<()> {
        if self.dirty != 0 {
            let mut free = v.free;
            // Only the Pro MK3 can have thousands of links. Avoid
            // scanning them for an update that cannot change any of them.
            if cfg!(feature = "launchpad-pro-mk3") {
                let dst = self.destination(v, &mut free)?;
                if dst != v.root {
                    #[cfg(feature = "launchpad-pro-mk3")]
                    v.dev.check_writable(v.root)?;
                    free.release(v.root);
                }
                self.commit(v, dst, free.cursor, poll)?;
                v.free = free;
            } else {
                self.publish(v, &mut free, poll)?;
            }
        }
        Ok(())
    }

    pub(super) fn publish(
        &mut self,
        v: &mut Volume,
        free: &mut Free,
        poll: &mut dyn FnMut(),
    ) -> Result<()> {
        let dst = self.destination(v, free)?;
        let mut map = self.allocation(&mut v.dev, dst, poll)?;
        map.cursor = free.cursor;
        self.commit(v, dst, free.cursor, poll)?;
        v.free = map;
        Ok(())
    }
}
// Read each candidate through a single copy of the root check.
#[inline(never)]
pub(super) fn scan_root(v: &mut Volume, block: u32) -> Result<()> {
    let h = v.dev.header(block, 0)?;
    if word(&h) == ROOT && !word(&h[8..]) > v.generation {
        v.root = block;
        v.generation = !word(&h[8..]);
    }
    Ok(())
}
