// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

use super::*;

#[inline(never)]
pub(super) fn placement(old: Option<File>, size: u32) -> u32 {
    if let Some(f) = old
        && f.first < DIR
        && !extent(f.first)
        && size != 0
        && f.size <= PAYLOAD
    {
        let start = data_offset(f.first) + FIRST_PAGE_PREFIX;
        let page = (start + HEADER as u32 + f.size).div_ceil(STEP);
        let next = (f.first & MASK) | (page << 12);
        if size <= PAYLOAD.saturating_sub(data_offset(next)) {
            return next;
        }
    }
    INLINE
}

impl Catalog {
    #[inline(never)]
    pub(super) fn allocation(
        &self,
        dev: &mut Device,
        root: u32,
        poll: &mut dyn FnMut(),
    ) -> Result<Free> {
        let mut free = Free::empty(root);
        #[cfg(feature = "launchpad-pro-mk3")]
        {
            free.bits = dev.reserved;
            free.count -= dev.reserved_count;
        }
        free.claim(root)?;
        let mut pos = HEADER;
        while let Some((_, file)) = self.next(&mut pos)? {
            if file.first >= DIR {
                continue;
            }
            if extent(file.first) {
                if file.size == 0 || file.size > 8192 {
                    return Err(Error::Corrupt);
                }
                #[cfg(feature = "launchpad-mk2")]
                if physical(file.first - XIP) + file.size.div_ceil(SIZE) > COUNT {
                    return Err(Error::Corrupt);
                }
                for i in 0..file.size.div_ceil(SIZE) {
                    free.claim(file.first - XIP + i)?;
                }
                continue;
            }
            let mut block = file.first;
            for _ in 0..file.size.div_ceil(PAYLOAD) {
                free.claim(block & MASK)?;
                block = link(dev, block)?.0;
                // With 64 full projects, a catalog publish follows over
                // 800 links. Poll even though each individual read is short.
                if cfg!(feature = "launchpad-pro-mk3") {
                    poll();
                }
            }
            if block != INLINE {
                return Err(Error::Corrupt);
            }
        }
        if free.count == 0 {
            return Err(Error::NoSpace);
        }
        Ok(free)
    }
}

const WORDS: usize = COUNT.div_ceil(32) as usize;
#[derive(Clone, Copy)]
pub(super) struct Free {
    bits: [u32; WORDS],
    pub(super) cursor: u32,
    pub(super) count: u32,
}
impl Free {
    pub(super) fn empty(cursor: u32) -> Self {
        Self {
            bits: [0; WORDS],
            cursor,
            count: COUNT,
        }
    }

    pub(super) fn release(&mut self, index: u32) {
        self.bits[(index / 32) as usize] &= !(1 << (index % 32));
        self.count += 1;
    }

    #[inline(never)]
    pub(super) fn claim(&mut self, index: u32) -> Result<()> {
        if index >= COUNT {
            return Err(Error::Corrupt);
        }
        let word = &mut self.bits[(index / 32) as usize];
        let bit = 1 << (index % 32);
        if *word & bit != 0 {
            return Err(Error::Corrupt);
        }
        *word |= bit;
        self.count -= 1;
        Ok(())
    }
    // A replacement always leaves room to roll over a full catalog.
    pub(super) fn data(&mut self) -> Result<u32> {
        if self.count <= 1 {
            Err(Error::NoSpace)
        } else {
            self.take()
        }
    }
    #[inline(never)]
    pub(super) fn take(&mut self) -> Result<u32> {
        if self.count == 0 {
            return Err(Error::NoSpace);
        }
        loop {
            self.cursor = (self.cursor + 1) % COUNT;
            if self.claim(self.cursor).is_ok() {
                return Ok(self.cursor);
            }
        }
    }
}

impl File {
    pub(super) fn blocks(self) -> u32 {
        if self.first >= DIR {
            0
        } else {
            self.size
                .div_ceil(if extent(self.first) { SIZE } else { PAYLOAD })
        }
    }
}
impl Free {
    pub(super) fn reserve_extent(&mut self, blocks: u32) -> Result<u32> {
        let (start, n) = self.run(blocks);
        if n < blocks {
            return Err(Error::Fragmented);
        }
        for i in 0..blocks {
            self.claim(start + i)?;
        }
        self.cursor = start + blocks - 1;
        Ok(XIP + start)
    }

    pub(super) fn run(&self, need: u32) -> (u32, u32) {
        let (mut current, mut best, mut start) = (0, 0, 0);
        for i in 0..COUNT {
            // Executable apps must occupy physically contiguous flash.
            #[cfg(feature = "launchpad-mk2")]
            if physical(i) == 0 {
                current = 0;
            }
            if self.bits[(i / 32) as usize] & (1 << (i % 32)) != 0 {
                current = 0;
                continue;
            }
            current += 1;
            if current > best {
                best = current;
                start = i + 1 - current;
            }
            // Prefer a fitting extent after the last allocation. If
            // none fits there, the longest earlier run is still usable.
            if current >= need && i + 1 - need > self.cursor {
                return (i + 1 - need, need);
            }
        }
        (start, best)
    }
}
