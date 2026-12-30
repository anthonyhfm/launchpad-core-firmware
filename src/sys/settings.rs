// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use core::cell::UnsafeCell;
#[cfg(corefs)]
use core::sync::atomic::{AtomicU8, Ordering};

use crate::driver;
use crate::utils::palette::PALETTE_NOVATION;

#[cfg(corefs)]
mod files;
#[cfg(corefs)]
pub(crate) use files::CATALOG_BYTES;

#[cfg(feature = "pad-trigger-threshold")]
pub const PAD_TRIGGER_LEVELS: u8 = 4;
#[cfg(feature = "pad-trigger-threshold")]
pub const DEFAULT_PAD_TRIGGER_LEVEL: u8 = if cfg!(feature = "launchpad-pro") {
    1
} else {
    0
};

#[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct MidiSettings {
    pub receive_clock: bool,
    pub transmit_clock: bool,
    pub thru: bool,
    pub unquantized: bool,
}

#[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
impl MidiSettings {
    pub const DEFAULT: Self = Self {
        receive_clock: true,
        transmit_clock: true,
        thru: false,
        unquantized: false,
    };
}

#[derive(Copy, Clone)]
pub struct Settings {
    #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
    pub midi: MidiSettings,
    #[cfg(feature = "launchpad-mk2")]
    pub user_channels: [u8; 2],
    pub brightness: u8,
    pub velocity_enabled: u8,
    pub velocity_curve: u8,
    pub aftertouch_mode: u8,
    pub aftertouch_curve: u8,
    pub palette: u8,
    pub mirror_enabled: u8,
    #[cfg(feature = "pad-trigger-threshold")]
    pub pad_trigger_level: u8,
    pub custom_palette: [[[u8; 128]; 3]; 3],
}

impl Settings {
    pub const fn empty() -> Self {
        Self {
            brightness: 0,
            velocity_enabled: 0,
            velocity_curve: 0,
            aftertouch_mode: 0,
            aftertouch_curve: 0,
            palette: 0,
            #[cfg(feature = "launchpad-mk2")]
            user_channels: [0; 2],
            #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
            midi: MidiSettings::DEFAULT,
            mirror_enabled: 0,
            #[cfg(feature = "pad-trigger-threshold")]
            pad_trigger_level: DEFAULT_PAD_TRIGGER_LEVEL,
            custom_palette: [[[0; 128]; 3]; 3],
        }
    }

    pub const fn defaults() -> Self {
        Self {
            brightness: 7,
            velocity_enabled: 0,
            velocity_curve: 1,
            aftertouch_mode: 0,
            aftertouch_curve: 0,
            palette: 0,
            #[cfg(feature = "launchpad-mk2")]
            user_channels: [0; 2],
            #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
            midi: MidiSettings::DEFAULT,
            mirror_enabled: 0,
            #[cfg(feature = "pad-trigger-threshold")]
            pad_trigger_level: DEFAULT_PAD_TRIGGER_LEVEL,
            custom_palette: [[[0; 128]; 3]; 3],
        }
    }

    // Share validation across the different settings update call sites.
    #[inline(never)]
    fn sanitize(&mut self) {
        #[cfg(feature = "launchpad-mk2")]
        {
            // Zero follows the corresponding bootloader channel.
            if !(5..=7).contains(&self.user_channels[0]) {
                self.user_channels[0] = 0;
            }
            if !(13..=15).contains(&self.user_channels[1]) {
                self.user_channels[1] = 0;
            }
        }
        if self.brightness > 7 {
            self.brightness = 7;
        }
        if self.velocity_enabled > 2 {
            self.velocity_enabled = 0;
        }
        if self.velocity_curve > 2 {
            self.velocity_curve = 1;
        }
        if self.aftertouch_mode > 2 {
            self.aftertouch_mode = 0;
        }
        if self.aftertouch_curve > 2 {
            self.aftertouch_curve = 0;
        }
        if self.palette > 6 {
            self.palette = 0;
        }
        if self.mirror_enabled > 1 {
            self.mirror_enabled = 0;
        }
        #[cfg(feature = "pad-trigger-threshold")]
        if self.pad_trigger_level >= PAD_TRIGGER_LEVELS {
            self.pad_trigger_level = DEFAULT_PAD_TRIGGER_LEVEL;
        }
    }

    fn fill_empty_custom_palettes(&mut self) -> bool {
        let mut changed = false;

        for slot in 0..3 {
            changed |= self.fill_palette_template(slot);
        }

        changed
    }

    #[inline(never)]
    pub(crate) fn fill_palette_template(&mut self, slot: usize) -> bool {
        let palette = &mut self.custom_palette[slot];
        let bytes = palette.as_flattened();
        let first = bytes[0];
        if (first == 0 || first == 0xff) && bytes[1..] == bytes[..bytes.len() - 1] {
            *palette = const { PALETTE_NOVATION.into_channels() };
            true
        } else {
            false
        }
    }
}

struct SettingsSlot {
    inner: UnsafeCell<Settings>,
}

unsafe impl Sync for SettingsSlot {}

static SETTINGS: SettingsSlot = SettingsSlot {
    // Keep the entire slot zero-initialized so the palette buffers live in .bss.
    // The device loads settings before scanning pads and uses the configured default.
    inner: UnsafeCell::new(Settings {
        #[cfg(feature = "pad-trigger-threshold")]
        pad_trigger_level: 0,
        ..Settings::empty()
    }),
};

pub fn get() -> Settings {
    unsafe { *SETTINGS.inner.get() }
}

pub fn with<R>(f: impl FnOnce(&Settings) -> R) -> R {
    unsafe { f(&*SETTINGS.inner.get()) }
}

#[cfg(corefs)]
const PERSISTENT: u8 = 2;
#[cfg(corefs)]
const CHANGED: u8 = 1;
#[cfg(corefs)]
static STATE: AtomicU8 = AtomicU8::new(0);

pub fn update(f: impl FnOnce(&mut Settings)) {
    unsafe {
        let settings = &mut *SETTINGS.inner.get();
        f(settings);
        settings.sanitize();
        #[cfg(corefs)]
        STATE.fetch_or(CHANGED, Ordering::Relaxed);
    }
}

#[cfg_attr(
    any(feature = "launchpad-pro", feature = "launchpad-mk2"),
    inline(never)
)]
pub fn load() {
    let settings = unsafe { &mut *SETTINGS.inner.get() };
    *settings = Settings::defaults();
    settings.fill_empty_custom_palettes();
    #[cfg(corefs)]
    {
        let state = if files::load(settings).is_ok() {
            PERSISTENT
        } else {
            0
        };
        STATE.store(state, Ordering::Relaxed);
    }
    driver::set_brightness(settings.brightness);
}

#[cfg(any(feature = "launchpad-pro", feature = "launchpad-mk2"))]
const REQUESTED: u8 = 4;

#[cfg(any(feature = "launchpad-pro", feature = "launchpad-mk2"))]
pub fn save() {
    STATE.fetch_or(REQUESTED, Ordering::Relaxed);
}

#[cfg(any(feature = "launchpad-pro", feature = "launchpad-mk2"))]
pub(crate) fn flush_requested() {
    if STATE.load(Ordering::Relaxed) & REQUESTED != 0 {
        persist();
    }
}

#[cfg(not(any(feature = "launchpad-pro", feature = "launchpad-mk2")))]
#[inline(never)]
pub fn save() {
    #[cfg(corefs)]
    persist();
}

#[cfg(corefs)]
fn persist() {
    let flags = STATE.fetch_and(PERSISTENT, Ordering::Relaxed);
    if flags & (PERSISTENT | CHANGED) == (PERSISTENT | CHANGED)
        && let Err(error) = with(|s| crate::storage::edit_inline(|cat| files::store(s, cat)))
    {
        let pending = if error == crate::storage::Error::Busy {
            DEFERRED
        } else {
            0
        };
        STATE.fetch_or(CHANGED | pending, Ordering::Relaxed);
    }
}

#[cfg(corefs)]
const DEFERRED: u8 = 8;

// A settings save that collided with an upload must survive its commit,
// cancellation or timeout. Never force an unrelated open editor to save.
#[cfg(corefs)]
pub(crate) fn retry_deferred() {
    if STATE.load(Ordering::Relaxed) & DEFERRED != 0 {
        save();
    }
}
