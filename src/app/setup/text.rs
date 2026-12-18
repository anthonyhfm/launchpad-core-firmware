// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use crate::sys::led;

pub(crate) struct Text {
    line_mask: [u8; 4],
    color_mask: u8,
    primary_color: u32,
    secondary_color: u32,
}

impl Text {
    // C and F occupy the first five columns of both CFW and CFG.
    pub(super) const fn cf_title(last: [u8; 4], primary: u32, secondary: u32) -> Self {
        Self::new(
            [
                0b11111_000 | last[0],
                0b10100_000 | last[1],
                0b10110_000 | last[2],
                0b11100_000 | last[3],
            ],
            0b11_000_111,
            primary,
            secondary,
        )
    }

    pub const fn new(
        line_mask: [u8; 4],
        color_mask: u8,
        primary_color: u32,
        secondary_color: u32,
    ) -> Self {
        Self {
            line_mask,
            color_mask,
            primary_color,
            secondary_color,
        }
    }

    #[inline(never)]
    pub fn draw(&self) {
        for (y, mut remaining) in self.line_mask.into_iter().enumerate() {
            let base_pos = 88 - (y as u8 * 10);
            while remaining != 0 {
                let x = remaining.trailing_zeros() as u8;
                // Remove the lowest set bit to advance to the next lit pad.
                remaining &= remaining - 1;
                let color = if (self.color_mask & (1 << x)) != 0 {
                    self.primary_color
                } else {
                    self.secondary_color
                };
                led::set(base_pos - x, color);
            }
        }
    }
}
