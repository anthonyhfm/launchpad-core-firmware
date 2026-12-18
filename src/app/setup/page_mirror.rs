// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

use super::{page::Page, page_leds::LedsPage, text::Text};
use crate::app::{AppId, SurfaceEvent};
use crate::sys::led;

pub(in crate::app) struct ConfigPage;

impl ConfigPage {
    pub(super) const fn new() -> Self {
        Self
    }

    pub(super) fn available(app: AppId) -> bool {
        app == AppId::Performance
    }

    pub(super) fn select(&mut self, app: AppId) -> bool {
        Self::available(app)
    }
}

impl Page for ConfigPage {
    fn on_enter(&mut self) {
        led::set_raw(super::SHIFT, 0xffffff);
        Text::cf_title([7, 4, 5, 7], 0x4000ff, 0xffffff).draw();
        LedsPage::draw_mirror_toggle();
    }

    fn on_surface(&mut self, event: SurfaceEvent) {
        if event.pressed && event.index == 11 {
            LedsPage::toggle_mirror();
        }
    }
}
