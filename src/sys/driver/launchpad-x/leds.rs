// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister
// Copyright (C) 2026 ZephyrCodesStuff

const LP_LED_COUNT: usize = 100;
const LP_LED_PLANES: usize = 6;

// ARM Cortex-M4 Quad 8-bit SIMD Color Helpers (1 clock cycle per 4 channels)
#[inline(always)]
pub fn blend_rgb_50_50(color_a: u32, color_b: u32) -> u32 {
    let res: u32;
    unsafe {
        core::arch::asm!(
            "uhadd8 {0}, {1}, {2}",
            out(reg) res,
            in(reg) color_a,
            in(reg) color_b,
            options(nomem, nostack, preserves_flags)
        );
    }
    res
}

#[inline(always)]
pub fn add_rgb_saturating(color_a: u32, color_b: u32) -> u32 {
    let res: u32;
    unsafe {
        core::arch::asm!(
            "uqadd8 {0}, {1}, {2}",
            out(reg) res,
            in(reg) color_a,
            in(reg) color_b,
            options(nomem, nostack, preserves_flags)
        );
    }
    res
}

const OVERLAY: u8 = 254;
const OFF: u8 = 255;
#[rustfmt::skip]
const GREEN_MAP: [u8; LP_LED_COUNT] = [
    OFF,  53, 117, 181, 245,  50, 114, 178, 242, OVERLAY,
    OFF,  47, 111, 175, 239,  44, 108, 172, 236,  61,
    OFF,  41, 105, 169, 233,  38, 102, 166, 230, 125,
    OFF,  35,  99, 163, 227,  32,  96, 160, 224, 189,
    OFF,  29,  93, 157, 221,  26,  90, 154, 218, 253,
    OFF,  23,  87, 151, 215,  20,  84, 148, 212,  58,
    OFF,  17,  81, 145, 209,  14,  78, 142, 206, 122,
    OFF,  11,  75, 139, 203,   8,  72, 136, 200, 186,
    OFF,   5,  69, 133, 197,   2,  66, 130, 194, 250,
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
            brightness: 8,
        }
    }

    pub fn set_led(&mut self, led: u8, rgb: u32) {
        let red = rgb >> 18;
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
        for i in 0..LP_LED_COUNT {
            self.set_led(i as u8, rgb);
        }
    }

    pub fn brightness(&self) -> u8 {
        self.brightness
    }

    pub fn set_brightness(&mut self, brightness: u8) {
        self.brightness = brightness.min(8);
    }
}
