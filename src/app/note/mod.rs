// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

use super::performance::apply_velocity_curve;
use super::{AftertouchEvent, App, AppId, MidiEvent, MidiPort, SurfaceEvent};
use crate::utils::layout::grid_pad as index;
use crate::{
    driver,
    sys::{led, settings},
    utils::device::{Model, is_grid},
};

#[cfg(test)]
#[path = "grid/lib.rs"]
mod instrument_grid;
use instrument_grid::{Grid, Layout};
mod chord;
#[cfg(not(feature = "launchpad-pro"))]
mod modern;
#[cfg(feature = "launchpad-pro")]
mod pro;
mod scales;
use scales::intervals;

const PRO: bool = cfg!(feature = "launchpad-pro");
const OFF: u8 = 255;
const PIANO: [u8; 12] = [51, 62, 52, 63, 53, 54, 65, 55, 66, 56, 67, 57];

fn piano_key(pad: u8) -> Option<u8> {
    const KEYS: [u8; 17] = {
        let mut keys = [OFF; 17];
        let mut i = 0;
        while i < PIANO.len() {
            keys[(PIANO[i] - 51) as usize] = i as u8;
            i += 1;
        }
        keys
    };
    let key = *KEYS.get(pad.wrapping_sub(51) as usize)?;
    (key != OFF).then_some(key)
}

// Physical Note, octave up/down, semitone left/right. Only the grid rotates.
pub(super) const BUTTONS: [u8; 5] = match Model::current() {
    Model::ProMk3 => [94, 80, 70, 91, 92],
    Model::Pro | Model::X | Model::MiniMk3 | Model::Mk2 | Model::Basic => [96, 91, 92, 93, 94],
};

// Shared by the instrument editor and the Setup CFG page.
#[derive(Clone, Copy)]
pub(super) struct NoteConfig {
    pub(super) channel: u8,
    #[cfg(feature = "launchpad-pro")]
    pub(super) stride: u8,
    #[cfg(feature = "launchpad-pro")]
    pub(super) translate: bool,
}

impl NoteConfig {
    pub(super) const DEFAULT: Self = Self {
        channel: 0,
        #[cfg(feature = "launchpad-pro")]
        stride: 7,
        #[cfg(feature = "launchpad-pro")]
        translate: true,
    };
}

pub struct NoteApp {
    pub(super) chord_mode: bool,
    grid: Grid,
    chord_octave: u8,
    pub(super) scale_only: bool,
    root: u8,
    scale: usize,
    pub(super) config: NoteConfig,
    // LPX Programmer’s Reference pp. 27–28: width is per layout.
    #[cfg(not(feature = "launchpad-pro"))]
    width: [u8; 2],
    #[cfg(feature = "launchpad-pro")]
    controls: pro::Controls,
    octave: i16,
    transpose: i16,
    pressure: u8,
    #[cfg(any(feature = "launchpad-x", feature = "compact-note"))]
    note_ticks: u16,
    editing: bool,
    requested: Option<AppId>,
}

// Live follows the physical surface. Standalone instruments rotate the grid.
#[cfg(not(feature = "launchpad-pro"))]
fn grid_led(pad: u8, color: u32) {
    #[cfg(any(feature = "launchpad-x", feature = "launchpad-pro-mk3"))]
    led::set_raw(pad, color);
    #[cfg(not(any(feature = "launchpad-x", feature = "launchpad-pro-mk3")))]
    led::set(pad, color);
}

fn slot(pad: u8) -> usize {
    ((pad / 10 - 1) * 8 + pad % 10 - 1) as usize
}

#[inline(never)]
fn send(status: u8, n: u8, v: u8) {
    driver::send_midi(MidiPort::Midi, &[status, n, v]);
}

impl NoteApp {
    pub const fn new() -> Self {
        Self {
            chord_mode: false,
            grid: Grid::NEW,
            chord_octave: 4,
            scale_only: false,
            root: 0,
            #[cfg(not(feature = "launchpad-pro"))]
            width: [5, 1],
            #[cfg(feature = "launchpad-pro")]
            controls: pro::Controls::NEW,
            config: NoteConfig::DEFAULT,
            scale: if PRO { 25 } else { 0 },
            octave: 3,
            transpose: 0,
            pressure: 0,
            #[cfg(any(feature = "launchpad-x", feature = "compact-note"))]
            note_ticks: 0,
            editing: false,
            requested: None,
        }
    }

    // Launchpad Pro Programmer's Reference pp. 6–8, and Launchpad X User
    // Guide pp. 18–21. In Scale mode each step advances one scale degree.
    #[inline(never)]
    fn pitch(&self, i: usize) -> u8 {
        let chromatic_pro = PRO && !self.scale_only;
        let intervals = intervals(self.scale);
        #[cfg(not(feature = "launchpad-pro"))]
        let Some(step) = self.step(i, intervals.len()) else {
            return OFF;
        };
        #[cfg(feature = "launchpad-pro")]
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

    #[cfg(feature = "launchpad-pro-mk3")]
    pub(super) fn set_editing(&mut self, editing: bool) {
        self.editing = editing;
    }

    #[cfg(feature = "launchpad-pro")]
    fn draw_mode_led(&self) {
        // Match the selected instrument in Setup.
        let color = if self.chord_mode {
            0xff8000
        } else if self.scale_only {
            0xff0080
        } else {
            0x0080ff
        };
        led::set_raw(99, color);
    }

    fn draw(&mut self) {
        #[cfg(feature = "launchpad-pro")]
        self.draw_mode_led();
        if self.editing {
            self.draw_menu();
            return;
        }
        if self.chord_mode {
            self.draw_chords();
            return;
        }
        self.controls();
        for i in 0..64 {
            self.grid.pitches[i] = self.pitch(i);
            self.draw_pad(i);
        }
    }

    fn toggle_scale(&mut self) {
        self.scale_only = !self.scale_only;
        #[cfg(feature = "launchpad-pro")]
        self.draw_mode_led();
        #[cfg(any(feature = "launchpad-pro", feature = "compact-note"))]
        {
            self.requested = Some(if self.scale_only {
                AppId::Scale
            } else {
                AppId::Note
            });
        }
    }

    #[inline(never)]
    fn refresh(&self, pitch: u8) {
        if self.chord_mode && !self.editing {
            self.paint_chords();
        } else if !self.editing {
            for (i, &n) in self.grid.pitches.iter().enumerate() {
                if n == pitch {
                    self.draw_pad(i);
                }
            }
        }
    }

    fn send(&self, status: u8, n: u8, v: u8) {
        send(status | self.config.channel, n, v)
    }

    fn velocity(value: u8) -> u8 {
        settings::with(|s| {
            if s.velocity_enabled == 0 {
                127
            } else {
                apply_velocity_curve(s.velocity_curve, value).max(1)
            }
        })
    }

    fn play(&mut self, i: usize, pressed: bool, value: u8) {
        let velocity = if pressed { Self::velocity(value) } else { 0 };
        let layout = self.chord_mode.then(|| self.layout());
        self.grid
            .play(i, velocity, layout, self.config.channel, send);
        self.refresh(self.grid.pitches[i]);
    }

    #[inline(never)]
    fn silence(&mut self) {
        if self.pressure != 0 {
            driver::send_midi(MidiPort::Midi, &[0xd0 | self.config.channel, 0]);
            self.pressure = 0;
        }
        self.grid.silence(self.config.channel, send);
    }
}

#[cfg(not(feature = "launchpad-pro"))]
impl NoteApp {
    fn set_channel(&mut self, channel: usize) {
        self.config.channel = channel as u8;
        self.grid.remote.fill(0);
    }

    #[inline(never)]
    fn key_color(&self, key: u8, background: u32) -> u32 {
        let interval = (12 + key - self.root) % 12;
        if interval == 0 {
            Self::ROOT
        } else if scales::MASKS[self.scale] & (1 << interval) != 0 {
            Self::IN_SCALE
        } else {
            background
        }
    }

    fn draw_pad(&self, i: usize) {
        let n = self.grid.pitches[i];
        let color = if n == OFF {
            Self::INVALID
        } else if self.grid.local[n as usize] != 0 || self.grid.remote[n as usize] != 0 {
            Self::ACTIVE
        } else {
            self.key_color((n as i16 - self.transpose).rem_euclid(12) as u8, 0)
        };
        grid_led(index(i), color);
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

    #[inline(never)]
    fn surface(&mut self, event: SurfaceEvent) {
        let p = event.index;
        #[cfg(any(feature = "launchpad-x", feature = "compact-note"))]
        if p == BUTTONS[0] {
            if event.pressed && self.editing {
                self.editing = false;
                self.draw();
            } else {
                self.note_ticks = u16::from(event.pressed);
            }
            return;
        }
        if is_grid(p) {
            if !self.editing {
                self.play(slot(p), event.pressed, event.value);
            } else if event.pressed {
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
}

impl App for NoteApp {
    fn on_enter(&mut self) {
        self.draw();
    }
    #[inline(never)]
    fn on_exit(&mut self) {
        self.silence();
        #[cfg(feature = "launchpad-pro")]
        self.reset_controls();
        #[cfg(any(feature = "launchpad-x", feature = "compact-note"))]
        {
            self.note_ticks = 0;
        }
        self.grid.remote.fill(0);
        self.editing = false;
    }

    #[inline(never)]
    fn on_surface(&mut self, event: SurfaceEvent) {
        if self.chord_mode && !self.editing && self.chord_controls(event) {
            return;
        }
        self.surface(event);
    }

    #[inline(never)]
    fn on_tick(&mut self) {
        #[cfg(any(feature = "launchpad-x", feature = "compact-note"))]
        if self.note_ticks != 0 && !self.editing {
            self.note_ticks += 1;
            if self.note_ticks >= 351 {
                self.silence();
                // Consume the opening release. A new Note press closes the editor.
                self.note_ticks = 0;
                self.editing = true;
                self.draw();
            }
        }
    }

    fn take_requested_app_switch(&mut self) -> Option<AppId> {
        self.requested.take()
    }

    #[inline(never)]
    fn on_aftertouch(&mut self, event: AftertouchEvent) {
        if !is_grid(event.index) {
            return;
        }
        let i = slot(event.index);
        let notes = self.grid.notes(i, self.chord_mode);
        if notes.is_empty() {
            return;
        }
        let v = event.value.min(127);
        match settings::with(|s| s.aftertouch_mode) {
            1 => {
                for &n in notes {
                    self.send(0xa0, n, v);
                }
            }
            2 => {
                self.pressure = v;
                driver::send_midi(MidiPort::Midi, &[0xd0 | self.config.channel, v]);
            }
            _ => {}
        }
    }

    #[inline(never)]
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
            #[cfg(feature = "launchpad-pro")]
            0xb0 if pro::control(event.data1)
                && !(self.chord_mode && event.data1 == chord::CLEAR) =>
            {
                led::novation_raw(event.data1, event.data2);
                return;
            }
            0x80 => false,
            0x90 => event.data2 != 0,
            _ => return,
        };
        self.grid.remote[event.data1 as usize] = if active { event.data2 } else { 0 };
        self.refresh(event.data1);
    }
}
