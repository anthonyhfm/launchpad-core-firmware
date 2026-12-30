// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

//! Single-page editor. Playback, recording, note ownership and storage
//! are shared with the full sequencer.
use super::{colors::*, *};

const PRO: bool = cfg!(feature = "launchpad-pro");
const MINI: bool = cfg!(feature = "launchpad-mini-mk3");
const PLAY: u8 = if PRO || MINI { 19 } else { 49 };
const SHIFT: u8 = if PRO { 80 } else { 96 };
const RECORD: u8 = if PRO {
    10
} else if MINI {
    49
} else {
    19
};
const RECORD_ALT: u8 = if PRO {
    1
} else if cfg!(feature = "launchpad-x") {
    98
} else {
    RECORD
};
const MUTE: u8 = if PRO { 3 } else { 39 };

impl Sequencer {
    pub(super) fn preview_off(&mut self) {
        for i in 0..8 {
            let n = core::mem::replace(&mut self.preview[i], NONE);
            if n != NONE {
                self.pad_voice(n, 0);
            }
        }
    }
    fn preview(&mut self, s: u8) {
        if self.player.playing {
            return;
        }
        let channel = self.channel();
        for (i, e) in self.project.notes(self.pattern(), s).iter().enumerate() {
            let n = self.project.midi(self.track, e[2]);
            if n != NONE && !self.input.sounding(n) {
                self.preview[i] = n;
                self.player.live(channel, n, e[3]);
            }
        }
    }
    fn release(&mut self) {
        self.preview_off();
        for i in 0..32 {
            self.key_off(i);
        }
        self.held_step = NONE;
        self.release_input(self.channel());
    }
    pub(super) fn blur(&mut self) {
        self.release();
        self.clear = false;
        self.mute_key = false;
        self.shift = false;
    }
    fn key_off(&mut self, k: usize) {
        let n = core::mem::replace(&mut self.held[k], NONE);
        if n != NONE && !self.input.sounding(n) {
            self.finish_take(n);
            self.pad_voice(n, 0);
        }
    }
    fn assign(&mut self, s: u8, n: u8) {
        if !self.project.assign(self.pattern(), s, n, 96, NONE, true) {
            self.feedback(false);
        }
    }
    fn grid(&mut self, i: u8, down: bool, v: u8) {
        if i < 32 {
            if !down {
                if self.held_step == i {
                    self.held_step = NONE;
                    self.preview_off();
                }
                return;
            }
            self.preview_off();
            // Extend a gate through the second pad, across the loop if needed.
            if self.shift && self.held_step != NONE {
                let gate = ((i.wrapping_sub(self.held_step) & 31) + 1) * 6;
                for e in self.project.edit(self.pattern(), self.held_step) {
                    e[4] = gate;
                }
                return;
            }
            self.held_step = NONE;
            self.selected[self.track] = i;
            if self.clear {
                self.project.clear_step(self.pattern(), i);
                return;
            }
            self.held_step = i;
            if self.held.iter().all(|&n| n == NONE) {
                self.preview(i);
                return;
            }
            for k in 0..32 {
                let n = self.held[k];
                if n != NONE {
                    self.assign(i, n);
                }
            }
        } else {
            let k = (i - 32) as usize;
            if !down {
                self.key_off(k);
                return;
            }
            let n = self.pitch(i);
            if n == NONE {
                return;
            }
            if self.held_step != NONE {
                self.preview_off();
                self.assign(self.held_step, n);
                return;
            }
            if let Some(old) = self.held.iter().position(|&x| x == n) {
                self.key_off(old);
            }
            #[cfg(feature = "pressure-sensitive")]
            let v = super::super::note::NoteApp::velocity(v);
            self.held[k] = n;
            self.pad_voice(n, v);
            self.recording(self.track, n, v);
        }
    }
    fn control(&mut self, k: u8, down: bool) {
        if k == SHIFT {
            self.shift = down;
            return;
        }
        if k == MUTE {
            self.mute_key = down;
            if !PRO {
                self.clear = down && self.shift;
            }
            return;
        }
        if PRO && k == 50 {
            self.clear = down;
            return;
        }
        if !down {
            return;
        }
        if k == PLAY {
            self.preview_off();
            if self.player.playing {
                self.stop();
            } else {
                self.player.start(&mut self.project, self.shift, false);
            }
        } else if k == RECORD || k == RECORD_ALT {
            self.end_recording();
            if self.shift {
                self.unquantized = !self.unquantized;
            } else {
                self.record = !self.record;
            }
        } else if PRO && (5..=8).contains(&k)
            || !PRO && (self.shift || self.mute_key) && (91..=94).contains(&k)
        {
            let t = (k - if PRO { 5 } else { 91 }) as usize;
            if self.mute_key {
                self.player.mute ^= 1 << t;
                if !self.player.audible(t) {
                    self.player.silence(t);
                }
            } else {
                self.release();
                self.track = t;
            }
        } else if k == 89 || k == 79 {
            if self.held_step != NONE {
                for e in self.project.edit(self.pattern(), self.held_step) {
                    e[3] = if k == 89 {
                        e[3].saturating_add(8).min(127)
                    } else {
                        e[3].saturating_sub(8).max(1)
                    };
                }
            } else {
                self.project.swing = if k == 89 {
                    (self.project.swing + 1).min(80)
                } else {
                    (self.project.swing - 1).max(20)
                };
            }
        } else if (91..=94).contains(&k) {
            let up = k == 91 || k == 94;
            let [_, kind, base] = &mut self.project.tracks[self.track];
            let (value, step, min, max) = if k < 93 {
                (&mut self.project.bpm, 1, 40, 240)
            } else if *kind == 0 {
                (base, 4, 0, 120)
            } else {
                (base, 12, 0, 108)
            };
            *value = if up {
                value.saturating_add(step).min(max)
            } else {
                value.saturating_sub(step).max(min)
            };
        }
    }
    pub(super) fn surface(&mut self, e: SurfaceEvent) {
        if is_grid(e.index) {
            self.grid(grid_index(e.index), e.pressed, e.value.clamp(1, 127));
        } else {
            self.control(e.index, e.pressed);
        }
        self.draw();
    }
    #[inline(never)]
    pub fn draw(&self) {
        let p = &self.project;
        let t = self.track;
        let kind = p.tracks[t][1];
        let playing = self.player.playing;
        let pos = if playing {
            self.player.step(t)
        } else {
            self.selected[t]
        };
        let pattern = self.pattern();
        let held = if self.held_step == NONE {
            &[][..]
        } else {
            p.notes(pattern, self.held_step)
        };
        // Each step has a playing pad four rows below it.
        for i in 0..32 {
            let pad = 81 - i / 8 * 10 + i % 8;
            let on = !p.notes(pattern, i).is_empty();
            let step = if self.held_step == i {
                RED
            } else if pos == i {
                // A fixed highlight replaces the stopped cursor's pulse.
                if !playing && on { ACTIVE } else { WHITE }
            } else if on {
                BLUE
            } else {
                DARK
            };
            led::set(pad, step);
            let n = self.pitch(i + 32);
            let key = if n == NONE {
                0
            } else if held.iter().any(|e| p.matches(e, n, NONE)) {
                RED
            } else if self.player.sounding(t, n) || self.player.live_note(n) {
                WHITE
            } else if kind != 0 && n % 12 == p.root {
                ROOT[t]
            } else {
                TRACK[t]
            };
            led::set(pad - 40, key);
        }
        for i in 0..4 {
            if PRO {
                led::set_raw(91 + i as u8, DIM[t]);
            }
            led::set_raw(
                (if PRO { 5 } else { 91 }) + i as u8,
                if self.mute_key {
                    if self.player.audible(i) { BLUE } else { GREY }
                } else if i == t {
                    TRACK[i]
                } else {
                    DIM[i]
                },
            );
        }
        led::set_raw(
            PLAY,
            if self.feedback != 0 {
                if self.error { RED } else { GREEN }
            } else if playing {
                ACTIVE
            } else if self.shift {
                AMBER
            } else {
                DARK
            },
        );
        if PRO {
            led::set_raw(50, if self.clear { RED } else { DARK });
        }
        led::set_raw(
            MUTE,
            if !PRO && self.clear {
                RED
            } else if self.mute_key {
                BLUE
            } else {
                GREY
            },
        );
        let record = if self.shift {
            record_quantize(self.unquantized)
        } else if self.record {
            RED
        } else {
            DARK
        };
        led::set_raw(RECORD, record);
        if RECORD_ALT != RECORD {
            led::set_raw(RECORD_ALT, record);
        }
        led::set_raw(SHIFT, if self.shift { AMBER } else { GREY });
    }
}
