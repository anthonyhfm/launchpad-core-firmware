// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

const LP_LED_COUNT: usize = 100; // not actually true physically but it's true for the xy indexing
const LP_LED_PLANES: usize = 6;

const OVERLAY: u8 = 254;
const OFF: u8 = 255;
#[rustfmt::skip]
const GREEN_MAP: [u8; LP_LED_COUNT] = [
    OFF,  61, 125, 189, 253,  58, 122, 186, 250, OVERLAY,
    OFF,  55, 119, 183, 247,  52, 116, 180, 244,  37,
    OFF,  49, 113, 177, 241,  46, 110, 174, 238, 101,
    OFF,  43, 107, 171, 235,  40, 104, 168, 232, 165,
    OFF,  29,  93, 157, 221,  26,  90, 154, 218, 229,
    OFF,  23,  87, 151, 215,  20,  84, 148, 212,  34,
    OFF,  17,  81, 145, 209,  14,  78, 142, 206,  98,
    OFF,  11,  75, 139, 203,   8,  72, 136, 200, 162,
    OFF,   5,  69, 133, 197,   2,  66, 130, 194, 226,
    OFF, OFF, OFF, OFF, OFF, OFF, OFF, OFF, OFF, OFF,
];

pub struct Leds {
    pub fb: [[u8; 32]; 6],
    pub overlay_r: u8,
    pub overlay_g: u8,
    pub overlay_b: u8,
    brightness: u8,
}

impl Leds {
    pub fn new() -> Self {
        Self {
            fb: [[0xff; 32]; 6],
            overlay_r: 0,
            overlay_g: 0,
            overlay_b: 0,
            brightness: 7,
        }
    }

    pub fn set_led(&mut self, led: u8, rgb: u32) {
        let red = if led == 9 { rgb >> 12 } else { rgb >> 18 };
        self.set_led_rgb(led, red as u8, (rgb >> 10) as u8, (rgb >> 2) as u8);
    }

    #[inline(never)]
    pub fn set_led_rgb(&mut self, led: u8, r: u8, g: u8, b: u8) {
        match GREEN_MAP.get(led as usize).copied() {
            None | Some(OFF) => {}
            Some(OVERLAY) => {
                self.overlay_r = r & 0x3f;
                self.overlay_g = g & 0x3f;
                self.overlay_b = b & 0x3f;
            }
            Some(base) => {
                self.fb_write_intensity6(base + 1, r);
                self.fb_write_intensity6(base, g);
                self.fb_write_intensity6(base + 2, b);
            }
        }
    }

    #[inline(always)]
    fn fb_write_intensity6(&mut self, bit_index: u8, intensity: u8) {
        let byte_index = (bit_index as usize) >> 3;
        let mask = 0x80u8 >> (bit_index & 7);
        for plane in 0..LP_LED_PLANES {
            let dst = &mut self.fb[plane][byte_index];
            if (intensity >> plane) & 1 == 0 {
                *dst |= mask;
            } else {
                *dst &= !mask;
            }
        }
    }

    pub fn fill(&mut self, rgb: u32) {
        for i in 0..100 {
            self.set_led(i, rgb);
        }
    }

    pub fn brightness(&self) -> u8 {
        self.brightness
    }

    pub fn set_brightness(&mut self, brightness: u8) {
        self.brightness = if brightness > 7 { 7 } else { brightness };
    }
}
