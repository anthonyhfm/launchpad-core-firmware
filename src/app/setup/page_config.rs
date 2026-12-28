// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

use super::page::Page;
use super::page_init::MODES;
use super::text::Text;
use crate::app::note::NoteConfig;
use crate::app::{AppId, SurfaceEvent};
use crate::sys::led;

// Four rows of four, read from the top left of each block.
const CHANNELS: [u8; 16] = [
    45, 46, 47, 48, 35, 36, 37, 38, 25, 26, 27, 28, 15, 16, 17, 18,
];
const STEPS: [u8; 8] = [41, 42, 43, 44, 31, 32, 33, 34];
const TRANSLATE: u8 = 41;

#[derive(Clone, Copy)]
enum Target {
    Note,
    Scale,
    Chord,
}

impl Target {
    fn for_app(app: AppId) -> Option<Self> {
        match app {
            AppId::Note => Some(Self::Note),
            AppId::Chord => Some(Self::Chord),
            AppId::Scale => Some(Self::Scale),
            _ => None,
        }
    }
}

pub(in crate::app) struct ConfigPage {
    target: Target,
    color: u32,
    pub(in crate::app) note: NoteConfig,
}

impl ConfigPage {
    pub(super) const fn new() -> Self {
        Self {
            target: Target::Note,
            color: 0,
            note: NoteConfig::DEFAULT,
        }
    }

    pub(super) fn available(app: AppId) -> bool {
        Target::for_app(app).is_some()
    }

    pub(super) fn select(&mut self, app: AppId) -> bool {
        let Some(target) = Target::for_app(app) else {
            return false;
        };
        let Some(&(_, _, color, _)) = MODES.iter().find(|m| m.1 == app) else {
            return false;
        };
        self.target = target;
        self.color = color;
        true
    }

    #[inline(never)]
    fn draw_selection(pads: &[u8], selected: usize, active: u32, idle: u32) {
        for (i, &pad) in pads.iter().enumerate() {
            led::set(pad, if i == selected { active } else { idle });
        }
    }

    fn draw_channels(&self) {
        Self::draw_selection(&CHANNELS, self.note.channel as usize, 0x0000ff, 0x005454);
    }

    fn draw_options(&self) {
        match self.target {
            Target::Note => {
                led::set(
                    TRANSLATE,
                    if self.note.translate {
                        0xffff00
                    } else {
                        0x303000
                    },
                );
            }
            Target::Chord => {}
            Target::Scale => {
                Self::draw_selection(&STEPS, self.note.stride as usize - 1, 0xff5000, 0x541800);
            }
        }
    }
}

impl Page for ConfigPage {
    fn on_enter(&mut self) {
        led::set_raw(super::SHIFT, 0xffffff);
        Text::cf_title([0b111, 0b100, 0b101, 0b111], self.color, 0xffffff).draw();
        self.draw_channels();
        self.draw_options();
    }

    fn on_surface(&mut self, event: SurfaceEvent) {
        if !event.pressed {
            return;
        }
        let pad = event.index;
        if let Some(ch) = CHANNELS.iter().position(|&p| p == pad) {
            self.note.channel = ch as u8;
            self.draw_channels();
        } else if matches!(self.target, Target::Note) {
            if pad == TRANSLATE {
                self.note.translate = !self.note.translate;
                self.draw_options();
            }
        } else if matches!(self.target, Target::Scale)
            && let Some(i) = STEPS.iter().position(|&p| p == pad)
        {
            self.note.stride = i as u8 + 1;
            self.draw_options();
        }
    }
}
