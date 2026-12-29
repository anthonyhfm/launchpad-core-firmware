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
pub(super) const LEGACY: &[u32] = &[0x0801_e000];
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

    // Old CoreFW updated only the settings bytes, preserving neighbours
    // left by previous firmware. Save those bytes before reusing any page.
    // Block zero is checked separately against the first catalog before erase.
    pub fn prepare_format(&self, out: &mut [u8]) -> Result<usize> {
        let bytes = self.flash.bytes();
        let used = crate::sys::settings::valid_wire_len(&bytes[LEGACY_OFFSET..]).unwrap_or(0);
        // A missing root must never turn a damaged filesystem into a
        // new volume just because the old settings page is still intact.
        for block in bytes.chunks_exact(SIZE as usize) {
            if matches!(&block[..4], b"ROOT" | b"DATA")
                || matches!(&block[8..16], b"littlefs" | b"CoreLFS1" | b"coreFS01")
            {
                return Err(Error::UnknownMedia);
            }
        }
        let mut end = 0;
        for range in [
            SIZE as usize..LEGACY_OFFSET,
            LEGACY_OFFSET + used..bytes.len(),
        ] {
            let mut pos = range.start;
            while pos < range.end {
                if bytes[pos] == 0xff {
                    pos += 1;
                    continue;
                }
                if used == 0 {
                    return Err(Error::UnknownMedia);
                }
                let start = pos;
                while pos < range.end && bytes[pos] != 0xff {
                    pos += 1;
                }
                // Little-endian volume offset, length, then a run of non-FF bytes.
                let n = pos - start;
                let run = out.get_mut(end..end + 4 + n).ok_or(Error::UnknownMedia)?;
                run[..2].copy_from_slice(&(start as u16).to_le_bytes());
                run[2..4].copy_from_slice(&(n as u16).to_le_bytes());
                run[4..].copy_from_slice(&bytes[start..pos]);
                end += run.len();
            }
        }
        Ok(end)
    }

    pub fn check_initial_root(&self, body: &[u8]) -> Result<()> {
        let first = &self.flash.bytes()[..SIZE as usize];
        #[cfg(feature = "launchpad-pro")]
        if crc32(&first[..STOCK_LEN]) == STOCK_CRC && first[STOCK_LEN..].iter().all(|&b| b == 0xff)
        {
            return Ok(());
        }
        if first.iter().all(|&b| b == 0xff) {
            return Ok(());
        }
        if crate::sys::settings::valid_wire_len(&self.flash.bytes()[LEGACY_OFFSET..]).is_none() {
            return Err(Error::UnknownMedia);
        }
        // A reset can interrupt the first catalog write. Only retry if
        // every programmed byte matches the expected prefix, ROOT last.
        let written = first[..4].iter().any(|&b| b != 0xff);
        if first[4 + body.len()..].iter().any(|&b| b != 0xff)
            || (written && &first[4..4 + body.len()] != body)
        {
            return Err(Error::UnknownMedia);
        }
        let (actual, expected) = if written {
            (&first[..4], b"ROOT".as_slice())
        } else {
            (&first[4..4 + body.len()], body)
        };
        let prefix = actual.iter().rposition(|&b| b != 0xff).map_or(0, |i| i + 1);
        if actual[..prefix] != expected[..prefix] {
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
