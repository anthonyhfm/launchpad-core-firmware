// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

#[cfg(feature = "launchpad-pro")]
use super::fs::crc32;
use super::{Error, Result};
#[cfg(feature = "launchpad-mk2")]
use crate::driver::launchpad_mk2::flash::{END, Flash, PAGE, START};
#[cfg(feature = "launchpad-pro")]
use crate::driver::launchpad_pro::flash::{END, Flash, PAGE, START};

pub(crate) type Bus = Flash;
pub(super) const XIP_BASE: usize = START as usize;
pub(super) const SIZE: u32 = PAGE * 2;
pub(super) const COUNT: u32 = (END - START) / SIZE;
const _: () = assert!(COUNT * SIZE == END - START);
#[cfg(feature = "launchpad-mk2")]
pub(super) const LEGACY: &[u32] = &[];
#[cfg(feature = "launchpad-pro")]
pub(super) const LEGACY: &[u32] = &[0x0801_e000];
#[cfg(feature = "launchpad-pro")]
const LEGACY_OFFSET: usize = (LEGACY[0] - START) as usize;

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
    Ok(block * SIZE + offset)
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

    #[cfg(feature = "launchpad-mk2")]
    pub fn legacy(&self, _: u32, _: &mut [u8]) -> Result<()> {
        Err(Error::Unsupported)
    }

    #[cfg(feature = "launchpad-pro")]
    pub fn legacy(&self, addr: u32, data: &mut [u8]) -> Result<()> {
        if !self.ready || addr != LEGACY[0] {
            return Err(Error::Bounds);
        }
        let src = self.flash.bytes()[LEGACY_OFFSET..]
            .get(..data.len())
            .ok_or(Error::Bounds)?;
        data.copy_from_slice(src);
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

    pub fn header(&self, block: u32) -> Result<[u8; 16]> {
        let mut bytes = [0; 16];
        self.read(block, 0, &mut bytes)?;
        Ok(bytes)
    }

    #[cfg(feature = "launchpad-mk2")]
    pub fn prepare_format(&self) -> Result<()> {
        // Other firmware may have used the top 16 KiB for presets.
        if self.flash.bytes().iter().any(|&b| b != 0xff) {
            return Err(Error::UnknownMedia);
        }
        Ok(())
    }

    #[cfg(feature = "launchpad-pro")]
    pub fn prepare_format(&self) -> Result<()> {
        let (lower, legacy) = self.flash.bytes().split_at(LEGACY_OFFSET);
        let (stock, gap) = lower.split_at(STOCK_LEN);
        let used = crate::sys::settings::valid_wire_len(legacy).unwrap_or(0);
        if !legacy[used..].iter().all(|&b| b == 0xff)
            || !gap.iter().all(|&b| b == 0xff)
            || !(stock.iter().all(|&b| b == 0xff) || crc32(stock) == STOCK_CRC)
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

    pub fn erase(&mut self, block: u32) -> Result<()> {
        if !self.ready {
            return Err(Error::WrongChip);
        }
        let base = address(block, 0, SIZE as usize)?;
        self.pending = None;
        self.flash.erase_page(base)?;
        self.flash.erase_page(base + PAGE)
    }

    #[inline(never)]
    pub fn program(&mut self, block: u32, off: u32, mut data: &[u8]) -> Result<()> {
        if !self.ready {
            return Err(Error::WrongChip);
        }
        let mut pos = address(block, off, data.len())?;
        if let Some((prev, low)) = self.pending.take() {
            let high = if off == 0 && prev / SIZE == block {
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
