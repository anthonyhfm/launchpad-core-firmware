// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

// CoreFW Live CFG. Keep two rows clear between the title and the User channels.
use super::{page::Page, text::Text};
use crate::app::{AppId, SurfaceEvent, daw};
use crate::sys::{led, settings};

pub(in crate::app) struct ConfigPage;
impl ConfigPage {
    pub(super) const fn new() -> Self {
        Self
    }
    pub(super) fn available(app: AppId) -> bool {
        app == AppId::Daw
    }
    pub(super) fn select(&mut self, app: AppId) -> bool {
        Self::available(app)
    }
    #[inline(never)]
    fn draw_channels(&self) {
        for (row, layout) in [(20, 1), (10, 2)] {
            let channel = daw::user_channel(layout) % 8 + 1;
            for x in 1..=8 {
                led::set(
                    row + x,
                    if x == channel {
                        0x0057ff
                    } else if x < 6 {
                        0x300000
                    } else {
                        0x000030
                    },
                );
            }
        }
    }
}
impl Page for ConfigPage {
    fn on_enter(&mut self) {
        led::set_raw(super::SHIFT, 0xffffff);
        Text::cf_title([7, 4, 5, 7], 0x00ff00, 0xffffff).draw();
        self.draw_channels();
    }
    fn on_surface(&mut self, e: SurfaceEvent) {
        if !e.pressed {
            return;
        }
        let (user, ch) = match e.index {
            26..=28 => (0, e.index - 21),
            16..=18 => (1, e.index - 3),
            _ => return,
        };
        // A second press on an override returns that row to the bootloader setting.
        settings::update(|s| {
            let value = &mut s.user_channels[user];
            *value = if *value == ch { 0 } else { ch };
        });
        self.draw_channels();
    }
}
