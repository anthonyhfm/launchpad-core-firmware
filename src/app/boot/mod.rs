// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use crate::app::{AftertouchEvent, App, AppId, MidiEvent, SurfaceEvent};
use crate::sys::led;

include!(concat!(env!("OUT_DIR"), "/boot.rs"));

pub struct BootApp {
    tick: u16,
    offset: usize,
    requested_switch: Option<AppId>,
}

pub type BootAnimationApp = BootApp;

impl BootApp {
    pub const fn new() -> Self {
        Self {
            tick: 0,
            offset: 0,
            requested_switch: None,
        }
    }
}

impl App for BootApp {
    fn on_enter(&mut self) {
        self.tick = 0;
        self.offset = 0;
        self.requested_switch = None;
        led::clear();
    }

    fn on_exit(&mut self) {}

    fn on_surface(&mut self, _event: SurfaceEvent) {}

    fn on_midi(&mut self, _event: MidiEvent) {}

    fn on_aftertouch(&mut self, _event: AftertouchEvent) {}

    fn on_tick(&mut self) {
        while TICKS
            .get(self.offset)
            .is_some_and(|&tick| tick <= self.tick)
        {
            for &(start, offset, len, pad) in RUNS {
                let step = self.offset.wrapping_sub(start as usize);
                if step < len as usize {
                    led::novation(pad, COLORS[offset as usize + step]);
                }
            }
            self.offset += 1;
        }

        if self.tick >= END_TICK {
            self.requested_switch = Some(AppId::Performance);
            return;
        }

        self.tick = self.tick.saturating_add(1);
    }

    fn take_requested_app_switch(&mut self) -> Option<AppId> {
        self.requested_switch.take()
    }
}
