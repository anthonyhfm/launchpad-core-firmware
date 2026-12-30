// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

#![cfg_attr(not(test), no_std)]
mod chord;
pub use chord::Layout;
use chord::{LOCK, SUSTAIN, SUSTAINED, bank_index};

const OFF: u8 = 255;

pub struct Grid {
    pub pitches: [u8; 64],
    held: [u8; 64],
    pub local: [u8; 128],
    pub remote: [u8; 128],
    pub chord: chord::State,
}

pub type Send = fn(u8, u8, u8);

impl Grid {
    pub const NEW: Self = Self {
        pitches: [0; 64],
        held: [0; 64],
        local: [0; 128],
        remote: [0; 128],
        chord: chord::State::NEW,
    };

    /// On a Live page change the Pro MK3 lifts each pad in scan order,
    /// from the top left. Sustained notes instead release in pitch order.
    pub fn release_surface(&mut self, chord: bool, channel: u8, send: Send) {
        if !chord || self.held[SUSTAIN] == 0 {
            for row in (0..8).rev() {
                for i in row * 8..row * 8 + 8 {
                    for k in 1..self.held[i] {
                        let n = self.notes(i, chord)[k as usize - 1];
                        self.voice(n, 0, chord, channel, send);
                    }
                }
            }
        }
        self.silence(channel, send);
    }

    pub fn silence(&mut self, channel: u8, send: Send) {
        for (n, &count) in self.local.iter().enumerate() {
            if count != 0 {
                send(0x80 | channel, n as u8, 0);
            }
        }
        self.chord.clear = false;
        self.chord.editing_pad = 0;
        self.local.fill(0);
        self.held.fill(0);
    }

    #[inline(never)]
    pub fn notes(&self, i: usize, chord: bool) -> &[u8] {
        let len = self.held[i].saturating_sub(1) as usize;
        if chord && i >= 8 && i % 8 >= 6 {
            &self.chord.bank[bank_index(i)].notes[..len]
        } else {
            &self.pitches[i..i + len]
        }
    }

    #[inline(never)]
    fn voice(&mut self, n: u8, velocity: u8, chord: bool, channel: u8, send: Send) {
        let count = &mut self.local[n as usize];
        if velocity != 0 {
            let active = *count != 0;
            *count = (*count & !SUSTAINED) + 1;
            if active {
                if !chord {
                    return;
                }
                send(0x80 | channel, n, 0);
            }
            send(0x90 | channel, n, velocity);
        } else {
            debug_assert!((1..SUSTAINED).contains(count));
            *count -= 1;
            if *count == 0 {
                if chord && self.held[SUSTAIN] != 0 {
                    *count = SUSTAINED;
                } else {
                    send(0x80 | channel, n, 0);
                }
            }
        }
    }

    #[inline(never)]
    pub fn play<const GROUP_CHORDS: bool>(
        &mut self,
        i: usize,
        velocity: u8,
        layout: Option<Layout>,
        channel: u8,
        send: Send,
    ) {
        let down = velocity != 0;
        if (self.held[i] != 0) == down {
            return;
        }
        let chord = layout.is_some();
        if down {
            self.held[i] = 1;
            if let Some(layout) = layout {
                match i {
                    SUSTAIN => {}
                    LOCK => {
                        self.chord.editing_pad = 0;
                        self.chord.locked = !self.chord.locked;
                    }
                    _ if i % 8 >= 6 => self.bank_press(i),
                    _ => self.key_press(i, layout, channel, send),
                }
            } else if self.pitches[i] != OFF {
                self.held[i] = 2;
            }
        } else if chord && i == SUSTAIN {
            for (n, count) in self.local.iter_mut().enumerate() {
                if *count == SUSTAINED {
                    *count = 0;
                    send(0x80 | channel, n as u8, 0);
                }
            }
        }
        // On the Pro MK3 the triad column (unlike the two bank columns) retires
        // all old voices before any new attack. A collision with a different
        // source (a running sequencer) is resolved separately at MIDI output.
        let grouped = GROUP_CHORDS && chord && down && i % 8 == 5;
        if grouped {
            for &n in self.notes(i, true) {
                if self.local[n as usize] != 0 {
                    send(0x80 | channel, n, 0);
                }
            }
        }
        for k in 1..self.held[i] {
            let n = self.notes(i, chord)[k as usize - 1];
            if grouped {
                let count = &mut self.local[n as usize];
                *count = (*count & !SUSTAINED) + 1;
                send(0x90 | channel, n, velocity);
            } else {
                self.voice(n, velocity, chord, channel, send);
            }
        }
        if !down {
            if self.chord.editing_pad == i as u8 {
                self.chord.editing_pad = 0;
            }
            self.held[i] = 0;
        }
    }
}
