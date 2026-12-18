// SPDX-License-Identifier: GPL-3.0-only
// Original Launchpad Pro only. Scale order, navigation and colours adapted
// from lpp-performance-cfw note.c and scale.c.
use super::*;

pub(super) const SCALES: [&[u8]; 32] = [
    &[0, 1, 5, 7, 10],                       // In Sen
    &[0, 2, 5, 7, 9],                        // Yo scale
    &[0, 1, 5, 6, 10],                       // Iwato
    &[0, 2, 3, 5, 6, 8, 9, 11],              // Whole Half
    &[0, 2, 3, 5, 7, 8, 10, 11],             // BeBop Minor
    &[0, 2, 3, 4, 7, 9],                     // Major blues
    &[0, 2, 3, 7, 9],                        // Kumoi
    &[0, 2, 4, 5, 7, 8, 9, 11],              // BeBop Major
    &[0, 2, 4, 6, 7, 9, 11],                 // Lydian
    &[0, 1, 3, 5, 6, 8, 10],                 // Locrian
    &[0, 2, 4, 7, 9],                        // Major Pentatonic
    &[0, 1, 4, 5, 7, 8, 10],                 // Phrygian Dominant
    &[0, 1, 3, 4, 6, 7, 9, 10],              // Half-Whole Diminished
    &[0, 2, 4, 5, 7, 9, 10, 11],             // Mixolydian BeBop
    &[0, 1, 3, 4, 6, 8, 10],                 // Super Locrian
    &[0, 2, 3, 7, 8],                        // Hirajoshi
    &[0, 3, 5, 6, 7, 10],                    // Blues
    &[0, 3, 5, 7, 10],                       // Minor Pentatonic
    &[0, 2, 3, 6, 7, 8, 11],                 // Hungarian Minor
    &[0, 2, 3, 6, 7, 9, 10],                 // Ukrainian Dorian
    &[0, 1, 4, 6, 7, 9, 11],                 // Marva
    &[0, 1, 3, 6, 7, 8, 11],                 // Todi
    &[0, 2, 4, 6, 8, 10],                    // Whole Tone
    &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11], // Chromatic
    &[0, 2, 3, 5, 7, 8, 10],                 // Minor
    &[0, 2, 4, 5, 7, 9, 11],                 // Major
    &[0, 2, 3, 5, 7, 9, 10],                 // Dorian
    &[0, 1, 3, 5, 7, 8, 10],                 // Phrygian
    &[0, 2, 4, 5, 7, 9, 10],                 // Mixolydian
    &[0, 2, 3, 5, 7, 9, 11],                 // Melodic Minor (ascending)
    &[0, 2, 3, 5, 7, 8, 11],                 // Harmonic Minor
    &[0, 2, 3, 4, 5, 7, 9, 10],              // BeBop Dorian
];
const KEYS: [u8; 12] = [51, 62, 52, 63, 53, 54, 65, 55, 66, 56, 67, 57];
const SHIFT: u8 = 80;
const NOTE: u8 = 96;
const MAGENTA: u32 = 0xff00ff;
const PURPLE: u32 = 0x5000ff;
const DIM: u32 = 0x1c1c1c;

impl NoteApp {
    pub(super) fn pro_pad(&self, i: usize, n: u8) {
        let p = index(i);
        let color = if n == OFF {
            0x1c0000
        } else if self.local[n as usize] != 0 {
            0x00ff00
        } else if self.remote[n as usize] != 0 {
            led::novation(p, self.remote[n as usize]);
            return;
        } else {
            let key = (n as i16 - self.transpose).rem_euclid(12) as u8;
            let interval = (key + 12 - self.root) % 12;
            if self.scale_only {
                if interval == 0 { PURPLE } else { MAGENTA }
            } else if self.transpose.rem_euclid(12) != 0
                && key == self.transpose.rem_euclid(12) as u8
            {
                PURPLE
            } else {
                let (degree, scale) = if self.config.translate {
                    (interval, self.scale)
                } else {
                    (key, 25)
                };
                if degree == 0 {
                    MAGENTA
                } else if SCALES[scale].contains(&degree) {
                    0x00a4ff
                } else {
                    0
                }
            }
        };
        led::set(p, color);
    }

    fn draw_menu(&self) {
        led::set(88, if self.scale_only { 0x50ff00 } else { 0x103000 });
        led::set(
            58,
            if self.config.translate {
                0xffff00
            } else {
                0x303000
            },
        );
        for p in 81..=87 {
            led::set(
                p,
                if p == 88 - self.config.stride {
                    0xff5000
                } else {
                    0x541800
                },
            );
        }
        for (k, &p) in KEYS.iter().enumerate() {
            let interval = (k as u8 + 12 - self.root) % 12;
            led::set(
                p,
                if interval == 0 {
                    0x0000ff
                } else if SCALES[self.scale].contains(&interval) {
                    0x00ffff
                } else {
                    0x001c1c
                },
            );
        }
        for i in 0..32 {
            led::set(index(i), if i == self.scale { PURPLE } else { MAGENTA });
        }
    }

    fn edit(&mut self, p: u8) {
        match p {
            88 => {
                self.scale_only = !self.scale_only;
                #[cfg(not(feature = "launchpad-x"))]
                {
                    self.requested = Some(if self.scale_only {
                        AppId::Scale
                    } else {
                        AppId::Note
                    });
                }
            }
            58 => self.config.translate = !self.config.translate,
            81..=87 => {
                self.config.stride = if self.config.stride == 88 - p {
                    8
                } else {
                    88 - p
                }
            }
            _ if is_grid(p) && p < 50 => self.scale = slot(p),
            _ => {
                if let Some(root) = KEYS.iter().position(|&k| k == p) {
                    if self.root != root as u8 {
                        self.octave = 3;
                    }
                    self.root = root as u8;
                }
            }
        }
        self.draw_menu();
    }

    fn controls(&self) {
        const OCT: [u32; 6] = [0x00001c, 0x00007c, 0x0000ff, 0x5000ff, 0xa000ff, 0xff00ff];
        const TRANS: [u32; 13] = [
            0x001c00, 0x005400, 0x007c00, 0x00a800, 0x00d000, 0x00ff00, 0x3cff00, 0x5cff00,
            0x7cff00, 0x9cff00, 0xbcff00, 0xdcff00, 0xffff00,
        ];
        led::set_raw(SHIFT, if self.shift { 0xffffff } else { DIM });
        led::set_raw(NOTE, if self.shift { DIM } else { 0 });
        led::set_raw(91, OCT[(self.octave - 3).max(0) as usize]);
        led::set_raw(92, OCT[(3 - self.octave).max(0) as usize]);
        for (i, d) in [-self.transpose, self.transpose].into_iter().enumerate() {
            let color = if self.shift && self.scale_only {
                if self.arrows[i + 2] { 0xffffff } else { DIM }
            } else {
                TRANS[d.max(0) as usize]
            };
            led::set_raw(93 + i as u8, color);
        }
    }

    pub(super) fn pro_draw(&mut self) {
        led::set_raw(99, 0x00ffff);
        if self.editing {
            self.draw_menu();
            return;
        }
        self.controls();
        for i in 0..64 {
            self.pitches[i] = self.pitch(i);
            self.draw_pad(i);
        }
    }

    fn navigate(&mut self, p: u8, pressed: bool) {
        self.arrows[(p - 91) as usize] = pressed;
        if pressed {
            let old = (self.octave, self.transpose, self.config.stride);
            if self.arrows[0] && self.arrows[1] {
                self.octave = 3;
            } else if self.arrows[2] && self.arrows[3] {
                self.transpose = 0;
            } else if self.shift && self.scale_only {
                match p {
                    93 => self.config.stride = (self.config.stride - 1).max(1),
                    94 => self.config.stride = (self.config.stride + 1).min(8),
                    _ => {}
                }
            } else {
                match p {
                    91 => self.octave = (self.octave + 1).min(8),
                    92 => self.octave = (self.octave - 1).max(-1),
                    93 => self.transpose = (self.transpose - 1).max(-12),
                    _ => self.transpose = (self.transpose + 1).min(12),
                }
            }
            if old != (self.octave, self.transpose, self.config.stride) {
                self.silence();
                self.pro_draw();
                return;
            }
        }
        self.controls();
    }

    // Shift+Note latches the editor. Releasing either key leaves it open.
    pub(super) fn pro_surface(&mut self, event: SurfaceEvent) {
        let p = event.index;
        let down = event.pressed;
        match p {
            SHIFT => {
                if self.shift != down {
                    self.shift = down;
                    self.send(0xb0, SHIFT, if down { 127 } else { 0 });
                    if !self.editing {
                        self.controls();
                    }
                }
            }
            NOTE if down && (self.shift || self.editing) => {
                self.silence();
                self.release_controls();
                self.remote.fill(0);
                self.arrows.fill(false);
                self.editing = !self.editing;
                led::clear();
                self.pro_draw();
                if self.editing {
                    led::set_raw(NOTE, 0xffffff);
                }
            }
            NOTE if self.editing => led::novation_raw(NOTE, 39),
            _ if self.editing => {
                if down && is_grid(p) {
                    self.edit(p);
                }
            }
            91..=94 => self.navigate(p, down),
            _ if is_grid(p) => self.play(slot(p), down, event.value),
            _ if pro_control(p) => {
                let mask = 1u128 << p;
                if (self.buttons & mask != 0) != down {
                    self.buttons ^= mask;
                    self.send(0xb0, p, if down { 127 } else { 0 });
                    led::set_raw(p, if down { 0x00ff00 } else { 0 });
                }
            }
            _ => {}
        }
    }
}
