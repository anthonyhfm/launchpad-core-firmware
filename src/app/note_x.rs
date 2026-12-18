// SPDX-License-Identifier: GPL-3.0-only

use super::*;

// Launchpad X User Guide v2, pp. 18–21. In display order, left to
// right on row 4, then row 3. Reuse interval sets, not Pro pad numbers.
const PRESETS: [usize; 16] = [
    24, 25, 26, 27, 28, 29, 30, 31, // Natural minor through bebop Dorian
    16, 17, 18, 19, 20, 21, 22, 15, // Blues through Hirajoshi
];
const PIANO: [u8; 12] = [51, 62, 52, 63, 53, 54, 65, 55, 66, 56, 67, 57];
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
    pub(super) fn x_intervals(&self) -> &'static [u8] {
        if self.scale == 13 {
            // LPX 351 highlights F and F# in C Todi.
            return &[0, 1, 3, 5, 6, 7, 11];
        }
        pro::SCALES[PRESETS[self.scale]]
    }

    pub(super) fn x_step(&self, i: usize, len: usize) -> Option<usize> {
        let width = self.x_width[self.scale_only as usize];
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

    pub(super) fn x_controls(&self) {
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
        let mut arrows = [BLUE, BLUE, ROOT, ROOT];
        if octave != 0 {
            // The upward gradient depends on the span of the current layout.
            let span = self.x_span();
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

    fn x_span(&self) -> i16 {
        let intervals = self.intervals();
        let width = self.x_width[self.scale_only as usize];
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

    pub(super) fn x_settings(&self) {
        led::pulse_raw(BUTTONS[0], NOTE);
        for &button in &BUTTONS[1..] {
            led::set_raw(button, 0);
        }
        let width = self.x_width[self.scale_only as usize];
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
                        SELECTED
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

    pub(super) fn x_configure(&mut self, p: u8) {
        match p {
            81..=85 => self.x_width[self.scale_only as usize] = p - 80,
            88 => {
                self.scale_only = !self.scale_only;
                #[cfg(feature = "compact-note")]
                {
                    self.requested = Some(if self.scale_only {
                        AppId::Scale
                    } else {
                        AppId::Note
                    });
                }
            }
            31..=38 | 41..=48 => self.scale = choice(p),
            11..=18 | 21..=28 => {
                self.config.channel = choice(p) as u8;
                self.remote.fill(0);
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
        self.x_settings();
    }
}
