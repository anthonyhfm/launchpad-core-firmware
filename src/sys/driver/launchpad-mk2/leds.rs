// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use core::ptr;
use core::sync::atomic::{AtomicPtr, AtomicU8, Ordering, compiler_fence};

use cortex_m::register::{basepri, basepri_max};
use embassy_stm32::interrupt::{self, InterruptExt, Priority};

use super::grid::Grid;

const LED_PLANE_SIZE: usize = 256;
const GROUP_COUNT: usize = 4;
const GROUP_STRIDE: usize = 64;
const SHIFT_BYTES_PER_GROUP: usize = 8;

// Surface index to the first of three adjacent lanes (green, red, blue).
// Both planes use the same scan order. 0xff marks an absent key.
#[rustfmt::skip]
const GREEN_LANE: [u8; 100] = [
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0x05, 0x45, 0x85, 0xc5, 0x02, 0x42, 0x82, 0xc2, 0xe2,
    0xff, 0x0b, 0x4b, 0x8b, 0xcb, 0x08, 0x48, 0x88, 0xc8, 0xa2,
    0xff, 0x11, 0x51, 0x91, 0xd1, 0x0e, 0x4e, 0x8e, 0xce, 0x62,
    0xff, 0x17, 0x57, 0x97, 0xd7, 0x14, 0x54, 0x94, 0xd4, 0x22,
    0xff, 0x1d, 0x5d, 0x9d, 0xdd, 0x1a, 0x5a, 0x9a, 0xda, 0xe5,
    0xff, 0x2b, 0x6b, 0xab, 0xeb, 0x28, 0x68, 0xa8, 0xe8, 0xa5,
    0xff, 0x31, 0x71, 0xb1, 0xf1, 0x2e, 0x6e, 0xae, 0xee, 0x65,
    0xff, 0x37, 0x77, 0xb7, 0xf7, 0x34, 0x74, 0xb4, 0xf4, 0x25,
    0xff, 0x3d, 0x7d, 0xbd, 0xfd, 0x3a, 0x7a, 0xba, 0xfa, 0xff,
];

#[inline(never)]
fn apply_led_brightness(value: u8, brightness: u8) -> u8 {
    let value = value.min(0x3f);
    if value == 0 {
        return 0;
    }

    let x = brightness.min(7) as u32;
    ((((value as u32 - 1) * (63 * (x + 5) * (x + 5) - 144)) / (62 * 144)) + 1) as u8
}

pub struct Leds {
    plane: [u8; LED_PLANE_SIZE],
    raw_rgb: [u8; LED_PLANE_SIZE],
    brightness: u8,
}

impl Leds {
    pub fn new() -> Self {
        Self {
            plane: [0; LED_PLANE_SIZE],
            raw_rgb: [0; LED_PLANE_SIZE],
            brightness: 7,
        }
    }

    pub fn clear(&mut self) {
        self.fill(0);
    }

    pub fn fill(&mut self, rgb: u32) {
        for index in 0..GREEN_LANE.len() {
            self.set_led(index as u8, rgb);
        }
    }

    pub fn set_led(&mut self, index: u8, rgb: u32) {
        let [_, r, g, b] = rgb.to_be_bytes();
        self.set_led_rgb(index, r >> 2, g >> 2, b >> 2);
    }

    #[inline(never)]
    pub fn set_led_rgb(&mut self, index: u8, r: u8, g: u8, b: u8) {
        if let Some(&lane @ 0..=253) = GREEN_LANE.get(index as usize) {
            for (i, value) in [g, r, b].into_iter().enumerate() {
                let offset = lane as usize + i;
                self.raw_rgb[offset] = value;
                self.plane[offset] = apply_led_brightness(value, self.brightness);
            }
        }
    }

    pub fn build_group_payload(&self, group: usize, bright_bit: usize, out: &mut [u8; 8]) {
        out.fill(0xff);
        if group >= GROUP_COUNT || bright_bit >= 8 {
            return;
        }

        let mask = 1u8 << bright_bit;
        let base = group * GROUP_STRIDE;

        for (byte_idx, dst) in out.iter_mut().enumerate().take(SHIFT_BYTES_PER_GROUP) {
            let mut bits = 0u8;
            let src = base + byte_idx * 8;
            for lane in 0..8 {
                if self.plane[src + lane] & mask != 0 {
                    bits |= 1 << lane;
                }
            }
            *dst = !bits;
        }
    }

    pub fn brightness(&self) -> u8 {
        self.brightness
    }

    pub fn set_brightness(&mut self, brightness: u8) {
        self.brightness = brightness.min(7);
        for (scaled, &raw) in self.plane.iter_mut().zip(&self.raw_rgb) {
            *scaled = apply_led_brightness(raw, self.brightness);
        }
    }
}

const RCC_APB1ENR: *mut u32 = 0x4002_101c as *mut u32;
const TIM2_CR1: *mut u32 = 0x4000_0000 as *mut u32;
const TIM2_DIER: *mut u32 = 0x4000_000c as *mut u32;
const TIM2_SR: *mut u32 = 0x4000_0010 as *mut u32;
const TIM2_EGR: *mut u32 = 0x4000_0014 as *mut u32;
const TIM2_CNT: *mut u32 = 0x4000_0024 as *mut u32;
const TIM2_PSC: *mut u32 = 0x4000_0028 as *mut u32;
const TIM2_ARR: *mut u32 = 0x4000_002c as *mut u32;

const RCC_APB1ENR_TIM2EN: u32 = 1 << 0;
const TIM_CR1_CEN: u32 = 1 << 0;
const TIM_DIER_UIE: u32 = 1 << 0;
const TIM_SR_UIF: u32 = 1 << 0;
const TIM_EGR_UG: u32 = 1 << 0;
const TIM_CR1_MK2_BASE: u32 = 0x0014;

const BLANK_PHASE_TICKS: u16 = 20;
const SHIFT_SETTLE_TICKS: u16 = 2;
const BRIGHT_TIMES_USB_POWER: [u16; 6] = [2, 374, 14, 182, 38, 86];
const MIN_IRQ_INTERVAL_TICKS: u16 = 2;

static GRID: AtomicPtr<Grid> = AtomicPtr::new(ptr::null_mut());
static SURFACE_PHASE: AtomicU8 = AtomicU8::new(0);

pub fn start_scan(grid: *mut Grid) {
    GRID.store(grid, Ordering::Release);
    SURFACE_PHASE.store(0, Ordering::Relaxed);

    unsafe {
        modify_reg(RCC_APB1ENR, |value| value | RCC_APB1ENR_TIM2EN);
        write_reg(TIM2_CR1, TIM_CR1_MK2_BASE);
        write_reg(TIM2_PSC, 48 - 1);
        write_reg(TIM2_CNT, BLANK_PHASE_TICKS as u32);
        write_reg(TIM2_ARR, BLANK_PHASE_TICKS as u32);
        write_reg(TIM2_EGR, TIM_EGR_UG);
        write_reg(TIM2_SR, 0);
        write_reg(TIM2_DIER, TIM_DIER_UIE);
    }

    interrupt::TIM2.set_priority(Priority::P0);
    interrupt::TIM2.unpend();
    unsafe {
        interrupt::TIM2.enable();
    }

    unsafe {
        modify_reg(TIM2_CR1, |value| value | TIM_CR1_CEN);
    }
}

#[cortex_m_rt::interrupt]
fn TIM2() {
    if unsafe { read_reg(TIM2_SR) } & TIM_SR_UIF == 0 {
        return;
    }

    let grid = GRID.load(Ordering::Acquire);
    if grid.is_null() {
        unsafe {
            write_reg(TIM2_SR, 0);
        }
        return;
    }
    let grid = unsafe { &mut *grid };

    let phase = SURFACE_PHASE.load(Ordering::Relaxed);
    let next_delay = match phase {
        0 => {
            grid.blank_phase();
            BLANK_PHASE_TICKS
        }
        1 => {
            grid.ledshift_phase();
            SHIFT_SETTLE_TICKS
        }
        _ => {
            let bright_step = grid.bright_phase() as usize;
            BRIGHT_TIMES_USB_POWER[bright_step]
        }
    };

    SURFACE_PHASE.store((phase + 1) % 3, Ordering::Relaxed);
    unsafe {
        let ticks = timer_arr_from_ticks(next_delay) as u32;
        write_reg(TIM2_ARR, ticks);
        write_reg(TIM2_CNT, ticks);
        write_reg(TIM2_SR, 0);
    }
}

fn timer_arr_from_ticks(ticks: u16) -> u16 {
    ticks.max(MIN_IRQ_INTERVAL_TICKS)
}

unsafe fn read_reg(reg: *mut u32) -> u32 {
    unsafe { ptr::read_volatile(reg) }
}

unsafe fn write_reg(reg: *mut u32, value: u32) {
    unsafe {
        ptr::write_volatile(reg, value);
    }
}

unsafe fn modify_reg(reg: *mut u32, f: impl FnOnce(u32) -> u32) {
    unsafe {
        let value = ptr::read_volatile(reg);
        ptr::write_volatile(reg, f(value));
    }
}

const RESERVE_P0_BASEPRI: u8 = Priority::P1 as u8;

struct ScanPriorityCriticalSection;
critical_section::set_impl!(ScanPriorityCriticalSection);

unsafe impl critical_section::Impl for ScanPriorityCriticalSection {
    unsafe fn acquire() -> critical_section::RawRestoreState {
        let previous = basepri::read();

        basepri_max::write(RESERVE_P0_BASEPRI);
        compiler_fence(Ordering::SeqCst);
        previous
    }

    unsafe fn release(previous: critical_section::RawRestoreState) {
        compiler_fence(Ordering::SeqCst);
        // SAFETY: `previous` is the exact `BASEPRI` value captured by the
        // matching `acquire`, so this only ever restores the prior level.
        unsafe {
            basepri::write(previous);
        }
    }
}
