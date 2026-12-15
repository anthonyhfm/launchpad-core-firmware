// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use crate::app::AppId;
use crate::sys::midi::MidiPort;

#[cfg(feature = "launchpad-mini-mk3")]
const MODERN_DEVICE_ID: u8 = 0x0d;

#[cfg(feature = "launchpad-x")]
const MODERN_DEVICE_ID: u8 = 0x0c;

#[cfg(feature = "launchpad-pro-mk3")]
const MODERN_DEVICE_ID: u8 = 0x0e;

#[cfg(feature = "launchpad-mk2")]
const LEGACY_DEVICE_ID: u8 = 0x18;
#[cfg(feature = "launchpad-mk2")]
const LEGACY_MAX_LED_INDEX: u8 = 111;

#[cfg(feature = "launchpad-pro")]
const LEGACY_DEVICE_ID: u8 = 0x10;
#[cfg(feature = "launchpad-pro")]
const LEGACY_MAX_LED_INDEX: u8 = 99;

#[cfg(feature = "launchpad-mk2")]
fn map_grid(row: u8, col: u8) -> Option<u8> {
    if row > 8 || col > 8 {
        return None;
    }

    if row < 8 && col < 8 {
        Some((row + 1) * 10 + (col + 1))
    } else if row == 8 && col < 8 {
        Some(104 + col)
    } else if col == 8 && row < 8 {
        Some((row + 1) * 10 + 9)
    } else {
        None
    }
}

#[cfg(feature = "launchpad-pro")]
fn map_grid(row: u8, col: u8) -> Option<u8> {
    if row > 9 || col > 9 {
        return None;
    }
    if (row == 0 || row == 9) && (col == 0 || col == 9) {
        return None;
    }

    Some(row * 10 + col)
}

pub fn execute(_app: AppId, _port: MidiPort, _data: &[u8]) -> bool {
    #[cfg(any(
        feature = "launchpad-mini-mk3",
        feature = "launchpad-x",
        feature = "launchpad-pro-mk3"
    ))]
    {
        if handle_modern(_data, MODERN_DEVICE_ID) {
            return true;
        }
    }

    #[cfg(any(feature = "launchpad-mk2", feature = "launchpad-pro"))]
    {
        if handle_legacy(_data, LEGACY_DEVICE_ID, map_grid, LEGACY_MAX_LED_INDEX) {
            return true;
        }
    }

    false
}

#[cfg(any(
    feature = "launchpad-mini-mk3",
    feature = "launchpad-x",
    feature = "launchpad-pro-mk3"
))]
pub fn handle_modern(data: &[u8], device_id: u8) -> bool {
    if data.len() < 8 || data[0] != 0xf0 || data.last() != Some(&0xf7) {
        return false;
    }

    if !matches!(
        data,
        [0xf0, 0x00, 0x20, 0x29, 0x02, id, 0x03, ..] if *id == device_id
    ) {
        return false;
    }

    let mut index = 7;
    while index < data.len() - 1 {
        if index + 2 > data.len() - 1 {
            break;
        }

        let lighting_type = data[index];
        let led_index = data[index + 1];
        index += 2;

        match lighting_type {
            0 => {
                if index >= data.len() - 1 {
                    break;
                }
                crate::sys::led::set_palette(led_index, data[index]);
                index += 1;
            }

            1 => {
                if index + 2 > data.len() - 1 {
                    break;
                }
                index += 2;
            }

            2 => {
                if index + 1 > data.len() - 1 {
                    break;
                }
                index += 1;
            }

            3 => {
                if index + 3 > data.len() - 1 {
                    break;
                }
                let r = data[index] & 0x3f;
                let g = data[index + 1] & 0x3f;
                let b = data[index + 2] & 0x3f;
                index += 3;
                crate::sys::led::set_rgb(led_index, r, g, b);
            }

            _ => break,
        }
    }

    true
}

#[cfg(any(feature = "launchpad-mk2", feature = "launchpad-pro"))]
pub fn handle_legacy(
    data: &[u8],
    device_id: u8,
    map_grid: impl Fn(u8, u8) -> Option<u8>,
    max_led_index: u8,
) -> bool {
    let [0xf0, 0, 0x20, 0x29, 2, id, command, payload @ .., 0xf7] = data else {
        return false;
    };
    if *id != device_id {
        return false;
    }

    match (*command, payload) {
        (0x0a, entries) => {
            for entry in entries.chunks_exact(2) {
                if entry[0] <= max_led_index {
                    crate::sys::led::novation(entry[0], entry[1]);
                }
            }
        }
        (0x0b, entries) => {
            for entry in entries.chunks_exact(4) {
                if entry[0] <= max_led_index {
                    crate::sys::led::set_rgb(
                        entry[0],
                        entry[1] & 0x3f,
                        entry[2] & 0x3f,
                        entry[3] & 0x3f,
                    );
                }
            }
        }
        (0x0c, [col, entries @ ..]) => {
            for (row, &colour) in entries.iter().enumerate() {
                if let Some(led_index) = map_grid(row as u8, *col) {
                    crate::sys::led::novation(led_index, colour);
                }
            }
        }
        (0x0d, [row, entries @ ..]) => {
            for (col, &colour) in entries.iter().enumerate() {
                if let Some(led_index) = map_grid(*row, col as u8) {
                    crate::sys::led::novation(led_index, colour);
                }
            }
        }
        (0x0e, _) => {
            let velocity = data[7];
            for led_index in 0..=max_led_index {
                crate::sys::led::novation(led_index, velocity);
            }
        }
        (0x0f, [grid, entries @ ..]) => {
            let span = match grid {
                0 => 0..=9,
                1 => 1..=8,
                _ => return true,
            };
            let mut colours = entries.chunks_exact(3);
            for row in span.clone() {
                for col in span.clone() {
                    let Some(rgb) = colours.next() else {
                        return true;
                    };
                    if let Some(index) = map_grid(row, col) {
                        crate::sys::led::set_rgb(
                            index,
                            rgb[0] & 0x3f,
                            rgb[1] & 0x3f,
                            rgb[2] & 0x3f,
                        );
                    }
                }
            }
        }
        _ => {}
    }
    true
}
