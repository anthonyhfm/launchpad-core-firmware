// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

use super::*;

// LPX 351 palette 28 for Note, 113 for selected options, 52 for the editor tonic.
const NOTE: u32 = 0x4fff5f;
const SELECTED: u32 = 0xdfdf6f;
const SEQUENTIAL: u8 = 1;

fn choice(pad: u8) -> usize {
    // Both selectors number their upper row first.
    let row_offset = if pad < 20 || (31..=38).contains(&pad) {
        8
    } else {
        0
    };
    (row_offset + pad % 10 - 1) as usize
}

impl NoteApp {
    pub(super) const ROOT: u32 = if cfg!(feature = "launchpad-s-and-mini-common") {
        0xff0000
    } else {
        0xdf1fff
    };
    pub(super) const IN_SCALE: u32 = if cfg!(feature = "launchpad-s-and-mini-common") {
        0xff9000
    } else {
        0x4fbfff
    };
    pub(super) const ACTIVE: u32 = 0x00ff00;
    pub(super) const INVALID: u32 = 0;

    pub(super) fn step(&self, i: usize, len: usize) -> Option<usize> {
        let width = self.width[self.scale_only as usize];
        let stride = if width != SEQUENTIAL {
            width as usize
        } else if self.scale_only {
            // One octave per row. Only the next tonic may be duplicated.
            if i % 8 > len {
                return None;
            }
            len
        } else {
            8
        };
        Some(i / 8 * stride + i % 8)
    }

    pub(super) fn controls(&self) {
        // LPX 351's non-linear 16-step blends, palette 36 → 49 and 94 → 95.
        const OCTAVE: [u32; 16] = [
            0x4ebefe, 0x489afe, 0x4276fe, 0x3e5efe, 0x3746ee, 0x353aee, 0x362ffe, 0x3529fe,
            0x3423fe, 0x331dfe, 0x3217fe, 0x3111fe, 0x300bfe, 0x3008fe, 0x2f05fe, 0x2f03fe,
        ];
        const SEMITONE: [u32; 16] = [
            0xde1efe, 0xdf19e0, 0xdf13c2, 0xe00fae, 0xe10b94, 0xe2098a, 0xe30786, 0xe40681,
            0xe5057c, 0xe60477, 0xda0372, 0xdc026d, 0xee0168, 0xf20165, 0xf80063, 0xfe0061,
        ];
        let octave = self.octave - 3;
        let mut arrows = [Self::IN_SCALE, Self::IN_SCALE, Self::ROOT, Self::ROOT];
        if octave != 0 {
            // The upward gradient depends on the span of the current layout.
            let span = self.span();
            let range = if octave < 0 {
                4
            } else {
                ((163 - span) / 12 - 4).max(1)
            };
            let step = (16 * octave.abs() / range).min(15) as usize;
            arrows[(octave < 0) as usize] = if cfg!(feature = "launchpad-s-and-mini-common") {
                // Amber to red on the two-colour devices.
                0xff0000 | ((144 - step as u32 * 9) << 8)
            } else {
                OCTAVE[step]
            };
        }
        if self.transpose != 0 {
            let step = (16 * self.transpose.abs() / 12).min(15) as usize;
            arrows[2 + (self.transpose > 0) as usize] =
                if cfg!(feature = "launchpad-s-and-mini-common") {
                    0xff0000 | ((step as u32 * 16) << 8)
                } else {
                    SEMITONE[step]
                };
        }
        led::set_raw(BUTTONS[0], NOTE);
        for (&pad, color) in BUTTONS[1..].iter().zip(arrows) {
            led::set_raw(pad, color);
        }
    }

    fn span(&self) -> i16 {
        let intervals = PRESETS[self.scale];
        let width = self.width[self.scale_only as usize];
        if !self.scale_only {
            return if width == SEQUENTIAL {
                64
            } else {
                7 * width as i16 + 8
            };
        }
        let len = intervals.len();
        let stride = if width == SEQUENTIAL {
            len
        } else {
            width as usize
        };
        let steps = 7 * stride + 8;
        12 * (steps / len) as i16 + intervals[steps % len] as i16
    }

    pub(super) fn draw_menu(&self) {
        // Pro MK3 User Guide 6.4, shared Note and Chord settings.
        led::pulse_raw(BUTTONS[0], NOTE);
        #[cfg(feature = "launchpad-pro-mk3")]
        led::pulse_raw(95, NOTE);
        for &button in &BUTTONS[1..] {
            led::set_raw(button, 0);
        }
        let width = self.width[self.scale_only as usize];
        for i in 0..64 {
            let p = index(i);
            let color = match p {
                81..=85 if p - 80 == width => SELECTED,
                81..=85 if self.scale_only => 0x7f1f00,
                81..=85 => 0x3f3f3f,
                88 => {
                    if self.scale_only {
                        0x00ff5f
                    } else {
                        0x3f0000
                    }
                }
                31..=38 | 41..=48 => {
                    if choice(p) == self.scale {
                        if cfg!(feature = "launchpad-pro-mk3") {
                            0xffffff
                        } else {
                            SELECTED
                        }
                    } else {
                        0x002f3f
                    }
                }
                11..=18 | 21..=28 => {
                    if choice(p) == self.config.channel as usize {
                        0xffff00
                    } else {
                        0x3f3f00
                    }
                }
                _ => PIANO.iter().position(|&k| k == p).map_or(0, |k| {
                    if k == self.root as usize {
                        0xff3fff
                    } else {
                        self.key_color(k as u8, 0x3f3f3f)
                    }
                }),
            };
            grid_led(p, color);
        }
    }

    pub(super) fn configure(&mut self, p: u8) {
        match p {
            81..=85 => self.width[self.scale_only as usize] = p - 80,
            88 => self.toggle_scale(),
            31..=38 | 41..=48 => self.scale = choice(p),
            11..=18 | 21..=28 => {
                self.set_channel(choice(p));
            }
            _ => {
                let Some(k) = PIANO.iter().position(|&k| k == p) else {
                    return;
                };
                self.root = k as u8;
                if self.pitch(0) == OFF && self.octave > 0 {
                    self.octave -= 1;
                }
            }
        }
        self.draw_menu();
    }
}
