// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

use crate::driver::common::usb::SYSEX_MAX_LEN;
use crate::storage::{self, Error, Result};

// X and Mini MK3 have nine sectors including the catalog and working space.
// Each file holds two consecutive frames. A bare F7 is an unused slot.
const FILES: [&str; 4] = [
    "/novation-components/1-2.syx",
    "/novation-components/3-4.syx",
    "/novation-components/5-6.syx",
    "/novation-components/7-8.syx",
];

pub struct Pair([u8; 2 * SYSEX_MAX_LEN]);

impl Pair {
    pub fn new() -> Self {
        Self([0; 2 * SYSEX_MAX_LEN])
    }

    pub fn read(&mut self, slot: u8) -> Result<&mut [u8]> {
        self.access(slot, None, &mut || {})
            .map(|range| &mut self.0[range])
    }

    #[cfg(test)]
    pub fn write(slot: u8, frame: &[u8]) -> Result<()> {
        Self::write_with(slot, frame, &mut || {})
    }

    #[inline(never)]
    pub fn write_with(slot: u8, frame: &[u8], poll: &mut dyn FnMut()) -> Result<()> {
        Self::new().access(slot, Some(frame), poll).map(|_| ())
    }

    #[inline(never)]
    fn access(
        &mut self,
        slot: u8,
        update: Option<&[u8]>,
        poll: &mut dyn FnMut(),
    ) -> Result<core::ops::Range<usize>> {
        let path = *FILES.get(usize::from(slot / 2)).ok_or(Error::Bounds)?;
        let mut range = 0..1;
        self.0[..2].fill(0xf7);
        storage::edit_block(path, &mut self.0, poll, |old| {
            let pair = old.unwrap_or(&[0xf7; 2]);
            let split = pair.iter().position(|&b| b == 0xf7).ok_or(Error::Corrupt)? + 1;
            let (left, right) = pair.split_at(split);
            // Reject ambiguous boundaries before replacing either half.
            for frame in [left, right] {
                match frame {
                    [0xf7] => {}
                    [0xf0, data @ .., 0xf7]
                        if frame.len() <= SYSEX_MAX_LEN && data.iter().all(|&b| b < 0x80) => {}
                    _ => return Err(Error::Corrupt),
                }
            }
            let first = slot % 2 == 0;
            range = if first { 0..split } else { split..pair.len() };
            let Some(frame) = update else { return Ok(None) };
            if frame.len() > SYSEX_MAX_LEN {
                return Err(Error::TooLarge);
            }
            if old.is_none() && frame == [0xf7] {
                return Ok(None);
            }
            Ok(Some(if first { [frame, right] } else { [left, frame] }))
        })?;
        Ok(range)
    }
}
