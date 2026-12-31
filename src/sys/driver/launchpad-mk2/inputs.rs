// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use crate::app::SurfaceEvent;

pub const SHIFT_BYTES_PER_SCAN: usize = 8;
pub const GROUP_COUNT: usize = 4;
pub const RAW_BUTTON_BYTES: usize = GROUP_COUNT * SHIFT_BYTES_PER_SCAN;

pub const MK2_KEY_COUNT: usize = 80;
const PRESS_VALUE: u8 = 127;
const PRESS_DEBOUNCE_TICKS: u8 = 2;
const RELEASE_DELAY_TICKS: u8 = 0x20;

// Each group contributes 20 switches, MSB first. Keep debounce state
// in scan order so the table maps directly to logical surface indices.
#[rustfmt::skip]
const SURFACE: [u8; MK2_KEY_COUNT] = [
    91, 95, 81, 85, 71, 75, 61, 65, 51, 55, 41, 45, 31, 35, 21, 25, 11, 15, 89, 49,
    92, 96, 82, 86, 72, 76, 62, 66, 52, 56, 42, 46, 32, 36, 22, 26, 12, 16, 79, 39,
    93, 97, 83, 87, 73, 77, 63, 67, 53, 57, 43, 47, 33, 37, 23, 27, 13, 17, 69, 29,
    94, 98, 84, 88, 74, 78, 64, 68, 54, 58, 44, 48, 34, 38, 24, 28, 14, 18, 59, 19,
];

pub struct Inputs {
    debounce: [u8; MK2_KEY_COUNT],
}

impl Inputs {
    pub const fn new() -> Self {
        Self {
            debounce: [0; MK2_KEY_COUNT],
        }
    }

    pub fn decode_buttons(
        &mut self,
        raw: &[u8; RAW_BUTTON_BYTES],
        mut emit: impl FnMut(SurfaceEvent),
    ) {
        for (i, state) in self.debounce.iter_mut().enumerate() {
            let bit = i % 20;
            let byte = raw[i / 20 * SHIFT_BYTES_PER_SCAN + bit / 8];
            let pressed = byte & (0x80 >> (bit % 8)) != 0;
            let changed = if pressed {
                debounce_pressed(state, PRESS_DEBOUNCE_TICKS)
            } else {
                debounce_released(state, RELEASE_DELAY_TICKS)
            };
            if changed {
                emit(SurfaceEvent {
                    index: SURFACE[i],
                    pressed,
                    value: if pressed { PRESS_VALUE } else { 0 },
                });
            }
        }
    }
}

fn debounce_pressed(state: &mut u8, press_ticks: u8) -> bool {
    let current = *state;
    if current == 0 {
        *state = press_ticks;
        return false;
    }

    if current < 0x80 {
        let next = current - 1;
        if next == 0 {
            *state = 0x80;
            return true;
        }
        *state = next;
        return false;
    }

    if current != 0x80 {
        *state = 0x80;
    }
    false
}

fn debounce_released(state: &mut u8, release_delay: u8) -> bool {
    let current = *state;
    if current == 0 {
        return false;
    }

    if current < 0x80 {
        *state = 0;
        return false;
    }

    if current == 0x80 {
        *state = release_delay.wrapping_add(0x80);
        return false;
    }

    let next = current.wrapping_sub(1);
    if next == 0x80 {
        *state = 0;
        return true;
    }

    *state = next;
    false
}
