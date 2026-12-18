// SPDX-License-Identifier: GPL-3.0-only

use super::performance::apply_velocity_curve;
use super::{AftertouchEvent, App, AppId, MidiEvent, MidiPort, SurfaceEvent};
use crate::{
    driver,
    sys::{led, settings},
    utils::device::{Model, is_grid},
};

#[path = "note_pro.rs"]
mod pro;
#[cfg(any(feature = "launchpad-x", feature = "compact-note"))]
#[path = "note_x.rs"]
mod x;
const PRO: bool = cfg!(feature = "launchpad-pro");

// Pro MK3 scale selector rows.
#[cfg(not(any(feature = "launchpad-x", feature = "compact-note")))]
const SCALES: [&[u8]; 16] = [
    &[0, 2, 4, 5, 7, 9, 11],    // Major
    &[0, 2, 3, 5, 7, 8, 10],    // Natural minor
    &[0, 2, 3, 5, 7, 9, 10],    // Dorian
    &[0, 1, 3, 5, 7, 8, 10],    // Phrygian
    &[0, 2, 4, 6, 7, 9, 11],    // Lydian
    &[0, 2, 4, 5, 7, 9, 10],    // Mixolydian
    &[0, 1, 3, 5, 6, 8, 10],    // Locrian
    &[0, 2, 3, 5, 7, 8, 11],    // Harmonic minor
    &[0, 2, 3, 5, 7, 9, 11],    // Melodic minor
    &[0, 2, 4, 7, 9],           // Major pentatonic
    &[0, 3, 5, 7, 10],          // Minor pentatonic
    &[0, 3, 5, 6, 7, 10],       // Blues
    &[0, 2, 4, 6, 8, 10],       // Whole tone
    &[0, 2, 3, 5, 6, 8, 9, 11], // Whole-half diminished
    &[0, 1, 3, 4, 6, 7, 9, 10], // Half-whole diminished
    &[0, 1, 4, 5, 7, 8, 10],    // Phrygian dominant
];
const KEYS: [u8; 12] = [61, 72, 62, 73, 63, 64, 75, 65, 76, 66, 77, 67];
const ROOT: u32 = if cfg!(feature = "launchpad-s-and-mini-common") {
    0xff0000
} else if cfg!(any(feature = "launchpad-x", feature = "compact-note")) {
    0xdf1fff
} else {
    0xff0080
};
const BLUE: u32 = if cfg!(feature = "launchpad-s-and-mini-common") {
    0xff9000
} else if cfg!(any(feature = "launchpad-x", feature = "compact-note")) {
    0x4fbfff
} else {
    0x0060ff
};
const GREEN: u32 = if cfg!(any(feature = "launchpad-x", feature = "compact-note")) {
    0x00ff00
} else {
    0x00ff30
};
const OFF: u8 = 255;

// Physical Note, octave up/down, semitone left/right. Only the grid rotates.
const BUTTONS: [u8; 5] = match Model::current() {
    Model::ProMk3 => [94, 80, 70, 91, 92],
    Model::Pro | Model::X | Model::MiniMk3 | Model::Mk2 | Model::Basic => [96, 91, 92, 93, 94],
};

// Shared by the instrument editor and the Setup CFG page.
#[derive(Clone, Copy)]
pub(super) struct NoteConfig {
    pub(super) channel: u8,
    pub(super) stride: u8,
    pub(super) translate: bool,
}

impl NoteConfig {
    pub(super) const DEFAULT: Self = Self {
        channel: 0,
        stride: if PRO { 7 } else { 5 },
        translate: true,
    };
}

pub struct NoteApp {
    pub(super) scale_only: bool,
    root: u8,
    scale: usize,
    pub(super) config: NoteConfig,
    // LPX Programmer’s Reference pp. 27–28: width is per layout.
    #[cfg(any(feature = "launchpad-x", feature = "compact-note"))]
    x_width: [u8; 2],
    shift: bool,
    arrows: [bool; 4],
    octave: i16,
    transpose: i16,
    pitches: [u8; 64],
    held: [bool; 64],
    buttons: u128,
    pressure: u8,
    local: [u8; 128],
    remote: [u8; 128],
    note_ticks: u16,
    editing: bool,
    requested: Option<AppId>,
}

fn index(slot: usize) -> u8 {
    11 + slot as u8 / 8 * 10 + slot as u8 % 8
}
// Live follows the physical surface. Standalone instruments rotate the grid.
fn grid_led(pad: u8, color: u32) {
    #[cfg(feature = "launchpad-x")]
    led::set_raw(pad, color);
    #[cfg(not(feature = "launchpad-x"))]
    led::set(pad, color);
}

fn slot(pad: u8) -> usize {
    ((pad / 10 - 1) * 8 + pad % 10 - 1) as usize
}

impl NoteApp {
    pub const fn new() -> Self {
        Self {
            scale_only: false,
            root: 0,
            #[cfg(any(feature = "launchpad-x", feature = "compact-note"))]
            x_width: [5, 1],
            shift: false,
            arrows: [false; 4],
            config: NoteConfig::DEFAULT,
            scale: if PRO { 25 } else { 0 },
            octave: 3,
            transpose: 0,
            pitches: [OFF; 64],
            held: [false; 64],
            buttons: 0,
            pressure: 0,
            local: [0; 128],
            remote: [0; 128],
            note_ticks: 0,
            editing: false,
            requested: None,
        }
    }

    // Launchpad Pro Programmer's Reference pp. 6–8, and Launchpad X User
    // Guide pp. 18–21. In Scale mode each step advances one scale degree.
    fn pitch(&self, i: usize) -> u8 {
        let chromatic_pro = PRO && !self.scale_only;
        let intervals = self.intervals();
        #[cfg(any(feature = "launchpad-x", feature = "compact-note"))]
        let Some(step) = self.x_step(i, intervals.len()) else {
            return OFF;
        };
        #[cfg(not(any(feature = "launchpad-x", feature = "compact-note")))]
        let step = i / 8
            * (if chromatic_pro {
                5
            } else {
                self.config.stride as usize
            })
            + i % 8;
        let offset = if self.scale_only {
            12 * (step / intervals.len()) as i16 + intervals[step % intervals.len()] as i16
        } else {
            step as i16
        };
        let root = if chromatic_pro { 0 } else { self.root };
        let n = 12 * self.octave + root as i16 + self.transpose + offset;
        if (0..128).contains(&n) { n as u8 } else { OFF }
    }

    fn intervals(&self) -> &'static [u8] {
        #[cfg(any(feature = "launchpad-x", feature = "compact-note"))]
        {
            self.x_intervals()
        }
        #[cfg(not(any(feature = "launchpad-x", feature = "compact-note")))]
        {
            if PRO {
                pro::SCALES[self.scale]
            } else {
                SCALES[self.scale]
            }
        }
    }

    #[cfg_attr(feature = "launchpad-mk2", inline(never))]
    fn key_color(&self, key: u8, background: u32) -> u32 {
        let interval = (12 + key - self.root) % 12;
        if interval == 0 {
            ROOT
        } else if self.intervals().contains(&interval) {
            BLUE
        } else {
            background
        }
    }

    fn draw_pad(&self, i: usize) {
        let n = self.pitches[i];
        if PRO {
            return self.pro_pad(i, n);
        }
        let color = if n == OFF {
            if cfg!(any(feature = "launchpad-x", feature = "compact-note")) {
                0
            } else {
                0x200000
            }
        } else if self.local[n as usize] != 0 || self.remote[n as usize] != 0 {
            GREEN
        } else {
            self.key_color((n as i16 - self.transpose).rem_euclid(12) as u8, 0)
        };
        grid_led(index(i), color);
    }

    fn refresh(&self, pitch: u8) {
        if !self.editing {
            for (i, &n) in self.pitches.iter().enumerate() {
                if n == pitch {
                    self.draw_pad(i);
                }
            }
        }
    }

    fn navigation(&self) -> [bool; 4] {
        let base = 12 * self.octave + self.root as i16 + self.transpose;
        [
            self.octave < 10 && base <= 115,
            self.octave > 0,
            self.transpose > -12,
            self.transpose < 12 && base < 127,
        ]
    }

    fn draw(&mut self) {
        if PRO {
            return self.pro_draw();
        }
        #[cfg(any(feature = "launchpad-x", feature = "compact-note"))]
        if self.editing {
            return self.x_settings();
        }
        #[cfg(any(feature = "launchpad-x", feature = "compact-note"))]
        self.x_controls();
        #[cfg(not(any(feature = "launchpad-x", feature = "compact-note")))]
        {
            led::set_raw(
                BUTTONS[0],
                if self.editing {
                    GREEN
                } else if self.scale_only {
                    ROOT
                } else {
                    BLUE
                },
            );
            for (i, &button) in BUTTONS[1..].iter().enumerate() {
                let enabled = self.navigation()[i];
                led::set_raw(
                    button,
                    if !enabled {
                        0
                    } else if i < 2 {
                        0x003080
                    } else {
                        0x006020
                    },
                );
            }
        }
        for i in 0..64 {
            if self.editing {
                let pad = index(i);
                let color = match pad {
                    81..=88 => {
                        if pad - 80 == self.config.stride {
                            0xffffff
                        } else {
                            0x402000
                        }
                    }
                    41..=48 | 51..=58 => {
                        if i - 24 == self.scale {
                            0xffffff
                        } else {
                            0x001040
                        }
                    }
                    11..=18 | 21..=28 => {
                        if i == self.config.channel as usize {
                            GREEN
                        } else {
                            0x003010
                        }
                    }
                    _ => KEYS
                        .iter()
                        .position(|&k| k == pad)
                        .map_or(0, |k| self.key_color(k as u8, 0x151515)),
                };
                led::set(pad, color);
            } else {
                self.pitches[i] = self.pitch(i);
                self.draw_pad(i);
            }
        }
    }

    #[cfg(not(any(feature = "launchpad-x", feature = "compact-note")))]
    fn configure(&mut self, pad: u8) {
        match pad {
            81..=88 => self.config.stride = pad - 80,
            41..=48 | 51..=58 => self.scale = slot(pad) - 24,
            11..=18 | 21..=28 => {
                self.config.channel = slot(pad) as u8;
                self.remote.fill(0);
            }
            _ => {
                if let Some(k) = KEYS.iter().position(|&k| k == pad) {
                    self.root = k as u8;
                }
            }
        }
        // A new tonic near the top may require moving down an octave.
        while self.octave > 0 && self.pitch(0) == OFF {
            self.octave -= 1;
        }
        self.draw();
    }

    #[cfg_attr(feature = "launchpad-mk2", inline(never))]
    fn send(&self, status: u8, n: u8, v: u8) {
        driver::send_midi(MidiPort::Midi, &[status | self.config.channel, n, v]);
    }

    // Overlapping pads share one voice. Release it only on the last lift.
    fn play(&mut self, i: usize, pressed: bool, value: u8) {
        let n = self.pitches[i];
        if n == OFF || self.held[i] == pressed {
            return;
        }
        self.held[i] = pressed;
        let count = &mut self.local[n as usize];
        if pressed {
            *count += 1;
            if *count == 1 {
                let v = settings::with(|s| {
                    if s.velocity_enabled == 0 {
                        127
                    } else {
                        apply_velocity_curve(s.velocity_curve, value).max(1)
                    }
                });
                self.send(0x90, n, v);
            }
        } else {
            *count -= 1;
            if *count == 0 {
                self.send(0x80, n, 0);
            }
        }
        self.refresh(n);
    }

    #[cfg_attr(feature = "launchpad-mk2", inline(never))]
    fn release_controls(&mut self) {
        while self.buttons != 0 {
            let p = self.buttons.trailing_zeros() as u8;
            self.buttons &= self.buttons - 1;
            self.send(0xb0, p, 0);
            led::set_raw(p, 0);
        }
    }

    #[cfg_attr(feature = "launchpad-mk2", inline(never))]
    fn silence(&mut self) {
        if self.pressure != 0 {
            driver::send_midi(MidiPort::Midi, &[0xd0 | self.config.channel, 0]);
            self.pressure = 0;
        }
        for (n, &count) in self.local.iter().enumerate() {
            if count != 0 {
                self.send(0x80, n as u8, 0);
            }
        }
        self.local.fill(0);
        self.held.fill(false);
    }
}

impl App for NoteApp {
    fn on_enter(&mut self) {
        self.draw();
    }
    fn on_exit(&mut self) {
        self.silence();
        self.release_controls();
        if self.shift {
            self.send(0xb0, 80, 0);
        }
        self.shift = false;
        self.arrows.fill(false);
        self.remote.fill(0);
        self.note_ticks = 0;
        self.editing = false;
    }

    fn on_surface(&mut self, event: SurfaceEvent) {
        if PRO {
            return self.pro_surface(event);
        }
        let p = event.index;
        if p == BUTTONS[0] {
            if event.pressed {
                #[cfg(any(feature = "launchpad-x", feature = "compact-note"))]
                if self.editing {
                    self.editing = false;
                    self.draw();
                    return;
                }
                self.note_ticks = 1;
            } else if self.note_ticks != 0 {
                self.note_ticks = 0;
                if self.editing {
                    self.editing = false;
                    self.draw();
                    return;
                }
                #[cfg(not(any(feature = "launchpad-x", feature = "compact-note")))]
                {
                    self.requested = Some(if self.scale_only {
                        AppId::Note
                    } else {
                        AppId::Scale
                    });
                }
            }
        } else if is_grid(p) {
            if !self.editing {
                self.play(slot(p), event.pressed, event.value);
            } else if event.pressed {
                #[cfg(any(feature = "launchpad-x", feature = "compact-note"))]
                self.x_configure(p);
                #[cfg(not(any(feature = "launchpad-x", feature = "compact-note")))]
                self.configure(p);
            }
        } else if let Some(direction) = BUTTONS[1..].iter().position(|&b| b == p) {
            if event.pressed && !self.editing && self.navigation()[direction] {
                self.silence();
                match direction {
                    0 => self.octave += 1,
                    1 => self.octave -= 1,
                    2 => self.transpose -= 1,
                    _ => self.transpose += 1,
                }
                self.draw();
            }
        }
    }

    fn on_tick(&mut self) {
        if self.note_ticks != 0 && !self.editing {
            self.note_ticks += 1;
            if self.note_ticks >= 351 {
                self.silence();
                self.release_controls();
                // Consume the opening release. A new Note press closes the editor.
                #[cfg(any(feature = "launchpad-x", feature = "compact-note"))]
                {
                    self.note_ticks = 0;
                }
                self.editing = true;
                self.draw();
            }
        }
    }

    fn take_requested_app_switch(&mut self) -> Option<AppId> {
        self.requested.take()
    }

    fn on_aftertouch(&mut self, event: AftertouchEvent) {
        if !is_grid(event.index) || !self.held[slot(event.index)] {
            return;
        }
        let v = event.value.min(127);
        match settings::with(|s| s.aftertouch_mode) {
            1 => self.send(0xa0, self.pitches[slot(event.index)], v),
            2 => {
                self.pressure = v;
                driver::send_midi(MidiPort::Midi, &[0xd0 | self.config.channel, v]);
            }
            _ => {}
        }
    }

    fn on_midi(&mut self, event: MidiEvent) {
        if (PRO && self.editing)
            || event.port != MidiPort::Midi
            || event.status & 15 != self.config.channel
            || event.data1 > 127
            || event.data2 > 127
        {
            return;
        }
        let active = match event.status & 0xf0 {
            0xb0 if pro_control(event.data1) => {
                led::novation_raw(event.data1, event.data2);
                return;
            }
            0x80 => false,
            0x90 => event.data2 != 0,
            _ => return,
        };
        self.remote[event.data1 as usize] = if active { event.data2 } else { 0 };
        self.refresh(event.data1);
    }
}

// Original Pro Programmer’s Reference, Note Layout (p. 6). Reserve Note
// with Shift for the editor and arrows for transposition.
fn pro_control(p: u8) -> bool {
    Model::current() == Model::Pro
        && Model::Pro.legacy_button_cc_index(p).is_some()
        && !BUTTONS[1..].contains(&p)
}
