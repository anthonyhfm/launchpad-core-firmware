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

pub(crate) const DAW_ACTIVE_COLOR: u32 = 0x00ff00;

// App, selected colour, idle colour. The build determines which entries remain.
pub(super) const MODES: &[(AppId, u32, u32)] = &[
    (AppId::Performance, 0x4000ff, 0x100040),
    (AppId::Daw, DAW_ACTIVE_COLOR, 0x004000),
    (AppId::Programmer, 0xff4000, 0x401000),
    #[cfg(any(feature = "launchpad-pro", feature = "compact-note"))]
    (AppId::Note, 0x0080ff, 0x002040),
    #[cfg(any(feature = "launchpad-pro", feature = "compact-note"))]
    (AppId::Scale, 0xff0080, 0x400020),
    #[cfg(not(feature = "launchpad-pro-mk3"))]
    (AppId::Chord, 0xff8000, 0x402000),
    #[cfg(all(
        corefs,
        not(any(feature = "launchpad-pro-mk3", feature = "launchpad-mk2"))
    ))]
    (AppId::Sequencer, 0x00ceff, 0x003040),
];

// Fill the three left columns from the bottom up, below the four-row title.
const MODE_PADS: [u8; 12] = [11, 12, 13, 21, 22, 23, 31, 32, 33, 41, 42, 43];
const _: () = assert!(MODES.len() <= MODE_PADS.len());

#[cfg(corefs)]
const CUSTOM_COUNT: usize = MODE_PADS.len() - MODES.len();

#[cfg(corefs)]
struct CustomModes {
    // Keep catalog indices local to Setup so AppId stays one byte.
    current: u8,
    selected: u8,
    first: u8,
    colors: [u32; CUSTOM_COUNT],
    more: bool,
}

#[cfg(corefs)]
impl CustomModes {
    fn show(&mut self, first: u8) {
        self.first = first;
        self.more = crate::app::apps::colors(first, &mut self.colors);
    }

    fn draw_navigation(&self) {
        // Only light navigation when the free positions actually overflow.
        led::set(35, if self.first > 0 { 0x2030ff } else { 0 });
        led::set(38, if self.more { 0x2030ff } else { 0 });
    }
}

const PALETTE_RAINBOW_BUTTON: u8 = 25;
const CUSTOM_PALETTE_START: u8 = 26;
const SYSTEM_PALETTE_START: u8 = 15;

const TITLE: Text = Text::cf_title([0b101, 0b101, 0b111, 0b101], 0xff0000, 0xffcccc);

pub struct InitPage {
    #[cfg(corefs)]
    custom: CustomModes,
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
            #[cfg(corefs)]
            custom: CustomModes {
                current: 0,
                selected: 0,
                first: 0,
                colors: [0; CUSTOM_COUNT],
                more: false,
            },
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
            #[cfg(corefs)]
            {
                self.custom.selected = self.custom.current;
            }
            self.current_mode = app;
            self.selected_mode = None;
        }
    }

    #[cfg(corefs)]
    pub(super) fn custom_index(&self) -> u8 {
        self.custom.current
    }

    pub fn take_selected_mode(&mut self) -> Option<AppId> {
        #[cfg(corefs)]
        if self.selected_mode == Some(AppId::Custom) {
            self.custom.current = self.custom.selected;
        }
        self.selected_mode.take()
    }

    pub fn take_requested_app_switch(&mut self) -> Option<AppId> {
        self.requested_app_switch.take()
    }

    pub(super) fn active_mode(&self) -> AppId {
        self.selected_mode.unwrap_or(self.current_mode)
    }

    #[cfg(corefs)]
    pub(super) fn apps_changed(&mut self, visible: bool) {
        if matches!(self.current_mode, AppId::Custom) {
            self.current_mode = AppId::Performance;
        }
        if matches!(self.selected_mode, Some(AppId::Custom)) {
            self.selected_mode = None;
        }
        if visible {
            self.custom.show(0);
            self.draw_mode_selector();
        }
    }

    fn mode_for_button(&mut self, index: u8) -> Option<AppId> {
        let position = MODE_PADS.iter().position(|&pad| pad == index)?;
        if let Some(mode) = MODES.get(position) {
            return Some(mode.0);
        }
        #[cfg(corefs)]
        {
            let slot = position - MODES.len();
            if self.custom.colors[slot] != 0 {
                self.custom.selected = self.custom.first + slot as u8;
                return Some(AppId::Custom);
            }
        }
        None
    }

    #[inline(never)]
    fn draw_mode_selector(&self) {
        let mode = self.active_mode();
        #[cfg(feature = "app-config")]
        led::set_raw(
            super::SHIFT,
            if super::page_config::ConfigPage::available(mode) {
                0x181818
            } else {
                0
            },
        );
        #[cfg(corefs)]
        self.custom.draw_navigation();
        for (position, &pad) in MODE_PADS.iter().enumerate() {
            if let Some(&(app, selected, idle)) = MODES.get(position) {
                led::set(pad, if app == mode { selected } else { idle });
            } else {
                #[cfg(corefs)]
                {
                    let i = position - MODES.len();
                    let color = self.custom.colors[i];
                    let selected = mode == AppId::Custom
                        && self.custom.selected == self.custom.first + i as u8;
                    let idle = (color >> 2) & 0x3f3f3f;
                    led::set(pad, if selected || idle == 0 { color } else { idle });
                }
            }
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

        #[cfg(corefs)]
        {
            let first = match self.active_mode() {
                AppId::Custom => self.custom.selected / CUSTOM_COUNT as u8 * CUSTOM_COUNT as u8,
                _ => 0,
            };
            self.custom.show(first);
        }
        TITLE.draw();
        led::set(57, 0x100000);
        self.draw_mode_selector();
        self.draw_palette_selector();
    }

    fn on_surface(&mut self, event: SurfaceEvent) {
        if !event.pressed {
            return;
        }

        if let Some(mode) = self.mode_for_button(event.index) {
            self.selected_mode = Some(mode);
            self.draw_mode_selector();
            return;
        }

        #[cfg(corefs)]
        if (event.index == 35 && self.custom.first > 0) || (event.index == 38 && self.custom.more) {
            let first = if event.index == 35 {
                self.custom.first - CUSTOM_COUNT as u8
            } else {
                self.custom.first + CUSTOM_COUNT as u8
            };
            self.custom.show(first);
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
