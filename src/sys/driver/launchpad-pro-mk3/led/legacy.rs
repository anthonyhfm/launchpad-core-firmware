// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

pub const LED_COLOR_OFF: u32 = 0;
pub const LED_BATCH_SIZE: usize = 15;
pub const LED_HW_UNKNOWN: u32 = 0xffff_ffff;
pub const LED_COMMIT_INDEX: u8 = 0xff;

use super::super::map::LED_REMAP;
use super::super::runtime::M0Link;
use super::LED_COUNT;

pub struct Leds {
    resync_pending: bool,
    target: [u32; LED_COUNT],
    hw: [u32; LED_COUNT],
    seq: [u64; LED_COUNT],
    global_seq: u64,
}

impl Leds {
    pub fn new() -> Self {
        Self {
            resync_pending: false,
            target: [LED_COLOR_OFF; LED_COUNT],
            hw: [LED_HW_UNKNOWN; LED_COUNT],
            seq: [0; LED_COUNT],
            global_seq: 1, // Untouched LEDs have sequence zero.
        }
    }

    pub fn task(&mut self, link: &mut M0Link) {
        if !link.is_ready() {
            self.resync_pending = true;
            return;
        }

        if link.led_tx_slots < 2 {
            return;
        }

        if self.resync_pending {
            self.hw.fill(LED_HW_UNKNOWN);
            self.resync_pending = false;
        }

        // Keep only the newest changes that fit into one M0 transfer.
        // Inserting into this short list replaces a full sort of all LEDs.
        let mut newest = [0u8; LED_BATCH_SIZE];
        let mut len = 0;
        for (i, &rgb) in self.target.iter().enumerate() {
            if self.hw[i] == rgb {
                continue;
            }
            let mut j = len;
            while j > 0 && self.seq[newest[j - 1] as usize] < self.seq[i] {
                if j < LED_BATCH_SIZE {
                    newest[j] = newest[j - 1];
                }
                j -= 1;
            }
            if j < LED_BATCH_SIZE {
                newest[j] = i as u8;
                len = (len + 1).min(LED_BATCH_SIZE);
            }
        }

        let batch = &newest[..len];
        if batch.is_empty() {
            return;
        }

        for &idx in batch {
            if !link.send_cmd_55(idx, self.target[idx as usize]) {
                self.resync_pending = true;
                return;
            }
        }

        if !link.send_cmd_55(LED_COMMIT_INDEX, LED_COLOR_OFF) {
            self.resync_pending = true;
            return;
        }
        if link.led_tx_slots > 0 {
            link.led_tx_slots -= 1;
        }

        for &idx in batch {
            let idx = idx as usize;
            self.hw[idx] = self.target[idx];
        }
    }

    pub fn set_rgb_led(&mut self, index: u8, r: u8, g: u8, b: u8) {
        let Some(&m) = LED_REMAP.get(index as usize) else {
            return;
        };

        let mapped = m as usize;

        if mapped == 0xff {
            return;
        }

        let rgb = ((r.min(0x3f) as u32) << 18)
            | ((g.min(0x3f) as u32) << 10)
            | ((b.min(0x3f) as u32) << 2);

        if self.target[mapped] != rgb {
            self.target[mapped] = rgb;
            self.seq[mapped] = self.global_seq;
            self.global_seq = self.global_seq.wrapping_add(1);
        }
    }

    pub fn set_led(&mut self, index: u8, color: u32) {
        self.set_rgb_led(
            index,
            ((color >> 18) & 0x3f) as u8,
            ((color >> 10) & 0x3f) as u8,
            ((color >> 2) & 0x3f) as u8,
        );
    }
}
