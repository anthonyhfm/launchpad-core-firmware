// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use core::cell::UnsafeCell;

use crate::driver;
use crate::utils::palette::PALETTE_NOVATION;

pub const SETTINGS_FLASH_SIZE: usize = 6 * 1024;
const SETTINGS_MAGIC: [u8; 6] = *b"COREFW";
const SETTINGS_CRC_OFFSET: usize = SETTINGS_MAGIC.len();
const SETTINGS_CRC_SIZE: usize = 4;
const SETTINGS_DATA_OFFSET: usize = SETTINGS_CRC_OFFSET + SETTINGS_CRC_SIZE;
const BASIC_SETTINGS_SIZE: usize = 7;
const PALETTE_OFFSET: usize = SETTINGS_DATA_OFFSET + BASIC_SETTINGS_SIZE;
const CUSTOM_PALETTE_BYTES: usize = 3 * 3 * 128;
const BASE_WIRE_SIZE: usize = PALETTE_OFFSET + CUSTOM_PALETTE_BYTES;
#[cfg(feature = "pad-trigger-threshold")]
pub const PAD_TRIGGER_LEVELS: u8 = 4;
#[cfg(feature = "pad-trigger-threshold")]
pub const DEFAULT_PAD_TRIGGER_LEVEL: u8 = if cfg!(feature = "launchpad-pro") {
    1
} else {
    0
};
const SETTINGS_WIRE_SIZE: usize = BASE_WIRE_SIZE
    + cfg!(feature = "pad-trigger-threshold") as usize
    + 2 * cfg!(feature = "launchpad-mk2") as usize;

#[cfg(feature = "launchpad-pro-mk3")]
const _: () = assert!(
    SETTINGS_WIRE_SIZE <= crate::sys::driver::common::storage::external::SETTINGS_SIZE as usize
);

#[derive(Copy, Clone)]
pub struct Settings {
    // Zero means follow the MK2 bootloader. Persist overrides across builds
    // even if the optional Live editor is disabled.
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
            mirror_enabled: 0,
            #[cfg(feature = "pad-trigger-threshold")]
            pad_trigger_level: DEFAULT_PAD_TRIGGER_LEVEL,
            custom_palette: [[[0; 128]; 3]; 3],
        }
    }

    // Share validation across the different settings update call sites.
    #[inline(never)]
    fn sanitize(&mut self) {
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
        let first = palette[0][0];
        if (first == 0 || first == 0xff)
            && palette.as_flattened().iter().all(|&value| value == first)
        {
            *palette = const { PALETTE_NOVATION.into_channels() };
            true
        } else {
            false
        }
    }

    fn encode(&self, out: &mut [u8]) {
        out.fill(0);
        out[..SETTINGS_MAGIC.len()].copy_from_slice(&SETTINGS_MAGIC);
        out[SETTINGS_CRC_OFFSET..SETTINGS_DATA_OFFSET].fill(0);
        out[SETTINGS_DATA_OFFSET] = self.brightness;
        out[SETTINGS_DATA_OFFSET + 1] = self.velocity_enabled;
        out[SETTINGS_DATA_OFFSET + 2] = self.velocity_curve;
        out[SETTINGS_DATA_OFFSET + 3] = self.aftertouch_mode;
        out[SETTINGS_DATA_OFFSET + 4] = self.aftertouch_curve;
        out[SETTINGS_DATA_OFFSET + 5] = self.palette;
        out[SETTINGS_DATA_OFFSET + 6] = self.mirror_enabled;

        let channels = self.custom_palette.as_flattened().as_flattened();
        out[PALETTE_OFFSET..BASE_WIRE_SIZE].copy_from_slice(channels);
        #[cfg(feature = "pad-trigger-threshold")]
        {
            out[BASE_WIRE_SIZE] = self.pad_trigger_level;
        }

        #[cfg(feature = "launchpad-mk2")]
        out[BASE_WIRE_SIZE..].copy_from_slice(&self.user_channels);
        let crc = crc32(&out[SETTINGS_DATA_OFFSET..SETTINGS_WIRE_SIZE]);
        out[SETTINGS_CRC_OFFSET..SETTINGS_DATA_OFFSET].copy_from_slice(&crc.to_le_bytes());
    }

    fn decode_into(&mut self, input: &[u8]) {
        #[cfg(feature = "launchpad-mk2")]
        {
            self.user_channels = [0; 2];
            if let Some(&[a, b]) = input.get(BASE_WIRE_SIZE..) {
                if (5..=7).contains(&a) {
                    self.user_channels[0] = a;
                }
                if (13..=15).contains(&b) {
                    self.user_channels[1] = b;
                }
            }
        }
        self.brightness = input[SETTINGS_DATA_OFFSET];
        self.velocity_enabled = input[SETTINGS_DATA_OFFSET + 1];
        self.velocity_curve = input[SETTINGS_DATA_OFFSET + 2];
        self.aftertouch_mode = input[SETTINGS_DATA_OFFSET + 3];
        self.aftertouch_curve = input[SETTINGS_DATA_OFFSET + 4];
        self.palette = input[SETTINGS_DATA_OFFSET + 5];
        self.mirror_enabled = input[SETTINGS_DATA_OFFSET + 6];

        let channels = self.custom_palette.as_flattened_mut().as_flattened_mut();
        channels.copy_from_slice(&input[PALETTE_OFFSET..BASE_WIRE_SIZE]);
        #[cfg(feature = "pad-trigger-threshold")]
        {
            self.pad_trigger_level = input
                .get(BASE_WIRE_SIZE)
                .copied()
                .unwrap_or(DEFAULT_PAD_TRIGGER_LEVEL);
        }

        self.sanitize();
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

pub fn update(f: impl FnOnce(&mut Settings)) {
    unsafe {
        let settings = &mut *SETTINGS.inner.get();
        f(settings);
        settings.sanitize();
    }
}

pub fn load() {
    let settings_changed = load_from_flash();
    driver::set_brightness(with(|settings| settings.brightness));
    if settings_changed {
        save();
    }
}

// Release the read buffer before allocating the save buffer on 20 KiB targets.
#[inline(never)]
fn load_from_flash() -> bool {
    // Device drivers may need to move settings away from storage owned by the
    // stock firmware before the normal logical settings mapping is accessed.
    driver::prepare_settings_storage(SETTINGS_WIRE_SIZE, validate_wire_image);

    let flash_size = driver::flash_size() as usize;
    let read_len = min_usize(
        min_usize(flash_size, SETTINGS_FLASH_SIZE),
        SETTINGS_WIRE_SIZE,
    );
    let mut buf = [0xff; SETTINGS_WIRE_SIZE];

    if read_len != 0 {
        driver::read_flash(0, &mut buf[..read_len]);
    }

    let settings = unsafe { &mut *SETTINGS.inner.get() };
    let Some(wire_len) = valid_wire_len(&buf[..read_len]) else {
        *settings = Settings::defaults();
        settings.fill_empty_custom_palettes();
        return true;
    };

    settings.decode_into(&buf[..wire_len]);
    settings.fill_empty_custom_palettes()
}

#[inline(never)]
pub fn save() {
    let flash_size = driver::flash_size() as usize;
    let write_len = min_usize(
        min_usize(flash_size, SETTINGS_FLASH_SIZE),
        SETTINGS_WIRE_SIZE,
    );
    if write_len == 0 {
        return;
    }

    let mut buf = [0; SETTINGS_WIRE_SIZE];
    with(|settings| settings.encode(&mut buf));
    driver::write_flash(0, &buf[..write_len]);
}

const fn min_usize(a: usize, b: usize) -> usize {
    if a < b { a } else { b }
}

fn validate_wire_image(input: &[u8]) -> bool {
    valid_wire_len(input).is_some()
}

fn valid_wire_len(input: &[u8]) -> Option<usize> {
    if input.len() < BASE_WIRE_SIZE || input[..SETTINGS_MAGIC.len()] != SETTINGS_MAGIC {
        return None;
    }

    let stored_crc = u32::from_le_bytes([
        input[SETTINGS_CRC_OFFSET],
        input[SETTINGS_CRC_OFFSET + 1],
        input[SETTINGS_CRC_OFFSET + 2],
        input[SETTINGS_CRC_OFFSET + 3],
    ]);

    // Older images end after the palettes. Use their CRC to distinguish them from
    // an extended image even when flash has data directly after the old record.
    if SETTINGS_WIRE_SIZE > BASE_WIRE_SIZE
        && input.len() >= SETTINGS_WIRE_SIZE
        && stored_crc == crc32(&input[SETTINGS_DATA_OFFSET..SETTINGS_WIRE_SIZE])
    {
        return Some(SETTINGS_WIRE_SIZE);
    }
    (stored_crc == crc32(&input[SETTINGS_DATA_OFFSET..BASE_WIRE_SIZE])).then_some(BASE_WIRE_SIZE)
}

#[inline(never)]
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;

    for byte in bytes {
        crc ^= *byte as u32;

        for _ in 0..8 {
            let mask = 0u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }

    !crc
}
