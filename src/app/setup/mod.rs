// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

pub mod page;
#[cfg(any(feature = "app-config", feature = "mk2-live-config"))]
#[cfg_attr(feature = "mk2-live-config", path = "page_live.rs")]
mod page_config;
pub mod page_init;
pub mod page_leds;

#[cfg(feature = "pressure-sensitive")]
pub mod page_aftertouch;
#[cfg(feature = "pressure-sensitive")]
pub mod page_velocity;

mod text;

use crate::app::AppId;
use crate::app::apptrait::App;
use crate::app::events::{AftertouchEvent, MidiEvent, SurfaceEvent};
use crate::app::setup::page::{Page, PageId};
use crate::app::setup::page_init::InitPage;
use crate::app::setup::page_leds::LedsPage;
#[cfg(not(feature = "launchpad-pro-mk3"))]
use crate::driver;
use crate::sys::led;
use crate::sys::settings;

#[cfg(feature = "pressure-sensitive")]
use crate::app::setup::page_aftertouch::AftertouchPage;
#[cfg(feature = "pressure-sensitive")]
use crate::app::setup::page_velocity::VelocityPage;

#[cfg(any(feature = "app-config", feature = "mk2-live-config"))]
const SHIFT: u8 = if cfg!(feature = "mk2-live-config") {
    98
} else {
    80
};

pub struct SetupApp {
    #[cfg(any(feature = "app-config", feature = "mk2-live-config"))]
    pub(super) config: page_config::ConfigPage,
    page: PageId,
    init_page: InitPage,
    leds_page: LedsPage,
    #[cfg(feature = "pressure-sensitive")]
    velocity_page: VelocityPage,
    #[cfg(feature = "pressure-sensitive")]
    aftertouch_page: AftertouchPage,
}

impl SetupApp {
    pub const fn new() -> Self {
        Self {
            #[cfg(any(feature = "app-config", feature = "mk2-live-config"))]
            config: page_config::ConfigPage::new(),
            page: PageId::Init,
            init_page: InitPage::new(),
            leds_page: LedsPage::new(),
            #[cfg(feature = "pressure-sensitive")]
            velocity_page: VelocityPage::new(),
            #[cfg(feature = "pressure-sensitive")]
            aftertouch_page: AftertouchPage::new(),
        }
    }

    #[inline(never)]
    fn enter_page(&mut self) {
        match self.page {
            PageId::Init => self.init_page.on_enter(),
            #[cfg(any(feature = "app-config", feature = "mk2-live-config"))]
            PageId::Config => self.config.on_enter(),
            PageId::Leds => self.leds_page.on_enter(),
            #[cfg(feature = "pressure-sensitive")]
            PageId::Velocity => self.velocity_page.on_enter(),
            #[cfg(feature = "pressure-sensitive")]
            PageId::Aftertouch => self.aftertouch_page.on_enter(),
        }
    }

    fn page_for_button(index: u8) -> Option<PageId> {
        match index {
            89 => Some(PageId::Init),
            79 => Some(PageId::Leds),
            #[cfg(feature = "pressure-sensitive")]
            69 => Some(PageId::Velocity),
            #[cfg(feature = "pressure-sensitive")]
            59 => Some(PageId::Aftertouch),
            _ => None,
        }
    }

    fn render_page_tabs(&self) {
        // Init and Leds are always present
        led::set_raw(89, 0x101014);
        // Button 90 is Shift on the Pro MK3.
        #[cfg(not(feature = "launchpad-pro-mk3"))]
        led::set_raw(
            90,
            if driver::highspeed_leds_enabled() {
                0x000000
            } else {
                0xff0000
            },
        );
        led::set_raw(79, 0x101014);

        // Velocity and Aftertouch tabs only on pressure-sensitive devices
        #[cfg(feature = "pressure-sensitive")]
        led::set_raw(69, 0x101014);
        #[cfg(feature = "pressure-sensitive")]
        led::set_raw(59, 0x101014);

        #[cfg(feature = "no-setup-btn")]
        led::pulse_raw(95, 0xff0000);
    }

    /// Redraws the current page.
    fn redraw_current_page(&mut self) {
        led::clear();
        self.render_page_tabs();
        self.enter_page();
    }

    pub fn set_current_mode(&mut self, app: AppId) {
        self.init_page.set_current_mode(app);
    }

    pub fn finish_setup(&mut self) -> Option<AppId> {
        led::clear();
        settings::save();
        self.init_page.take_selected_mode()
    }
}

impl App for SetupApp {
    fn on_enter(&mut self) {
        self.render_page_tabs();
        self.enter_page();
    }

    fn on_exit(&mut self) {
        #[cfg(any(feature = "app-config", feature = "mk2-live-config"))]
        if self.page == PageId::Config {
            self.page = PageId::Init;
        }
    }

    fn on_surface(&mut self, event: SurfaceEvent) {
        // `event.index` here has already been translated for the current
        // rotation (main grid only). Edge buttons are handled in
        // `on_surface_raw` below since they never rotate in setup.
        match self.page {
            #[cfg(any(feature = "app-config", feature = "mk2-live-config"))]
            PageId::Config => self.config.on_surface(event),
            PageId::Init => self.init_page.on_surface(event),
            PageId::Leds => self.leds_page.on_surface(event),
            #[cfg(feature = "pressure-sensitive")]
            PageId::Velocity => self.velocity_page.on_surface(event),
            #[cfg(feature = "pressure-sensitive")]
            PageId::Aftertouch => self.aftertouch_page.on_surface(event),
        }
    }

    fn on_surface_raw(&mut self, event: SurfaceEvent) {
        #[cfg(any(feature = "app-config", feature = "mk2-live-config"))]
        if self.page == PageId::Config {
            if event.index == SHIFT && !event.pressed {
                self.page = PageId::Init;
                self.redraw_current_page();
            }
            return;
        }

        #[cfg(any(feature = "app-config", feature = "mk2-live-config"))]
        if self.page == PageId::Init
            && event.index == SHIFT
            && event.pressed
            && self.config.select(self.init_page.active_mode())
        {
            self.page = PageId::Config;
            self.redraw_current_page();
            return;
        }

        if event.index % 10 == 9 && event.pressed {
            let Some(page) = Self::page_for_button(event.index) else {
                return;
            };

            self.page = page;
            self.redraw_current_page();
            return;
        }

        if self.page == PageId::Leds {
            self.leds_page.on_surface_raw(event);
        }
    }

    fn on_midi(&mut self, _event: MidiEvent) {}

    fn on_aftertouch(&mut self, _event: AftertouchEvent) {}

    fn on_tick(&mut self) {
        if self.page == PageId::Init {
            self.init_page.on_tick();
        }
    }

    fn take_requested_app_switch(&mut self) -> Option<AppId> {
        self.init_page.take_requested_app_switch()
    }
}

// Draw the range once, including the selected pad.
#[inline(never)]
fn selector(pads: core::ops::Range<u8>, selected: u8, active: u32, idle: u32) {
    for (i, pad) in pads.enumerate() {
        led::set(pad, if i == selected as usize { active } else { idle });
    }
}
