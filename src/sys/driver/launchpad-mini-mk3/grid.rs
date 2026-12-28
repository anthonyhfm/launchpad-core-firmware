// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use super::buttons::Buttons;
use super::leds::Leds;
use embassy_stm32::Peri;
use embassy_stm32::gpio::{Level, Output, Speed};
use embassy_stm32::peripherals;
use stm32_metapac as pac;

const SCAN_PHASE_LUT: [u8; 96] = [
    0, 3, 2, 4, 5, 0, 3, 2, 1, 5, 0, 3, 4, 1, 5, 0, 2, 4, 1, 5, 3, 2, 4, 1, 4, 0, 3, 2, 2, 5, 0, 3,
    3, 1, 5, 0, 0, 4, 1, 5, 5, 2, 4, 1, 1, 3, 2, 4, 2, 4, 0, 3, 3, 2, 5, 0, 0, 3, 1, 5, 5, 0, 4, 1,
    1, 5, 2, 4, 4, 1, 3, 2, 3, 2, 4, 0, 0, 3, 2, 5, 5, 0, 3, 1, 1, 5, 0, 4, 4, 1, 5, 2, 2, 4, 1, 3,
];
const BRIGHTNESS_BASE_LUT: [u8; 11] = [
    0x8c, 0x81, 0x77, 0x6d, 0x62, 0x58, 0x4d, 0x43, 0x38, 0x2d, 0x22,
];

// Each group of 24 PWM slots starts one row earlier.
fn scan_row(slot: u8) -> u8 {
    slot.wrapping_sub(slot / 24) & 3
}

const ROW_MASK: [u32; 4] = [1 << 0, 1 << 1, 1 << 2, 1 << 10];
const ROWS: u32 = ROW_MASK[0] | ROW_MASK[1] | ROW_MASK[2] | ROW_MASK[3];

fn active_low(pin: u8, enabled: bool) -> u32 {
    1 << (pin + 16 * enabled as u8)
}

pub struct Grid<'d> {
    // Keep ownership of the configured pins. Update each port together via BSRR.
    _outputs: [Output<'d>; 9],
    scan_slot: u8,
    leds: Leds,
    buttons: Buttons,
}

impl<'d> Grid<'d> {
    pub fn new(
        spi2: Peri<'d, peripherals::SPI2>,
        pb13: Peri<'d, peripherals::PB13>,
        pb15: Peri<'d, peripherals::PB15>,
        pb14: Peri<'d, peripherals::PB14>,
        pa1: Peri<'d, peripherals::PA1>,
        pa4: Peri<'d, peripherals::PA4>,
        pa8: Peri<'d, peripherals::PA8>,
        pb0: Peri<'d, peripherals::PB0>,
        pb1: Peri<'d, peripherals::PB1>,
        pb2: Peri<'d, peripherals::PB2>,
        pb8: Peri<'d, peripherals::PB8>,
        pb10: Peri<'d, peripherals::PB10>,
        pb12: Peri<'d, peripherals::PB12>,
    ) -> Self {
        init_spi2_matrix(spi2, pb13, pb15, pb14);

        let leds = Leds::new();
        let buttons = Buttons::new();

        Self {
            _outputs: [
                Output::new(pa1, Level::Low, Speed::VeryHigh),
                Output::new(pa4, Level::Low, Speed::VeryHigh),
                Output::new(pa8, Level::High, Speed::VeryHigh),
                Output::new(pb0, Level::High, Speed::VeryHigh),
                Output::new(pb1, Level::High, Speed::VeryHigh),
                Output::new(pb2, Level::High, Speed::VeryHigh),
                Output::new(pb8, Level::High, Speed::VeryHigh),
                Output::new(pb10, Level::High, Speed::VeryHigh),
                Output::new(pb12, Level::High, Speed::VeryHigh),
            ],
            scan_slot: 0,
            leds,
            buttons,
        }
    }

    pub fn advance_slot(&mut self) {
        self.scan_slot += 1;
        if self.scan_slot as usize >= SCAN_PHASE_LUT.len() {
            self.scan_slot = 0;
        }
    }

    pub fn prepare_phase(&mut self) {
        let row = scan_row(self.scan_slot) as usize;
        let phase = SCAN_PHASE_LUT[self.scan_slot as usize] as usize;
        let start = row * 8;

        let group = ((self.scan_slot >> 2) & 0x03) as u8;
        let capture_row = ((row as u8) + 3) & 0x03;

        let mut txrx = [0u8; 8];
        txrx.copy_from_slice(&self.leds.fb[phase][start..start + 8]);

        // Blank the rows while shifting the next plane into the latch.
        pac::GPIOA
            .bsrr()
            .write_value(pac::gpio::regs::Bsrr((1 << 17) | (1 << 4)));
        pac::GPIOB.bsrr().write_value(pac::gpio::regs::Bsrr(ROWS));

        spi2_transfer_8(&mut txrx);

        self.buttons.capture_scan(group, capture_row, &txrx);
    }

    pub fn drive_phase(&mut self) {
        let row = scan_row(self.scan_slot) as usize;
        let phase = SCAN_PHASE_LUT[self.scan_slot as usize];
        let phase_mask = 1u8 << phase;

        let blue = active_low(8, self.leds.overlay_b & phase_mask != 0);
        let green = active_low(8, self.leds.overlay_g & phase_mask != 0);
        let red = active_low(12, self.leds.overlay_r & phase_mask != 0);
        pac::GPIOA.bsrr().write_value(pac::gpio::regs::Bsrr(blue));
        pac::GPIOB
            .bsrr()
            .write_value(pac::gpio::regs::Bsrr(green | red));
        pac::GPIOA
            .bsrr()
            .write_value(pac::gpio::regs::Bsrr((1 << 1) | (1 << 20)));
        pac::GPIOB
            .bsrr()
            .write_value(pac::gpio::regs::Bsrr(ROW_MASK[row] << 16));
    }

    pub fn frame_complete(&self) -> bool {
        self.scan_slot == 0
    }

    pub fn button_is_valid(&self, index: u8) -> bool {
        self.buttons.is_valid(index)
    }

    pub fn button_is_pressed(&self, index: u8) -> bool {
        self.buttons.is_pressed(index)
    }

    pub fn set_led(&mut self, index: u8, color: u32) {
        let new_index: u8 = (index % 10) + (9 - (index / 10)) * 10;

        self.leds.set_led(new_index, color);
    }

    pub fn set_led_rgb(&mut self, index: u8, r: u8, g: u8, b: u8) {
        let new_index: u8 = (index % 10) + (9 - (index / 10)) * 10;

        self.leds.set_led_rgb(new_index, r, g, b);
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
        (2 + ((self.brightness_index() + 1) << phase)) as u64
    }

    fn brightness_index(&self) -> usize {
        let level = self.leds.brightness().min(7);
        let raw = ((level << 5) + 14) & 0xfe;
        ((11 * raw as u16) >> 8) as usize
    }
}

// The Mini Mk3 must receive every byte: MISO carries the scanned button matrix.
// This is deliberately a full-duplex transfer, unlike the Launchpad X LED-only SPI path.
fn init_spi2_matrix(
    spi2: Peri<'_, peripherals::SPI2>,
    pb13: Peri<'_, peripherals::PB13>,
    pb15: Peri<'_, peripherals::PB15>,
    pb14: Peri<'_, peripherals::PB14>,
) {
    // Consume the Embassy ownership tokens before directly configuring the same hardware.
    // No other driver owns SPI2 or these pins after Grid::new returns.
    let _ = (spi2, pb13, pb15, pb14);

    critical_section::with(|_cs| {
        pac::RCC.ahb1enr().modify(|w| w.set_gpioben(true));
        pac::RCC.apb1enr().modify(|w| w.set_spi2en(true));
        pac::RCC.apb1rstr().modify(|w| w.set_spi2rst(true));
        pac::RCC.apb1rstr().modify(|w| w.set_spi2rst(false));
    });

    // PB13..15 are SPI2 SCK, MISO and MOSI. All use AF5.
    const SPI_PINS: u32 = 0x3f << 26;
    pac::GPIOB
        .moder()
        .modify(|w| w.0 = (w.0 & !SPI_PINS) | (0x2a << 26));
    pac::GPIOB.ospeedr().modify(|w| w.0 |= SPI_PINS);
    pac::GPIOB.pupdr().modify(|w| w.0 &= !SPI_PINS);
    pac::GPIOB
        .afr(1)
        .modify(|w| w.0 = (w.0 & 0x000f_ffff) | 0x5550_0000);

    // Mirrors Embassy's blocking SPI configuration: mode 0, MSB first, 8-bit full duplex.
    // APB1 runs at 42 MHz, so DIV4 is the closest hardware rate to the previous 10 MHz request.
    pac::SPI2.cr1().write(|w| {
        w.set_mstr(pac::spi::vals::Mstr::MASTER);
        w.set_br(pac::spi::vals::Br::DIV4);
        w.set_cpha(pac::spi::vals::Cpha::FIRST_EDGE);
        w.set_cpol(pac::spi::vals::Cpol::IDLE_LOW);
        w.set_lsbfirst(pac::spi::vals::Lsbfirst::MSBFIRST);
        w.set_ssm(true);
        w.set_ssi(true);
        w.set_rxonly(pac::spi::vals::Rxonly::FULL_DUPLEX);
        w.set_dff(pac::spi::vals::Dff::BITS8);
        w.set_crcen(false);
        w.set_bidimode(pac::spi::vals::Bidimode::UNIDIRECTIONAL);
        w.set_spe(true);
    });
    pac::SPI2.cr2().write(|w| w.set_ssoe(true));
}

#[inline(always)]
fn spi2_transfer_8(data: &mut [u8; 8]) {
    for byte in data {
        *byte = exchange_byte(*byte);
    }
    while pac::SPI2.sr().read().bsy() {}
}

#[inline(never)]
fn exchange_byte(byte: u8) -> u8 {
    let dr = pac::SPI2.dr().as_ptr() as *mut u8;
    while !pac::SPI2.sr().read().txe() {}
    unsafe { core::ptr::write_volatile(dr, byte) };
    while !pac::SPI2.sr().read().rxne() {}
    unsafe { core::ptr::read_volatile(dr) }
}
