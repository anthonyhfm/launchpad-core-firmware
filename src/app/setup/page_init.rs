// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

#[cfg(feature = "rgb-color")]
use crate::app::palette_editor::ensure_custom_palette_has_template;
use crate::app::setup::page::Page;
use crate::app::setup::text::Text;
use crate::app::{AppId, SurfaceEvent};
use crate::sys::led;
#[cfg(feature = "rgb-color")]
use crate::sys::settings;

// App, selected colour, idle colour. The build determines which entries remain.
pub(super) const MODES: &[(AppId, u32, u32)] = &[
    (AppId::Performance, 0x4000ff, 0x100040),
    (AppId::Daw, 0x00ff00, 0x004000),
    (AppId::Programmer, 0xff4000, 0x401000),
    #[cfg(any(feature = "launchpad-pro", feature = "compact-note"))]
    (AppId::Note, 0x0080ff, 0x002040),
    #[cfg(any(feature = "launchpad-pro", feature = "compact-note"))]
    (AppId::Scale, 0xff0080, 0x400020),
    #[cfg(not(feature = "launchpad-pro-mk3"))]
    (AppId::Chord, 0xff8000, 0x402000),
];

// Fill the three left columns from the bottom up, below the four-row title.
const MODE_COLUMNS: usize = 3;
const _: () = assert!(MODES.len() <= 4 * MODE_COLUMNS);

const fn mode_pad(position: usize) -> u8 {
    (11 + position / MODE_COLUMNS * 10 + position % MODE_COLUMNS) as u8
}

const PALETTE_RAINBOW_BUTTON: u8 = 25;
const CUSTOM_PALETTE_START: u8 = 26;
const SYSTEM_PALETTE_START: u8 = 15;

const TITLE: Text = Text::cf_title([0b101, 0b101, 0b111, 0b101], 0xff0000, 0xffcccc);

pub struct InitPage {
    current_mode: AppId,
    selected_mode: Option<AppId>,
    requested_app_switch: Option<AppId>,
    #[cfg(feature = "rgb-color")]
    palette_rainbow_hue: u8,
    #[cfg(feature = "rgb-color")]
    palette_rainbow_tick: u8,
}

impl InitPage {
    pub const fn new() -> Self {
        Self {
            current_mode: AppId::Performance,
            selected_mode: None,
            requested_app_switch: None,
            #[cfg(feature = "rgb-color")]
            palette_rainbow_hue: 0,
            #[cfg(feature = "rgb-color")]
            palette_rainbow_tick: 0,
        }
    }

    pub fn set_current_mode(&mut self, app: AppId) {
        if !matches!(app, AppId::Boot | AppId::Setup | AppId::PaletteEditor) {
            self.current_mode = app;
            self.selected_mode = None;
        }
    }

    pub fn take_selected_mode(&mut self) -> Option<AppId> {
        self.selected_mode.take()
    }

    pub fn take_requested_app_switch(&mut self) -> Option<AppId> {
        self.requested_app_switch.take()
    }

    pub(super) fn active_mode(&self) -> AppId {
        self.selected_mode.unwrap_or(self.current_mode)
    }

    fn mode_for_button(index: u8) -> Option<AppId> {
        MODES
            .iter()
            .enumerate()
            .find(|(position, _)| mode_pad(*position) == index)
            .map(|(_, mode)| mode.0)
    }

    #[inline(never)]
    fn draw_mode_selector(&self) {
        let mode = self.active_mode();
        #[cfg(any(feature = "app-config", feature = "mk2-live-config"))]
        led::set_raw(
            super::SHIFT,
            if super::page_config::ConfigPage::available(mode) {
                0x181818
            } else {
                0
            },
        );
        for (position, &(app, selected, idle)) in MODES.iter().enumerate() {
            led::set(
                mode_pad(position),
                if app == mode { selected } else { idle },
            );
        }
    }

    #[inline(never)]
    fn draw_palette_selector(&self) {
        #[cfg(feature = "rgb-color")]
        {
            let palette = settings::get().palette;

            if palette < 4 {
                led::set(PALETTE_RAINBOW_BUTTON, 0x000000);
            } else {
                led::set(PALETTE_RAINBOW_BUTTON, wheel(self.palette_rainbow_hue));
            }

            super::selector(
                CUSTOM_PALETTE_START..CUSTOM_PALETTE_START + 3,
                palette.wrapping_sub(4),
                0x70eeff,
                0x106080,
            );
            super::selector(
                SYSTEM_PALETTE_START..SYSTEM_PALETTE_START + 3,
                palette,
                0x6060ff,
                0x101090,
            );
            led::set(18, if palette == 3 { 0xffcc80 } else { 0x906010 });
        }
        #[cfg(not(feature = "rgb-color"))]
        {
            led::set(PALETTE_RAINBOW_BUTTON, 0x000000);
            for slot in 0..3 {
                led::set(CUSTOM_PALETTE_START + slot, 0x000000);
            }
            for system_palette in 0..4 {
                led::set(SYSTEM_PALETTE_START + system_palette, 0x000000);
            }
        }
    }

    #[cfg(feature = "rgb-color")]
    fn set_palette(&mut self, palette: u8) {
        ensure_custom_palette_has_template(palette);

        settings::update(|settings| {
            settings.palette = palette;
        });
        self.draw_palette_selector();
    }

    pub(super) fn on_tick(&mut self) {
        #[cfg(feature = "rgb-color")]
        {
            if settings::get().palette < 4 {
                return;
            }

            self.palette_rainbow_tick = self.palette_rainbow_tick.saturating_add(1);
            if self.palette_rainbow_tick < 6 {
                return;
            }

            self.palette_rainbow_tick = 0;
            self.palette_rainbow_hue = self.palette_rainbow_hue.wrapping_add(1);
            led::set(PALETTE_RAINBOW_BUTTON, wheel(self.palette_rainbow_hue));
        }
    }
}

impl Page for InitPage {
    fn on_enter(&mut self) {
        led::set_raw(89, 0x550000);

        TITLE.draw();
        led::set(57, 0x100000);
        self.draw_mode_selector();
        self.draw_palette_selector();
    }

    fn on_surface(&mut self, event: SurfaceEvent) {
        if !event.pressed {
            return;
        }

        if let Some(mode) = Self::mode_for_button(event.index) {
            self.selected_mode = Some(mode);
            self.draw_mode_selector();
            return;
        }

        match event.index {
            #[cfg(feature = "rgb-color")]
            15..=18 => self.set_palette(event.index - SYSTEM_PALETTE_START),
            #[cfg(feature = "rgb-color")]
            26..=28 => self.set_palette(event.index - CUSTOM_PALETTE_START + 4),
            #[cfg(feature = "rgb-color")]
            PALETTE_RAINBOW_BUTTON if settings::get().palette >= 4 => {
                self.requested_app_switch = Some(AppId::PaletteEditor);
            }
            _ => {}
        }
    }
}

#[cfg(feature = "rgb-color")]
#[inline(never)]
fn wheel(pos: u8) -> u32 {
    if pos < 85 {
        let g = pos as u32 * 3;
        return ((255 - g) << 16) | (g << 8);
    }

    if pos < 170 {
        let pos = (pos - 85) as u32;
        let b = pos * 3;
        return ((255 - b) << 8) | b;
    }

    let pos = (pos - 170) as u32;
    let r = pos * 3;
    r << 16 | (255 - r)
}
