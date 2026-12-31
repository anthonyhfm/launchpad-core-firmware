// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use super::fs::crc32;
use super::{Error, Result};
#[cfg(feature = "launchpad-mk2")]
use crate::driver::launchpad_mk2::flash::{END, Flash, PAGE, START};
#[cfg(feature = "launchpad-pro")]
use crate::driver::launchpad_pro::flash::{END, Flash, PAGE, START};

pub(crate) type Bus = Flash;
// Preserve the original eight logical blocks at 0x0801c000. The reclaimed
// code area follows them logically, so existing catalogs need no rewrite.
pub(super) fn physical(block: u32) -> u32 {
    #[cfg(feature = "launchpad-mk2")]
    let block = (block + (0x0801_c000 - START) / SIZE) % COUNT;
    block
}

pub(super) fn xip_address(block: u32) -> usize {
    (START + physical(block) * SIZE) as usize
}
pub(super) const SIZE: u32 = PAGE * 2;
pub(super) const STEP: u32 = PAGE;
pub(super) const FIRST_PAGE_PREFIX: u32 = 0;
pub(super) const COUNT: u32 = (END - START) / SIZE;
const _: () = assert!(COUNT * SIZE == END - START);
const OLD_SETTINGS: usize = (0x0801_e000 - START) as usize;

#[cfg(feature = "launchpad-pro")]
const STOCK_LEN: usize = (0x0801_bc80 - START) as usize;
#[cfg(feature = "launchpad-pro")]
const STOCK_CRC: u32 = 0x984b_3bd0;

pub(super) struct Device {
    flash: Flash,
    ready: bool,
    pending: Option<(u32, u8)>,
}

fn address(block: u32, offset: u32, len: usize) -> Result<u32> {
    if block >= COUNT || offset >= SIZE || len > (SIZE - offset) as usize {
        return Err(Error::Bounds);
    }
    Ok(physical(block) * SIZE + offset)
}

// Recognize only the old record's footprint before formatting. The optional
// extension was one byte on Pro and two on MK2. No values are imported.
fn old_record_len(bytes: &[u8]) -> usize {
    const BASE: usize = 10 + 7 + 3 * 384;
    const EXTENDED: usize = BASE + 1 + cfg!(feature = "launchpad-mk2") as usize;
    const _: () = assert!(OLD_SETTINGS + EXTENDED <= (END - START) as usize);
    if !bytes.starts_with(b"COREFW") {
        return 0;
    }
    let stored = u32::from_le_bytes(bytes[6..10].try_into().unwrap());
    for end in [EXTENDED, BASE] {
        if crc32(&bytes[10..end]) == stored {
            return end;
        }
    }
    0
}

impl Device {
    pub fn new(flash: Flash) -> Self {
        Self {
            flash,
            ready: false,
            pending: None,
        }
    }

    pub fn probe(&mut self) -> Result<()> {
        self.ready = false;
        self.flash.probe()?;
        self.ready = true;
        Ok(())
    }

    pub fn read(&self, block: u32, off: u32, data: &mut [u8]) -> Result<()> {
        if !self.ready {
            return Err(Error::WrongChip);
        }
        let start = address(block, off, data.len())? as usize;
        data.copy_from_slice(&self.flash.bytes()[start..start + data.len()]);
        Ok(())
    }

    pub fn header(&self, block: u32, page: u32) -> Result<[u8; 16]> {
        let mut bytes = [0; 16];
        self.read(block, page * PAGE, &mut bytes)?;
        Ok(bytes)
    }

    // A verified settings record is disposable. Never load its contents or
    // authorize erasing unrelated bytes elsewhere in the partition.
    pub fn prepare_format(&self) -> Result<()> {
        let bytes = self.flash.bytes();
        #[cfg(feature = "launchpad-mk2")]
        let start = 0;
        #[cfg(feature = "launchpad-pro")]
        let start = if crc32(&bytes[..STOCK_LEN]) == STOCK_CRC {
            STOCK_LEN
        } else {
            0
        };
        let old = &bytes[OLD_SETTINGS..];
        let used = old_record_len(old);
        if bytes[start..OLD_SETTINGS]
            .iter()
            .chain(&old[used..])
            .any(|&b| b != 0xff)
        {
            return Err(Error::UnknownMedia);
        }
        Ok(())
    }

    pub fn check_mounted(&self) -> Result<()> {
        #[cfg(feature = "launchpad-pro")]
        if crc32(&self.flash.bytes()[..STOCK_LEN]) == STOCK_CRC {
            return Err(Error::UnknownMedia);
        }
        Ok(())
    }

    pub fn blank(&mut self, block: u32, start: u32, _poll: &mut dyn FnMut()) -> Result<bool> {
        self.discard_pending();
        let base = address(block, start * PAGE, PAGE as usize)? as usize;
        Ok(self.flash.bytes()[base..base + PAGE as usize]
            .iter()
            .all(|&b| b == 0xff))
    }

    pub fn discard_pending(&mut self) {
        self.pending = None;
    }

    pub fn erase_with(&mut self, block: u32, poll: &mut dyn FnMut()) -> Result<()> {
        if !self.ready {
            return Err(Error::WrongChip);
        }
        let base = address(block, 0, SIZE as usize)?;
        self.pending = None;
        self.flash.erase_page(base)?;
        poll();
        self.flash.erase_page(base + PAGE)?;
        poll();
        Ok(())
    }

    // The F103 runs from this same flash bank. Keep the uninterruptible
    // parts short and let MIDI run between groups of halfword writes.
    pub fn program_with(
        &mut self,
        block: u32,
        mut off: u32,
        data: &[u8],
        poll: &mut dyn FnMut(),
    ) -> Result<()> {
        address(block, off, data.len())?;
        for chunk in data.chunks(32) {
            self.program(block, off, chunk)?;
            off += chunk.len() as u32;
            poll();
        }
        Ok(())
    }

    #[inline(never)]
    pub fn program(&mut self, block: u32, off: u32, mut data: &[u8]) -> Result<()> {
        if !self.ready {
            return Err(Error::WrongChip);
        }
        let mut pos = address(block, off, data.len())?;
        if let Some((prev, low)) = self.pending.take() {
            let high = if pos <= prev && prev / SIZE == physical(block) {
                0xff
            } else if pos == prev + 1 && !data.is_empty() {
                pos += 1;
                let b = data[0];
                data = &data[1..];
                b
            } else {
                return Err(Error::Bounds);
            };
            self.flash.program(prev, &[low, high])?;
        }
        if pos & 1 != 0 {
            return Err(Error::Bounds);
        }
        let even = data.len() & !1;
        if even != 0 {
            self.flash.program(pos, &data[..even])?;
        }
        if let Some(&low) = data.get(even) {
            self.pending = Some((pos + even as u32, low));
        }
        Ok(())
    }
}
