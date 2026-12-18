// SPDX-License-Identifier: GPL-3.0-only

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
    #[cfg(feature = "launchpad-pro-mk3")]
    Performance,
}

impl Target {
    fn for_app(app: AppId) -> Option<Self> {
        match app {
            AppId::Note => Some(Self::Note),
            AppId::Scale => Some(Self::Scale),
            #[cfg(feature = "launchpad-pro-mk3")]
            AppId::Performance => Some(Self::Performance),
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

    fn draw_channels(&self) {
        for (channel, &pad) in CHANNELS.iter().enumerate() {
            led::set(
                pad,
                if channel == self.note.channel as usize {
                    0x0000ff
                } else {
                    0x005454
                },
            );
        }
    }

    fn draw_options(&self) {
        match self.target {
            #[cfg(feature = "launchpad-pro-mk3")]
            Target::Performance => super::page_leds::LedsPage::draw_mirror_toggle(),
            Target::Note if cfg!(feature = "launchpad-pro") => {
                led::set(
                    TRANSLATE,
                    if self.note.translate {
                        0xffff00
                    } else {
                        0x303000
                    },
                );
            }
            Target::Note | Target::Scale => {
                for (i, &pad) in STEPS.iter().enumerate() {
                    led::set(
                        pad,
                        if i + 1 == self.note.stride as usize {
                            0xff5000
                        } else {
                            0x541800
                        },
                    );
                }
            }
        }
    }
}

impl Page for ConfigPage {
    fn on_enter(&mut self) {
        led::set_raw(super::SHIFT, 0xffffff);
        Text::cf_title([0b111, 0b100, 0b101, 0b111], self.color, 0xffffff).draw();
        match self.target {
            Target::Note | Target::Scale => self.draw_channels(),
            #[cfg(feature = "launchpad-pro-mk3")]
            Target::Performance => {}
        }
        self.draw_options();
    }

    fn on_surface(&mut self, event: SurfaceEvent) {
        if !event.pressed {
            return;
        }
        let pad = event.index;
        #[cfg(feature = "launchpad-pro-mk3")]
        if matches!(self.target, Target::Performance) {
            if pad == 11 {
                super::page_leds::LedsPage::toggle_mirror();
            }
            return;
        }

        if let Some(ch) = CHANNELS.iter().position(|&p| p == pad) {
            self.note.channel = ch as u8;
            self.draw_channels();
        } else if cfg!(feature = "launchpad-pro") && matches!(self.target, Target::Note) {
            if pad == TRANSLATE {
                self.note.translate = !self.note.translate;
                self.draw_options();
            }
        } else if let Some(i) = STEPS.iter().position(|&p| p == pad) {
            self.note.stride = i as u8 + 1;
            self.draw_options();
        }
    }
}
