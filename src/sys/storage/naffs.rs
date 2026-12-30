// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

//! Read the Pro MK3 NAFFS directory before looking for a coreFS root.
//! Only known user files can be retired, and only on first format.
//!
//! BIN offsets in 483, relative to 0x08010000
//! - 0xB748 mounts the 511-slot directory. 0xC7FC reclaims unreferenced
//!   sectors, including the ones coreFS marks as terminated chains.
//! - 0x61078 reads (0x90, 3), eight offsets for the 14-byte UPN inserted
//!   at 0x6117C. 0x610EE gets the size of (0x90, 2), read in 512-byte
//!   units at 0x61142. 0x159EC and 0x15BEC handle the visibility switch.
//! - 0xC2AA clears a directory slot with eight zero bytes.
//!
//! The same drive keys are used in 385 and 465. Calls to open the offset
//! table, open the image and read the visibility setting are listed in order
//! - 385: 0x592E6, 0x5944C, 0x160F0
//! - 465: 0x60FD6, 0x6113C, 0x159D8
//! - 483: 0x6107E, 0x611E4, 0x15A40
//! tests/storage/onboarding.py runs these readers on two sector layouts.
//!
//! Sectors 1..=4093 are the pool (0x001000..0xFFE000, end exclusive).
//! The protected bitmap excludes retained files from both allocation and
//! flash mutations. Capacity is (4093 - reserved_count) * 4080 bytes.
//! The last two physical sectors hold the UPN and crash log.

use super::*;

const SIGNATURE: [u8; 8] = [0xd8, 0xc7, 0xb6, 0xa5, 0x8d, 0x7c, 0x6b, 0x5a];
const SLOTS: usize = SECTOR as usize / 8;

#[derive(Default)]
pub(in super::super) struct Directory {
    retire: [u32; SLOTS / 32],
    image: bool,
    offsets: bool,
}

// NAFFS numbers physical sectors starting at one. coreFS starts at zero.
fn decode(link: u16) -> Result<u32> {
    let n = u32::from(link & 0x3fff);
    if !matches!(link >> 14, 1 | 2) || !(1..=COUNT).contains(&n) {
        return Err(Error::UnknownMedia);
    }
    Ok(n - 1)
}

// Match the project reader (483 BIN 0x48466) and the template writer
// (0x50158..0x501AA). Preserve unfamiliar versions even at known keys.
fn disposable(group: u8, index: u16, len: u32, data: &[u8]) -> bool {
    let word = |i| u32::from_le_bytes(data[i..i + 4].try_into().unwrap());
    match (group, index, len) {
        (1, 0..=63, 0xbff0) => {
            matches!(&data[..4], b"USER" | b"DEMO") && word(4) == len && word(8) <= 1
        }
        (2, 0..=7, 0x58..=0x2c7) => word(0) == len - 0x58 && data[4] <= 1,
        _ => false,
    }
}

impl Device {
    pub(in super::super) fn is_reserved(&self, block: u32) -> bool {
        self.reserved[(block / 32) as usize] & (1 << (block % 32)) != 0
    }

    pub(in super::super) fn check_writable(&self, block: u32) -> Result<()> {
        if self.is_reserved(block) {
            return Err(Error::Bounds);
        }
        Ok(())
    }

    #[inline(never)]
    pub(in super::super) fn scan_directory(&mut self) -> Result<Directory> {
        let mut entry = [0; 8];
        self.raw_read(0, &mut entry)?;
        if entry != SIGNATURE {
            return Err(Error::UnknownMedia);
        }
        self.reserved.fill(0);
        self.reserved_count = 0;
        let mut dir = Directory::default();
        let mut seen = [0u32; COUNT.div_ceil(32) as usize];
        let mut keys = [0u32; SLOTS - 1];
        let mut count = 0;
        for slot in 1..SLOTS {
            self.raw_read(slot as u32 * 8, &mut entry)?;
            if entry == [0xff; 8] || entry == [0; 8] {
                continue;
            }
            let mut link = u16::from_le_bytes([entry[0], entry[1]]);
            let len = u32::from_le_bytes([entry[2], entry[3], entry[4], 0]);
            let index = u16::from_le_bytes([entry[5], entry[6]]);
            let group = entry[7];
            let key = (u32::from(group) << 16) | u32::from(index);
            if keys[..count].contains(&key) {
                return Err(Error::UnknownMedia);
            }
            keys[count] = key;
            count += 1;
            match (group, index) {
                (0x90, 2) if len > 0 && len % 512 == 0 => dir.image = true,
                (0x90, 3) if len == 32 => dir.offsets = true,
                (0x90, 4) if len == 1 => (),
                (0x90, 2..=4) => return Err(Error::UnknownMedia),
                _ => (),
            }

            // Validate disposable chains too. A shared sector or cycle anywhere
            // makes the whole import ambiguous, even in the final slot.
            let mut retire = false;
            for part in 0..len.div_ceil(SECTOR - 2).max(1) {
                let block = decode(link)?;
                let word = (block / 32) as usize;
                let bit = 1 << (block % 32);
                if seen[word] & bit != 0 {
                    return Err(Error::UnknownMedia);
                }
                seen[word] |= bit;
                let mut header = [0; 16];
                self.raw_read(sector(block)?, &mut header)?;
                if &header[8..] == TAG {
                    return Err(Error::UnknownMedia);
                }
                if part == 0 {
                    retire = disposable(group, index, len, &header[2..]);
                    if retire {
                        dir.retire[slot / 32] |= 1 << (slot % 32);
                    }
                }
                if !retire {
                    self.reserved[word] |= bit;
                    self.reserved_count += 1;
                }
                link = u16::from_le_bytes([header[0], header[1]]);
            }
            if link != 0x7fff {
                return Err(Error::UnknownMedia);
            }
        }
        // Older development builds left a completely empty directory.
        if count != 0 && !(dir.image && dir.offsets) {
            return Err(Error::UnknownMedia);
        }
        Ok(dir)
    }
}

impl Directory {
    pub(in super::super) fn check_mounted(&self) -> Result<()> {
        if self.retire != [0; SLOTS / 32] {
            return Err(Error::UnknownMedia);
        }
        Ok(())
    }

    pub(in super::super) fn import(self, dev: &mut Device) -> Result<u32> {
        if !self.image || !self.offsets {
            return Err(Error::UnknownMedia);
        }
        if COUNT - dev.reserved_count < 2 {
            return Err(Error::NoSpace);
        }
        let root = (0..COUNT)
            .find(|&b| !dev.is_reserved(b))
            .ok_or(Error::NoSpace)?;
        // This is the only program allowed below START. Never erase sector zero.
        for slot in 1..SLOTS {
            if self.retire[slot / 32] & (1 << (slot % 32)) == 0 {
                continue;
            }
            let addr = slot as u32 * 8;
            dev.mutate(address(2, addr), &[0; 8], &mut || {})?;
            let mut entry = [0; 8];
            dev.raw_read(addr, &mut entry)?;
            if entry != [0; 8] {
                return Err(Error::Io);
            }
        }
        Ok(root)
    }
}

#[cfg(all(test, not(target_arch = "arm")))]
#[test]
fn protected_blocks_reject_direct_writes() -> Result<()> {
    crate::reset();
    let mut dev = Device::new(crate::ExtFlash(core::marker::PhantomData));
    dev.probe()?;
    dev.scan_directory()?;
    for n in crate::onboarding::SECTORS {
        let b = n as u32 - 1;
        assert_eq!(dev.erase_with(b, &mut || {}), Err(Error::Bounds));
        assert_eq!(dev.mark(sector(b)?, &mut || {}), Err(Error::Bounds));
        assert_eq!(dev.program(b, SIZE - 1, &[0]), Err(Error::Bounds));
    }
    assert_eq!(crate::ops(), 0);
    Ok(())
}
