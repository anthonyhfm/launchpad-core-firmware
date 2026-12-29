// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

#[cfg(feature = "pad-trigger-threshold")]
use super::DEFAULT_PAD_TRIGGER_LEVEL;
use super::{Settings, files::crc32};
use crate::storage;

const SETTINGS_MAGIC: [u8; 6] = *b"COREFW";
const SETTINGS_CRC_OFFSET: usize = SETTINGS_MAGIC.len();
const SETTINGS_CRC_SIZE: usize = 4;
const SETTINGS_DATA_OFFSET: usize = SETTINGS_CRC_OFFSET + SETTINGS_CRC_SIZE;
const BASIC_SETTINGS_SIZE: usize = 7;
const PALETTE_OFFSET: usize = SETTINGS_DATA_OFFSET + BASIC_SETTINGS_SIZE;
const CUSTOM_PALETTE_BYTES: usize = 3 * 3 * 128;
const BASE_WIRE_SIZE: usize = PALETTE_OFFSET + CUSTOM_PALETTE_BYTES;
const SETTINGS_WIRE_SIZE: usize = BASE_WIRE_SIZE
    + cfg!(feature = "pad-trigger-threshold") as usize
    + 2 * cfg!(feature = "launchpad-mk2") as usize;

#[inline(never)]
pub(super) fn load(settings: &mut Settings) -> storage::Result<()> {
    let mut buf = [0; SETTINGS_WIRE_SIZE];
    let Some(len) = storage::read_legacy(&mut buf, valid_wire_len)? else {
        return Ok(());
    };
    let input = &buf[..len];
    settings.brightness = input[SETTINGS_DATA_OFFSET];
    settings.velocity_enabled = input[SETTINGS_DATA_OFFSET + 1];
    settings.velocity_curve = input[SETTINGS_DATA_OFFSET + 2];
    settings.aftertouch_mode = input[SETTINGS_DATA_OFFSET + 3];
    settings.aftertouch_curve = input[SETTINGS_DATA_OFFSET + 4];
    settings.palette = input[SETTINGS_DATA_OFFSET + 5];
    settings.mirror_enabled = input[SETTINGS_DATA_OFFSET + 6];

    let channels = settings
        .custom_palette
        .as_flattened_mut()
        .as_flattened_mut();
    channels.copy_from_slice(&input[PALETTE_OFFSET..BASE_WIRE_SIZE]);
    #[cfg(feature = "pad-trigger-threshold")]
    {
        settings.pad_trigger_level = input
            .get(BASE_WIRE_SIZE)
            .copied()
            .unwrap_or(DEFAULT_PAD_TRIGGER_LEVEL);
    }

    #[cfg(feature = "launchpad-mk2")]
    if let Some(&[a, b]) = input.get(BASE_WIRE_SIZE..) {
        settings.user_channels = [a, b];
    }
    settings.sanitize();
    settings.fill_empty_custom_palettes();
    Ok(())
}

#[inline(never)]
pub(crate) fn valid_wire_len(input: &[u8]) -> Option<usize> {
    if input.len() < BASE_WIRE_SIZE || input[..SETTINGS_MAGIC.len()] != SETTINGS_MAGIC {
        return None;
    }

    let stored_crc = u32::from_le_bytes([
        input[SETTINGS_CRC_OFFSET],
        input[SETTINGS_CRC_OFFSET + 1],
        input[SETTINGS_CRC_OFFSET + 2],
        input[SETTINGS_CRC_OFFSET + 3],
    ]);

    if SETTINGS_WIRE_SIZE > BASE_WIRE_SIZE
        && input.len() >= SETTINGS_WIRE_SIZE
        && stored_crc == crc32(&input[SETTINGS_DATA_OFFSET..SETTINGS_WIRE_SIZE])
    {
        return Some(SETTINGS_WIRE_SIZE);
    }
    (stored_crc == crc32(&input[SETTINGS_DATA_OFFSET..BASE_WIRE_SIZE])).then_some(BASE_WIRE_SIZE)
}
