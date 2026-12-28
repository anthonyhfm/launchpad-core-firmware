// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use super::*;

pub(super) const SUSTAIN: usize = 6;
pub(super) const LOCK: usize = 7;
pub(super) const SUSTAINED: u8 = 128;
type Notes = [u8; 8];
const EMPTY: Notes = [OFF; 8];

#[derive(Clone, Copy)]
pub(super) struct Slot {
    pub(super) notes: Notes,
    len: u8,
}

impl Slot {
    const NEW: Self = Self {
        notes: [0; 8],
        len: 0,
    };

    #[inline(never)]
    fn position(&self, n: u8) -> Option<usize> {
        // Each note occurs at most once in a slot.
        (0..self.len as usize).rev().find(|&i| self.notes[i] == n)
    }

    #[inline(never)]
    fn toggle(&mut self, n: u8) -> Option<usize> {
        let len = self.len as usize;
        if let Some(i) = self.position(n) {
            for j in i + 1..len {
                self.notes[j - 1] = self.notes[j];
            }
            self.len -= 1;
            return Some(i);
        }
        if len < self.notes.len() {
            self.notes[len] = n;
            self.len += 1;
        }
        None
    }
}

pub struct State {
    pub(super) locked: bool,
    pub clear: bool,
    pub(super) editing_pad: u8,
    cleared: bool,
    pub(super) bank: [Slot; 14],
}

impl State {
    pub(super) const NEW: Self = Self {
        locked: false,
        clear: false,
        editing_pad: 0,
        cleared: false,
        bank: [Slot::NEW; 14],
    };
}

pub(super) fn bank_index(i: usize) -> usize {
    (i / 8 - 1) * 2 + i % 8 - 6
}

#[derive(Clone, Copy)]
pub struct Layout<'a> {
    pub scale: &'a [u8],
    pub base: u8,
}

impl Layout<'_> {
    #[inline(never)]
    fn chord_row(&self, row: usize) -> [u8; 8] {
        let scale = self.scale;
        let len = scale.len();
        let base = self.base;
        let (seventh, high) = match len {
            5 => (3, 6),
            6 => (5, 10),
            _ => (6, 11),
        };
        let mut notes = EMPTY;
        let steps = [0, 4, len + 2, seventh, high, 0, 4, 2];
        for i in 0..8 {
            let k = row + steps[i];
            let octave = match i {
                5 => 1 + k / len,
                6 | 7 => 1,
                _ => k / len,
            };
            notes[i] = base + scale[k % len] + 12 * octave as u8;
            if i == 4 {
                let highest = notes[2].max(notes[4]);
                if highest >= 128 {
                    return EMPTY;
                }
                if highest >= 116 {
                    break;
                }
            }
        }
        notes
    }
}

impl Grid {
    #[inline(never)]
    pub fn paint_chords(&self, layout: Layout, small: bool, led: fn(u8, u32)) {
        const WHITE: u32 = 0xffffff;
        const RED: u32 = 0xff0000;
        let editing = self.chord.editing_pad as usize;
        for row in 0usize..8 {
            let notes = layout.chord_row(row);
            let tonic = row.is_multiple_of(layout.scale.len());
            let idle = if small {
                if tonic { 0xff0000 } else { 0xff9000 }
            } else {
                match (notes[1] - notes[0], notes[2] - notes[0], tonic) {
                    (7, 15, true) => 0x906aff,
                    (7, 15, false) => 0x8048ff,
                    (7, 16, true) => 0x6084ff,
                    (7, 16, false) => 0x1818ff,
                    (_, _, true) => 0x88ffb0,
                    _ => 0x30ff68,
                }
            };
            for (col, pitch) in notes.into_iter().enumerate() {
                let i = row * 8 + col;
                let down = self.held[i] != 0;
                let n = pitch as usize;
                let color = match col {
                    6 if i == SUSTAIN => {
                        if down {
                            0xff4080
                        } else {
                            0x501428
                        }
                    }
                    7 if i == LOCK => {
                        if self.chord.locked {
                            0x50ff50
                        } else {
                            0x400000
                        }
                    }
                    6 | 7 if i == editing => RED,
                    6 | 7 if down => 0x00ff00,
                    6 | 7 if self.chord.bank[bank_index(i)].len == 0 => 0x505050,
                    6 | 7 => WHITE,
                    _ if n == OFF as usize => 0,
                    5 if down => WHITE,
                    5 if tonic => 0xff8848,
                    5 => 0xff5000,
                    _ if editing != 0
                        && self.chord.bank[bank_index(editing)]
                            .position(pitch)
                            .is_some() =>
                    {
                        RED
                    }
                    _ if self.local[n] != 0 || self.remote[n] != 0 => WHITE,
                    _ => idle,
                };
                led(11 + row as u8 * 10 + col as u8, color);
            }
        }
    }

    pub(super) fn bank_press(&mut self, i: usize) {
        let b = bank_index(i);
        self.chord.editing_pad = i as u8;
        self.chord.cleared = self.chord.clear;
        if self.chord.clear {
            self.chord.bank[b].len = 0;
        } else if self.chord.locked {
            self.chord.editing_pad = 0;
        } else {
            let mut captured = [0u8; 16];
            for j in 0..64 {
                if self.held[j] > 1 && j % 8 < 6 {
                    for &n in self.notes(j, true) {
                        captured[n as usize / 8] |= 1 << (n % 8);
                    }
                }
            }
            for n in 0u8..128 {
                if captured[n as usize / 8] & (1 << (n % 8)) != 0 {
                    self.chord.bank[b].toggle(n);
                }
            }
        }
        self.held[i] += self.chord.bank[b].len;
    }

    fn toggle_bank_note(&mut self, n: u8, channel: u8, send: Send) -> bool {
        let pad = self.chord.editing_pad as usize;
        if pad == 0 || self.chord.cleared {
            return false;
        }
        let Some(k) = self.chord.bank[bank_index(pad)].toggle(n) else {
            return false;
        };
        if k + 1 < self.held[pad] as usize {
            self.held[pad] -= 1;
            self.voice(n, 0, true, channel, send);
        }
        true
    }

    pub(super) fn key_press(&mut self, i: usize, layout: Layout, channel: u8, send: Send) {
        let notes = layout.chord_row(i / 8);
        let col = i % 8;
        let mut dst = i;
        for &n in &notes[col..if col == 5 { 8 } else { col + 1 }] {
            if n != OFF && !self.toggle_bank_note(n, channel, send) {
                self.pitches[dst] = n;
                dst += 1;
            }
        }
        self.held[i] += (dst - i) as u8;
    }
}
