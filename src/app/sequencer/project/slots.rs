// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

//! Pro MK3 only. Other models have no project catalog or launch queue.
use super::*;

impl Project {
    #[cfg(test)]
    pub fn save(&self, slot: u8) -> Result<()> {
        self.save_with(slot, &mut || {})
    }
    pub fn save_with(&self, slot: u8, poll: &mut dyn FnMut()) -> Result<()> {
        self.write_with(
            core::str::from_utf8(&path(slot)).unwrap(),
            &self.chains,
            poll,
        )
    }

    // Only use this on an empty staging buffer. A failed read must never
    // alter a project that the player is still using.
    pub fn stage(&mut self, slot: u8, poll: &mut dyn FnMut()) -> Result<bool> {
        self.init();
        let name = path(slot);
        match storage::read_stream(core::str::from_utf8(&name).unwrap(), |r| {
            self.read_with(r, poll)
        }) {
            Ok(()) => Ok(true),
            Err(Error::NotFound) => Ok(false),
            Err(e) => Err(e),
        }
    }
    // Stage a complete project so CRC, capacity or schema errors leave the
    // live edit buffer intact. Used before transport starts on first entry.
    #[inline(never)]
    pub fn load(&mut self, slot: u8) -> Result<bool> {
        let mut next = Self::ZERO;
        let found = next.stage(slot, &mut || {})?;
        *self = next;
        Ok(found)
    }
}
// This byte is independent of the saved notes. Selecting an empty slot
// changes the startup location without creating a project there.
const LAST_SLOT: &str = "/.seq-last";
pub fn remember(slot: u8) -> Result<()> {
    remember_with(slot, &mut || {})
}
pub fn remember_with(slot: u8, poll: &mut dyn FnMut()) -> Result<()> {
    storage::write_atomic_with(LAST_SLOT, &[slot], poll)
}

fn path(slot: u8) -> [u8; 6] {
    [b'/', b's', b'e', b'q', b'0' + slot / 10, b'0' + slot % 10]
}
#[cfg(test)]
pub fn exists(slot: u8) -> Result<bool> {
    storage::exists(core::str::from_utf8(&path(slot)).unwrap())
}
#[cfg(test)]
pub fn remove(slot: u8) -> Result<()> {
    remove_with(slot, &mut || {})
}
pub fn remove_with(slot: u8, poll: &mut dyn FnMut()) -> Result<()> {
    match storage::remove_with(core::str::from_utf8(&path(slot)).unwrap(), poll) {
        Err(Error::NotFound) => Ok(()), // clear an unsaved working slot
        r => r,
    }
}
// Read startup location and colours with one catalog walk. Only the
// active project is loaded in full and validated before use.
pub fn catalog(out: &mut [u8; 64]) -> u8 {
    let mut slot = 0;
    out.fill(NONE);
    let _ = storage::visit_files("/", |name, r| {
        if name == &LAST_SLOT.as_bytes()[1..] && r.remaining() == 1 {
            let mut value = [0];
            if r.exact(&mut value).is_ok() && value[0] < 64 {
                slot = value[0];
            }
        }
        if let [b's', b'e', b'q', a @ b'0'..=b'6', b @ b'0'..=b'9'] = name {
            let i = ((a - b'0') * 10 + b - b'0') as usize;
            let mut h = [0; 5];
            if i < 64
                && r.exact(&mut h).is_ok()
                && &h[..3] == b"SEQ"
                && matches!(h[3], 1 | 2)
                && h[4] < 8
            {
                out[i] = h[4];
            }
        }
        true
    });
    slot
}
