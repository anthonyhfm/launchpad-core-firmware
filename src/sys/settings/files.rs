// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use super::Settings;
use crate::storage::{self, Error, Result};
use crate::utils::palette::PALETTE_NOVATION;

pub(super) use crate::storage::crc32;

const PATHS: [&str; 6 + cfg!(feature = "launchpad-pro-mk3") as usize] = [
    "/settings/system.bin",
    "/settings/velocity.bin",
    "/settings/aftertouch.bin",
    "/palettes/0.bin",
    "/palettes/1.bin",
    "/palettes/2.bin",
    #[cfg(feature = "launchpad-pro-mk3")]
    "/settings/midi.bin",
];
const TEMPLATE: [[u8; 128]; 3] = PALETTE_NOVATION.into_channels();
const MAX: usize = 2 + 384 + 4;

pub(crate) const CATALOG_BYTES: usize = {
    let mut total = 2 * 7 + "/settings".len() + "/palettes".len();
    let mut i = 0;
    while i < PATHS.len() {
        total += 7 + PATHS[i].len() + 2 + length(i) + 4;
        i += 1;
    }
    total
};

const fn length(group: usize) -> usize {
    match group {
        0 => 3 + 2 * cfg!(feature = "launchpad-mk2") as usize,
        1 => 2 + cfg!(feature = "pad-trigger-threshold") as usize,
        2 => 2,
        #[cfg(feature = "launchpad-pro-mk3")]
        6 => 1,
        _ => 384,
    }
}

fn encode<'a>(s: &Settings, group: usize, buf: &'a mut [u8; MAX]) -> Option<&'a [u8]> {
    let n = 2 + length(group);
    buf[..2].copy_from_slice(&[group as u8, 1]);
    let data = &mut buf[2..n];
    let default = match group {
        0 => {
            data[..3].copy_from_slice(&[s.brightness, s.palette, s.mirror_enabled]);
            #[cfg(feature = "launchpad-mk2")]
            data[3..].copy_from_slice(&s.user_channels);
            data[0] == 7 && data[1..].iter().all(|&b| b == 0)
        }
        1 => {
            data[..2].copy_from_slice(&[s.velocity_enabled, s.velocity_curve]);
            #[cfg(feature = "pad-trigger-threshold")]
            {
                data[2] = s.pad_trigger_level;
            }
            #[cfg(feature = "pad-trigger-threshold")]
            let default_trigger = super::DEFAULT_PAD_TRIGGER_LEVEL;
            #[cfg(not(feature = "pad-trigger-threshold"))]
            let default_trigger = 0;
            data[..2] == [0, 1] && data.get(2).copied().unwrap_or(0) == default_trigger
        }
        2 => {
            data.copy_from_slice(&[s.aftertouch_mode, s.aftertouch_curve]);
            data == [0, 0]
        }
        #[cfg(feature = "launchpad-pro-mk3")]
        6 => {
            data[0] = u8::from(s.midi.receive_clock)
                | u8::from(s.midi.transmit_clock) << 1
                | u8::from(s.midi.thru) << 2
                | u8::from(s.midi.unquantized) << 3;
            s.midi == super::MidiSettings::DEFAULT
        }
        _ => {
            let palette = &s.custom_palette[group - 3];
            if palette == &TEMPLATE {
                return None;
            }
            data.copy_from_slice(palette.as_flattened());
            false
        }
    };
    if default {
        return None;
    }
    let crc = crc32(&buf[..n]);
    buf[n..n + 4].copy_from_slice(&crc.to_le_bytes());
    Some(&buf[..n + 4])
}

fn decode(s: &mut Settings, group: usize, buf: &[u8]) -> Result<()> {
    let n = 2 + length(group);
    if buf.len() != n + 4
        || buf[..2] != [group as u8, 1]
        || buf[n..] != crc32(&buf[..n]).to_le_bytes()
    {
        return Err(Error::Corrupt);
    }
    let data = &buf[2..n];
    match group {
        0 => {
            s.brightness = data[0];
            s.palette = data[1];
            s.mirror_enabled = data[2];
            #[cfg(feature = "launchpad-mk2")]
            {
                s.user_channels = [data[3], data[4]];
            }
        }
        1 => {
            s.velocity_enabled = data[0];
            s.velocity_curve = data[1];
            #[cfg(feature = "pad-trigger-threshold")]
            {
                s.pad_trigger_level = data[2];
            }
        }
        2 => {
            s.aftertouch_mode = data[0];
            s.aftertouch_curve = data[1];
        }
        #[cfg(feature = "launchpad-pro-mk3")]
        6 => {
            if data[0] > 15 {
                return Err(Error::Corrupt);
            }
            s.midi = super::MidiSettings {
                receive_clock: data[0] & 1 != 0,
                transmit_clock: data[0] & 2 != 0,
                thru: data[0] & 4 != 0,
                unquantized: data[0] & 8 != 0,
            };
        }
        _ => s.custom_palette[group - 3]
            .as_flattened_mut()
            .copy_from_slice(data),
    }
    Ok(())
}

#[inline(never)]
pub(super) fn store(s: &Settings, cat: &mut storage::Catalog) -> Result<()> {
    let mut buf = [0; MAX];
    for (group, path) in PATHS.into_iter().enumerate() {
        cat.set_inline(path, encode(s, group, &mut buf))?;
    }
    Ok(())
}

pub(super) fn load(s: &mut Settings) -> Result<()> {
    storage::mount()?;
    storage::edit_inline(|cat| {
        for (group, path) in PATHS.into_iter().enumerate() {
            if let Some(data) = cat.get_inline(path)? {
                let _ = decode(s, group, data);
            }
        }
        s.sanitize();
        Ok(())
    })
}
