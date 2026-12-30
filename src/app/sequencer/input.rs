// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

//! USB and TRS share the same note input. The raw channel/key pair debounces
//! repeated Note On messages. After scale mapping only the most recent
//! source of a pitch owns its Note Off, even if a pad has taken over.
use super::project::NONE;

const KEYS: usize = if cfg!(feature = "components") { 128 } else { 8 };

#[derive(Clone, Copy)]
struct Key {
    channels: u16,
    raw: u8,
    // Pitch + 1, or zero once another key has retriggered it.
    voice: u8,
}

pub(super) struct Input([Key; KEYS]);

impl Input {
    pub const NEW: Self = Self(
        [Key {
            channels: 0,
            raw: 0,
            voice: 0,
        }; KEYS],
    );

    pub fn sounding(&self, n: u8) -> bool {
        self.0.iter().any(|k| k.voice == n + 1)
    }

    pub fn claim(&mut self, n: u8) {
        if let Some(k) = self.0.iter_mut().find(|k| k.voice == n + 1) {
            k.voice = 0;
        }
    }

    // The second pitch is one that must be released first. Two source
    // channels can hold the same key across a change of scale or type.
    pub fn event(&mut self, ch: u8, raw: u8, note: u8, down: bool) -> Option<(u8, u8)> {
        let mask = 1 << ch;
        let i = if KEYS == 128 {
            Some(raw as usize)
        } else {
            self.0.iter().position(|k| k.raw == raw && k.channels != 0)
        };
        if !down {
            let key = &mut self.0[i?];
            if key.channels & mask == 0 {
                return None;
            }
            key.channels &= !mask;
            return Some((core::mem::take(&mut key.voice).checked_sub(1)?, NONE));
        }
        let i = i.or_else(|| self.0.iter().position(|k| k.channels == 0))?;
        let key = self.0[i];
        if key.channels & mask != 0 || note == NONE {
            return None;
        }
        self.claim(note);
        let previous = self.0[i].voice.wrapping_sub(1);
        self.0[i] = Key {
            channels: key.channels | mask,
            raw,
            voice: note + 1,
        };
        Some((note, previous))
    }

    pub fn clear(&mut self, source: u8) -> impl Iterator<Item = u8> + '_ {
        self.0.iter_mut().filter_map(move |k| {
            if k.channels & (1 << source) == 0 {
                return None;
            }
            k.channels = 0;
            core::mem::take(&mut k.voice).checked_sub(1)
        })
    }
}
