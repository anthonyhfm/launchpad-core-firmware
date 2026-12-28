// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

// Original Launchpad Pro only. Scale order, navigation and colours adapted
// from lpp-performance-cfw note.c and scale.c.
use super::*;

const SHIFT: u8 = 80;
const NOTE: u8 = 96;
const MAGENTA: u32 = 0xff00ff;
const PURPLE: u32 = 0x5000ff;
const DIM: u32 = 0x1c1c1c;

pub(super) struct Controls {
    shift: bool,
    arrows: [bool; 4],
    buttons: u128,
}

impl Controls {
    pub(super) const NEW: Self = Self {
        shift: false,
        arrows: [false; 4],
        buttons: 0,
    };
}

impl NoteApp {
    pub(super) fn draw_pad(&self, i: usize) {
        let n = self.grid.pitches[i];
        let p = index(i);
        let color = if n == OFF {
            0x1c0000
        } else if self.grid.local[n as usize] != 0 {
            0x00ff00
        } else if self.grid.remote[n as usize] != 0 {
            led::novation(p, self.grid.remote[n as usize]);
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
                } else if scales::MASKS[scale] & (1 << degree) != 0 {
                    0x00a4ff
                } else {
                    0
                }
            }
        };
        led::set(p, color);
    }

    pub(super) fn draw_menu(&self) {
        for i in 0..64 {
            let p = index(i);
            let color = match p {
                58 | 81..=88 if self.chord_mode => 0,
                88 => {
                    if self.scale_only {
                        0x50ff00
                    } else {
                        0x103000
                    }
                }
                58 => {
                    if self.config.translate {
                        0xffff00
                    } else {
                        0x303000
                    }
                }
                81..=87 => {
                    if p == 88 - self.config.stride {
                        0xff5000
                    } else {
                        0x541800
                    }
                }
                11..=48 => {
                    if i == self.scale {
                        PURPLE
                    } else {
                        MAGENTA
                    }
                }
                _ => {
                    let Some(k) = piano_key(p) else { continue };
                    let interval = (k + 12 - self.root) % 12;
                    if interval == 0 {
                        0x0000ff
                    } else if scales::MASKS[self.scale] & (1 << interval) != 0 {
                        0x00ffff
                    } else {
                        0x001c1c
                    }
                }
            };
            led::set(p, color);
        }
    }

    fn edit(&mut self, p: u8) {
        match p {
            58 | 81..=88 if self.chord_mode => return,
            88 => self.toggle_scale(),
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
                if let Some(root) = piano_key(p) {
                    if self.root != root {
                        self.octave = 3;
                    }
                    self.root = root;
                }
            }
        }
        self.draw_menu();
    }

    pub(super) fn chord_shift(&self) {
        led::set_raw(SHIFT, if self.controls.shift { 0xffffff } else { DIM });
    }

    pub(super) fn controls(&self) {
        if self.chord_mode {
            self.chord_shift();
            return;
        }
        const OCT: [u32; 6] = [0x00001c, 0x00007c, 0x0000ff, 0x5000ff, 0xa000ff, 0xff00ff];
        const TRANS: [u32; 13] = [
            0x001c00, 0x005400, 0x007c00, 0x00a800, 0x00d000, 0x00ff00, 0x3cff00, 0x5cff00,
            0x7cff00, 0x9cff00, 0xbcff00, 0xdcff00, 0xffff00,
        ];
        led::set_raw(SHIFT, if self.controls.shift { 0xffffff } else { DIM });
        led::set_raw(NOTE, if self.controls.shift { DIM } else { 0 });
        led::set_raw(91, OCT[(self.octave - 3).max(0) as usize]);
        led::set_raw(92, OCT[(3 - self.octave).max(0) as usize]);
        for (i, d) in [-self.transpose, self.transpose].into_iter().enumerate() {
            let color = if self.controls.shift && self.scale_only {
                if self.controls.arrows[i + 2] {
                    0xffffff
                } else {
                    DIM
                }
            } else {
                TRANS[d.max(0) as usize]
            };
            led::set_raw(93 + i as u8, color);
        }
    }

    fn release_controls(&mut self) {
        while self.controls.buttons != 0 {
            let p = self.controls.buttons.trailing_zeros() as u8;
            self.controls.buttons &= self.controls.buttons - 1;
            self.send(0xb0, p, 0);
            led::set_raw(p, 0);
        }
    }

    pub(super) fn reset_controls(&mut self) {
        self.release_controls();
        if self.controls.shift {
            self.send(0xb0, SHIFT, 0);
        }
        self.controls.shift = false;
        self.controls.arrows.fill(false);
    }

    fn navigate(&mut self, p: u8, pressed: bool) {
        self.controls.arrows[(p - 91) as usize] = pressed;
        if pressed {
            let old = (self.octave, self.transpose, self.config.stride);
            if self.controls.arrows[0] && self.controls.arrows[1] {
                self.octave = 3;
            } else if self.controls.arrows[2] && self.controls.arrows[3] {
                self.transpose = 0;
            } else if self.controls.shift && self.scale_only {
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
                self.draw();
                return;
            }
        }
        self.controls();
    }

    // Shift+Note latches the editor. Releasing either key leaves it open.
    pub(super) fn surface(&mut self, event: SurfaceEvent) {
        let p = event.index;
        let down = event.pressed;
        match p {
            SHIFT => {
                if self.controls.shift != down {
                    self.controls.shift = down;
                    self.send(0xb0, SHIFT, if down { 127 } else { 0 });
                    if !self.editing {
                        self.controls();
                    }
                }
            }
            NOTE if down && (self.controls.shift || self.editing) => {
                self.silence();
                self.release_controls();
                self.grid.remote.fill(0);
                self.controls.arrows.fill(false);
                self.editing = !self.editing;
                led::clear();
                self.draw();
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
            _ if control(p) => {
                let mask = 1u128 << p;
                if (self.controls.buttons & mask != 0) != down {
                    self.controls.buttons ^= mask;
                    self.send(0xb0, p, if down { 127 } else { 0 });
                    led::set_raw(p, if down { 0x00ff00 } else { 0 });
                }
            }
            _ => {}
        }
    }
}

// Original Pro Programmer’s Reference, Note Layout (p. 6). Reserve Note
// with Shift for the editor and arrows for transposition.
pub(super) fn control(p: u8) -> bool {
    Model::Pro.legacy_button_cc_index(p).is_some() && !BUTTONS[1..].contains(&p)
}
