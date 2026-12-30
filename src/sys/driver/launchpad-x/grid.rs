// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister
// Copyright (C) 2026 ZephyrCodesStuff

use stm32_metapac as pac;

use super::inputs::{GridEvent, Inputs};
use super::leds::Leds;

const SCAN_PHASE_LUT: [u8; 96] = [
    0, 3, 2, 4, 5, 0, 3, 2, 1, 5, 0, 3, 4, 1, 5, 0, 2, 4, 1, 5, 3, 2, 4, 1, 4, 0, 3, 2, 2, 5, 0, 3,
    3, 1, 5, 0, 0, 4, 1, 5, 5, 2, 4, 1, 1, 3, 2, 4, 2, 4, 0, 3, 3, 2, 5, 0, 0, 3, 1, 5, 5, 0, 4, 1,
    1, 5, 2, 4, 4, 1, 3, 2, 3, 2, 4, 0, 0, 3, 2, 5, 5, 0, 3, 1, 1, 5, 0, 4, 4, 1, 5, 2, 2, 4, 1, 3,
];
const BRIGHTNESS_BASE_LUT: [u8; 9] = [0x77, 0x6d, 0x62, 0x58, 0x4d, 0x43, 0x38, 0x2d, 0x22];
// Each group of 24 PWM slots starts one row earlier.
fn scan_row(slot: u8) -> u8 {
    slot.wrapping_sub(slot / 24) & 3
}

const ROW_MASK: [u16; 4] = [1 << 0, 1 << 1, 1 << 2, 1 << 10];
pub struct Grid {
    scan_slot: u8,
    mux_bank: u8,
    active_mux_bank: u8,
    pressure_pending_bank: u8,
    pressure_pending_valid: bool,
    leds: Leds,
    inputs: Inputs,
}

impl Grid {
    pub fn new() -> Self {
        let mut inputs = Inputs::new();
        init_led_hardware();
        inputs.init_hardware();

        let mut this = Self {
            scan_slot: 0,
            mux_bank: 0,
            active_mux_bank: 0,
            pressure_pending_bank: 0,
            pressure_pending_valid: false,
            leds: Leds::new(),
            inputs,
        };
        this.leds.fill(0x00ff00);
        this
    }

    pub fn prepare_phase(&mut self) {
        if self.pressure_pending_valid
            && self
                .inputs
                .finish_pressure_capture(self.pressure_pending_bank)
        {
            self.pressure_pending_valid = false;
        }

        let row = scan_row(self.scan_slot) as usize;
        let phase = SCAN_PHASE_LUT[self.scan_slot as usize] as usize;
        let start = row * 8;
        let prev_slot =
            ((self.scan_slot as usize) + SCAN_PHASE_LUT.len() - 1) % SCAN_PHASE_LUT.len();
        let group = ((prev_slot >> 2) & 0x03) as u8;
        let capture_row = scan_row(prev_slot as u8);
        let mux_bank = self.mux_bank;

        self.inputs
            .capture_side(group, capture_row, sample_side_inputs());

        gpio_reset_c(1 << 11);
        gpio_set_b((1 << 0) | (1 << 1) | (1 << 2) | (1 << 10));
        // The three binary multiplexer inputs are PB5..PB7.
        let pins = u16::from(mux_bank) << 5;
        gpio_reset_b(pins ^ (7 << 5));
        gpio_set_b(pins);

        self.active_mux_bank = mux_bank;
        self.mux_bank = (mux_bank + 1) & 0x07;

        spi3_transfer_8(&self.leds.fb[phase][start..start + 8]);
        self.inputs.start_pressure_capture(self.active_mux_bank);
    }

    pub fn drive_phase(&mut self) {
        let row = scan_row(self.scan_slot) as usize;
        let phase = SCAN_PHASE_LUT[self.scan_slot as usize];
        let phase_mask = 1u8 << phase;

        let pc_bsrr = (1 << 11)
            | (if (self.leds.overlay_r & phase_mask) != 0 {
                1 << (7 + 16)
            } else {
                1 << 7
            })
            | (if (self.leds.overlay_g & phase_mask) != 0 {
                1 << (8 + 16)
            } else {
                1 << 8
            })
            | (if (self.leds.overlay_b & phase_mask) != 0 {
                1 << (9 + 16)
            } else {
                1 << 9
            });
        pac::GPIOC
            .bsrr()
            .write_value(pac::gpio::regs::Bsrr(pc_bsrr));
        gpio_reset_b(ROW_MASK[row]);

        self.pressure_pending_bank = self.active_mux_bank;
        self.pressure_pending_valid = true;
    }

    pub fn advance_slot(&mut self) {
        self.scan_slot += 1;
        if self.scan_slot as usize >= SCAN_PHASE_LUT.len() {
            self.scan_slot = 0;
        }
    }

    pub fn frame_complete(&self) -> bool {
        self.scan_slot == 0
    }

    pub fn process_inputs(&mut self) {
        self.inputs.service();
    }

    pub fn poll_event(&mut self) -> Option<GridEvent> {
        self.inputs.pop_event()
    }

    pub fn set_led(&mut self, index: u8, color: u32) {
        self.leds.set_led(flip_index(index), color);
    }

    pub fn set_led_rgb(&mut self, index: u8, r: u8, g: u8, b: u8) {
        self.leds.set_led_rgb(flip_index(index), r, g, b);
    }

    pub fn fill(&mut self, color: u32) {
        self.leds.fill(color);
    }

    pub fn brightness(&self) -> u8 {
        self.leds.brightness()
    }

    pub fn set_brightness(&mut self, brightness: u8) {
        self.leds.set_brightness(brightness);
    }

    pub fn prepare_delay_us(&self) -> u64 {
        u64::from(BRIGHTNESS_BASE_LUT[self.brightness_index()])
    }

    pub fn drive_delay_us(&self) -> u64 {
        let phase = SCAN_PHASE_LUT[self.scan_slot as usize] as usize;
        // A two-microsecond offset plus a binary-weighted dwell time.
        (2 + ((self.brightness_index() + 3) << phase)) as u64
    }

    fn brightness_index(&self) -> usize {
        // LPX 351 maps the eight Setup positions through 0..255 to nine PWM rows.
        [0, 1, 2, 3, 5, 6, 7, 8][self.leds.brightness().min(7) as usize]
    }
}

fn flip_index(index: u8) -> u8 {
    (index % 10) + (9 - (index / 10)) * 10
}

fn sample_side_inputs() -> u16 {
    // PC0..3 sample the four buttons. Spread them to bits 0, 4, 8, 12.
    let bits = pac::GPIOC.idr().read().0 & 15;
    let pairs = (bits | bits << 6) & 0x303;
    ((pairs | pairs << 3) & 0x1111) as u16
}

fn init_led_hardware() {
    critical_section::with(|_cs| {
        pac::RCC.ahb1enr().modify(|w| {
            w.set_gpioben(true);
            w.set_gpiocen(true);
        });
        pac::RCC.apb1enr().modify(|w| w.set_spi3en(true));
    });

    // Configure the rows, multiplexer and LED SPI together. Leave
    // PB12..PB15 to the independent flash bus.
    const fn pin_fields(pins: &[u8]) -> u32 {
        let mut fields = 0;
        let mut i = 0;
        while i < pins.len() {
            fields |= 1 << (2 * pins[i]);
            i += 1;
        }
        fields
    }
    const B_OUT: u32 = pin_fields(&[0, 1, 2, 5, 6, 7, 10]);
    const C_OUT: u32 = pin_fields(&[7, 8, 9, 11]);
    const C_SPI: u32 = pin_fields(&[10, 12]);
    const B_MASK: u32 = B_OUT * 3;
    const C_MASK: u32 = (C_OUT | C_SPI) * 3;
    pac::GPIOB.moder().modify(|w| w.0 = (w.0 & !B_MASK) | B_OUT);
    pac::GPIOB.ospeedr().modify(|w| w.0 |= B_MASK);
    pac::GPIOB.pupdr().modify(|w| w.0 &= !B_MASK);
    // PC0..3 sample the four side buttons. PC10 and PC12 use AF6.
    pac::GPIOC.afr(1).modify(|w| {
        w.set_afr(2, 6);
        w.set_afr(4, 6);
    });
    pac::GPIOC
        .moder()
        .modify(|w| w.0 = (w.0 & !(C_MASK | 0xff)) | C_OUT | (C_SPI << 1));
    pac::GPIOC.ospeedr().modify(|w| w.0 |= C_MASK);
    pac::GPIOC.pupdr().modify(|w| w.0 &= !(C_MASK | 0xff));

    gpio_set_b((1 << 0) | (1 << 1) | (1 << 2) | (1 << 10));
    gpio_set_c((1 << 7) | (1 << 8) | (1 << 9));
    gpio_reset_c(1 << 11);
    gpio_reset_b((1 << 5) | (1 << 6) | (1 << 7));

    pac::SPI3.cr1().write(|w| {
        w.set_mstr(pac::spi::vals::Mstr::MASTER);
        w.set_ssm(true);
        w.set_ssi(true);
        w.set_br(pac::spi::vals::Br::DIV8);
    });
    pac::SPI3.cr1().modify(|w| w.set_spe(true));
}

fn spi3_transfer_8(tx: &[u8]) {
    if tx.len() < 8 {
        return;
    }

    let dr_ptr = pac::SPI3.dr().as_ptr() as *mut u8;
    for byte in &tx[..8] {
        while !pac::SPI3.sr().read().txe() {}
        unsafe { core::ptr::write_volatile(dr_ptr, *byte) };
    }

    while pac::SPI3.sr().read().bsy() {}
    let _ = unsafe { core::ptr::read_volatile(dr_ptr) };
    let _ = pac::SPI3.sr().read();
}

fn gpio_set_b(pins: u16) {
    pac::GPIOB
        .bsrr()
        .write_value(pac::gpio::regs::Bsrr(pins as u32));
}

fn gpio_reset_b(pins: u16) {
    pac::GPIOB
        .bsrr()
        .write_value(pac::gpio::regs::Bsrr((pins as u32) << 16));
}

fn gpio_set_c(pins: u16) {
    pac::GPIOC
        .bsrr()
        .write_value(pac::gpio::regs::Bsrr(pins as u32));
}

fn gpio_reset_c(pins: u16) {
    pac::GPIOC
        .bsrr()
        .write_value(pac::gpio::regs::Bsrr((pins as u32) << 16));
}
