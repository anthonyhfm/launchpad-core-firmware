// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use super::{Error, Result};
use crate::driver::common::storage::ExtFlash;

pub(crate) type Bus = ExtFlash<'static>;
pub(super) const PRO: bool = cfg!(feature = "launchpad-pro-mk3");
const START: u32 = if PRO { 0x1000 } else { 0x17000 };
const END: u32 = if PRO { 0xffe000 } else { 0x20000 };
const SECTOR: u32 = 4096;
const PAGE: u32 = 256;
pub(super) const COUNT: u32 = (END - START) / SECTOR;

const TAG: &[u8; 8] = b"coreFS01";
const PREFIX: u32 = 16;
const STRIDE: u32 = if PRO { SECTOR } else { PAGE };
const PAYLOAD: u32 = STRIDE - PREFIX;
pub(super) const SIZE: u32 = PAYLOAD * (SECTOR / STRIDE);
pub(super) const STEP: u32 = if PRO { PAGE } else { PAYLOAD };
// The Pro MK3 reserves a sector prefix only on its first page.
pub(super) const FIRST_PAGE_PREFIX: u32 = if PRO { PREFIX } else { 0 };
const SIGNATURE: [u8; 8] = [0xd8, 0xc7, 0xb6, 0xa5, 0x8d, 0x7c, 0x6b, 0x5a];

pub(super) struct Device {
    bus: ExtFlash<'static>,
    ready: bool,
}

fn address(command: u8, offset: u32) -> [u8; 4] {
    let [_, a, b, c] = offset.to_be_bytes();
    [command, a, b, c]
}

fn sector(block: u32) -> Result<u32> {
    if block >= COUNT {
        return Err(Error::Bounds);
    }
    Ok(START + block * SECTOR)
}

fn check_range(addr: u32, len: usize, start: u32, end: u32) -> Result<()> {
    if addr < start || addr >= end || len > (end - addr) as usize {
        return Err(Error::Bounds);
    }
    Ok(())
}

impl Device {
    pub fn new(bus: ExtFlash<'static>) -> Self {
        Self { bus, ready: false }
    }

    pub fn id(&mut self) -> Result<[u8; 3]> {
        let mut id = [0; 3];
        self.bus.transaction(&[0x9f], &[], &mut id)?;
        Ok(id)
    }

    #[inline(never)]
    pub fn status(&mut self) -> Result<u8> {
        let mut status = [0];
        self.bus.transaction(&[5], &[], &mut status)?;
        Ok(status[0])
    }

    pub fn probe(&mut self) -> Result<()> {
        self.ready = false;
        self.sync()?;
        if self.id()? != [0xc2, 0x20, if PRO { 0x18 } else { 0x14 }] {
            return Err(Error::WrongChip);
        }
        self.ready = true;
        Ok(())
    }

    #[inline(never)]
    pub fn sync(&mut self) -> Result<()> {
        self.sync_with(&mut || {})
    }

    #[inline(never)]
    fn sync_with(&mut self, poll: &mut dyn FnMut()) -> Result<()> {
        for attempt in 0..250_000 {
            if self.status()? & 1 == 0 {
                return Ok(());
            }
            // The status transaction has released CS. Keep bounded queues
            // and pad sampling moving even during a long sector erase.
            if attempt & 15 == 0 {
                poll();
            }
        }
        Err(Error::Timeout)
    }

    fn mutate(&mut self, cmd: [u8; 4], data: &[u8], poll: &mut dyn FnMut()) -> Result<()> {
        if !self.ready {
            return Err(Error::WrongChip);
        }
        self.sync()?;
        self.bus.transaction(&[6], &[], &mut [])?;
        if self.status()? & 3 != 2 {
            return Err(Error::Io);
        }
        self.bus.transaction(&cmd, data, &mut [])?;
        self.sync_with(poll)?;
        if self.status()? & 2 != 0 {
            return Err(Error::Io);
        }
        Ok(())
    }

    #[inline(never)]
    fn raw_read(&mut self, addr: u32, data: &mut [u8]) -> Result<()> {
        if !self.ready {
            return Err(Error::WrongChip);
        }
        check_range(addr, data.len(), 0, if PRO { 1 << 24 } else { 1 << 20 })?;
        self.bus.transaction(&address(3, addr), &[], data)
    }

    #[inline(never)]
    fn page(&mut self, addr: u32, bytes: &[u8], poll: &mut dyn FnMut()) -> Result<()> {
        check_range(addr, bytes.len(), START, END)?;
        if bytes.is_empty() || bytes.len() > (PAGE - addr % PAGE) as usize {
            return Err(Error::Bounds);
        }
        // An erased byte already reads back as FF. The caller still
        // checks the actual bytes, including skipped programs.
        if bytes.iter().all(|&b| b == 0xff) {
            return Ok(());
        }
        self.mutate(address(2, addr), bytes, poll)
    }

    // An erased header alone is not proof of an erased sector. A failed
    // write or erase can leave programmed bits anywhere, including in the
    // hidden confstore prefixes. Check the physical bytes before reuse.
    #[inline(never)]
    pub fn blank(&mut self, block: u32, start: u32, poll: &mut dyn FnMut()) -> Result<bool> {
        let addr = sector(block)?;
        let mut page = [0; PAGE as usize];
        for i in start..SECTOR / PAGE {
            self.raw_read(addr + i * PAGE, &mut page)?;
            poll();
            if page.iter().any(|&b| b != 0xff) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub fn erase_with(&mut self, block: u32, poll: &mut dyn FnMut()) -> Result<()> {
        let addr = sector(block)?;
        self.sync_with(poll)?;
        if !self.blank(block, 0, poll)? {
            self.mutate(address(0x20, addr), &[], poll)?;
            if !self.blank(block, 0, poll)? {
                return Err(Error::Io);
            }
        }
        self.mark(addr, poll)
    }

    #[inline(never)]
    fn mark(&mut self, addr: u32, poll: &mut dyn FnMut()) -> Result<()> {
        let mut marker = [0; PREFIX as usize];
        if PRO {
            marker[..2].copy_from_slice(&0x7fffu16.to_le_bytes());
        }
        marker[8..].copy_from_slice(TAG);
        let mut check = [0; PREFIX as usize];
        if !PRO {
            self.raw_read(addr, &mut check)?;
            if check == marker {
                return Ok(());
            }
        }
        self.page(addr, &marker, poll)?;
        self.raw_read(addr, &mut check)?;
        if check != marker {
            return Err(Error::Io);
        }
        Ok(())
    }

    #[inline(never)]
    pub fn read(&mut self, block: u32, mut off: u32, mut data: &mut [u8]) -> Result<()> {
        if !self.ready {
            return Err(Error::WrongChip);
        }
        let base = sector(block)?;
        check_range(off, data.len(), 0, SIZE)?;
        while !data.is_empty() {
            let within = off % PAYLOAD;
            let addr = base + (off / PAYLOAD) * STRIDE + PREFIX + within;
            let n = data.len().min((PAYLOAD - within) as usize);
            self.raw_read(addr, &mut data[..n])?;
            off += n as u32;
            data = &mut data[n..];
        }
        Ok(())
    }

    #[inline(never)]
    pub fn header(&mut self, block: u32, page: u32) -> Result<[u8; 16]> {
        let mut buf = [0; 32];
        if page >= SECTOR / PAGE {
            return Err(Error::Bounds);
        }
        // X and Mini carry an independent tag on each page. On Pro
        // MK3 only the sector itself is tagged.
        let addr = sector(block)?;
        self.raw_read(addr + if PRO { 0 } else { page * PAGE }, &mut buf)?;
        Ok(if &buf[8..16] == TAG {
            if PRO && page != 0 {
                self.raw_read(addr + page * PAGE, &mut buf[16..])?;
            }
            buf[16..].try_into().unwrap()
        } else {
            [0; 16]
        })
    }

    #[inline(never)]
    pub fn program(&mut self, block: u32, off: u32, data: &[u8]) -> Result<()> {
        self.program_with(block, off, data, &mut || {})
    }

    #[inline(never)]
    pub fn program_with(
        &mut self,
        block: u32,
        mut off: u32,
        mut data: &[u8],
        poll: &mut dyn FnMut(),
    ) -> Result<()> {
        let base = sector(block)?;
        check_range(off, data.len(), 0, SIZE)?;
        let mut check = [0; PAGE as usize];
        while !data.is_empty() {
            let within = off % PAYLOAD;
            let start = base + (off / PAYLOAD) * STRIDE;
            // Install the confstore tag before the first body byte,
            // including when the page begins with a deferred ROOT
            // marker (4 bytes) or DATA header (16 bytes).
            if start != base && matches!(within, 0 | 4 | 16) {
                self.mark(start, poll)?;
            }
            let addr = start + PREFIX + within;
            let n = data.len().min((PAGE - addr % PAGE) as usize);
            self.page(addr, &data[..n], poll)?;
            self.raw_read(addr, &mut check[..n])?;
            if check[..n] != data[..n] {
                return Err(Error::Io);
            }
            off += n as u32;
            data = &data[n..];
            poll();
        }
        Ok(())
    }

    fn check_confstore(&mut self) -> Result<()> {
        for addr in (START..END).step_by(PAGE as usize) {
            let mut page = [0; PAGE as usize];
            self.raw_read(addr, &mut page)?;
            let key = u32::from_le_bytes(page[..4].try_into().unwrap());
            let version = u32::from_le_bytes(page[4..8].try_into().unwrap());
            let template = key >> 8 == 0xda7a33
                && matches!((key >> 4) & 15, 0 | 3 | 5 | 6 | 9 | 10 | 12 | 15)
                && matches!(key & 15, 0 | 3 | 5 | 6);
            if (matches!((key, version), (0, 0) | (u32::MAX, u32::MAX))
                && page[8..].iter().all(|&b| b == 0xff))
                || ((template || matches!(key, 0xcf6d5aa5 | 0xda7a81fc))
                    && matches!(
                        version,
                        0 | 0x1fffffff | 0x2fffffff | 0x4fffffff | 0x8fffffff
                    ))
            {
                continue;
            }
            return Err(Error::UnknownMedia);
        }
        Ok(())
    }

    fn directory(&mut self, invalidate: bool) -> Result<bool> {
        let mut buf = [0; 8];
        self.raw_read(0, &mut buf)?;
        if buf != SIGNATURE {
            return Err(Error::UnknownMedia);
        }
        let mut active = false;
        for addr in (8..SECTOR).step_by(8) {
            self.raw_read(addr, &mut buf)?;
            if buf == [0xff; 8] || buf == [0; 8] {
                continue;
            }
            let word = u16::from_le_bytes([buf[0], buf[1]]);
            if !matches!(word >> 14, 1 | 2) || !(1..=COUNT).contains(&u32::from(word & 0x3fff)) {
                return Err(Error::UnknownMedia);
            }
            active = true;
            if invalidate {
                self.mutate(address(2, addr), &[0; 8], &mut || {})?;
                self.raw_read(addr, &mut buf)?;
                if buf != [0; 8] {
                    return Err(Error::Io);
                }
            }
        }
        Ok(active)
    }

    pub fn check_mounted(&mut self) -> Result<()> {
        if PRO && self.directory(false)? {
            return Err(Error::UnknownMedia);
        }
        Ok(())
    }

    pub fn prepare_format(&mut self) -> Result<()> {
        if !PRO {
            return self.check_confstore();
        }
        let active = self.directory(false)?;
        for block in 0..COUNT {
            let mut header = [0; 32];
            self.raw_read(sector(block)?, &mut header)?;
            let next = u16::from_le_bytes([header[0], header[1]]);
            if &header[8..16] == TAG
                || &header[8..16] == b"CoreLFS1"
                || &header[24..32] == b"littlefs"
                || !(header == [0xff; 32]
                    || next == 0x7fff
                    || (matches!(next >> 14, 1 | 2)
                        && (1..=COUNT).contains(&u32::from(next & 0x3fff))))
            {
                return Err(Error::UnknownMedia);
            }
        }
        if active {
            self.directory(true)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn address_guards() {
        assert_eq!(sector(COUNT - 1), Ok(END - SECTOR));
        assert_eq!(sector(COUNT), Err(Error::Bounds));
        assert_eq!(sector(u32::MAX), Err(Error::Bounds));
        assert_eq!(check_range(START - 1, 1, START, END), Err(Error::Bounds));
        assert_eq!(check_range(END - 1, 2, START, END), Err(Error::Bounds));
        assert_eq!(
            check_range(START, usize::MAX, START, END),
            Err(Error::Bounds)
        );
        assert_eq!(check_range(u32::MAX, 1, 0, SIZE), Err(Error::Bounds));
    }
}
