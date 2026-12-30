// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister
// Copyright (C) 2026 ZephyrCodesStuff

use crate::storage::{Error, Result};
use embassy_stm32::Peri;
use embassy_stm32::peripherals;
#[cfg(feature = "launchpad-pro-mk3")]
use embassy_stm32::{
    gpio::{Level, Output, Speed},
    mode::Blocking,
    spi::{Config as SpiConfig, Spi, mode::Master},
    time::Hertz,
};
#[cfg(not(feature = "launchpad-x"))]
use stm32_metapac::SPI1 as PORT;
#[cfg(feature = "launchpad-x")]
use stm32_metapac::SPI2 as PORT;

#[cfg(feature = "launchpad-pro-mk3")]
pub(crate) struct ExtFlash<'d> {
    _spi: Spi<'d, Blocking, Master>,
    cs: Output<'d>,
}

// Both F401 boards have one dedicated NOR port. Retain the pin
// ownership for its entire lifetime, as the grid does for the LED SPI.
#[cfg(not(feature = "launchpad-pro-mk3"))]
pub(crate) struct ExtFlash<'d>(core::marker::PhantomData<&'d mut ()>);

#[cfg(feature = "launchpad-mini-mk3")]
use stm32_metapac::GPIOA as PINS;
#[cfg(feature = "launchpad-x")]
use stm32_metapac::GPIOB as PINS;
#[cfg(not(feature = "launchpad-pro-mk3"))]
const CS: usize = if cfg!(feature = "launchpad-x") { 12 } else { 2 };

impl<'d> ExtFlash<'d> {
    #[cfg(feature = "launchpad-x")]
    pub fn new(
        spi2: Peri<'d, peripherals::SPI2>,
        pb13: Peri<'d, peripherals::PB13>,
        pb15: Peri<'d, peripherals::PB15>,
        pb14: Peri<'d, peripherals::PB14>,
        pb12: Peri<'d, peripherals::PB12>,
    ) -> Self {
        let _ = (spi2, pb13, pb15, pb14, pb12);
        Self::f401()
    }

    #[cfg(feature = "launchpad-mini-mk3")]
    pub fn new(
        spi1: Peri<'d, peripherals::SPI1>,
        pa5: Peri<'d, peripherals::PA5>,
        pa7: Peri<'d, peripherals::PA7>,
        pa6: Peri<'d, peripherals::PA6>,
        pa2: Peri<'d, peripherals::PA2>,
    ) -> Self {
        let _ = (spi1, pa5, pa7, pa6, pa2);
        Self::f401()
    }

    #[cfg(feature = "launchpad-pro-mk3")]
    pub fn new(
        spi1: Peri<'d, peripherals::SPI1>,
        pa5: Peri<'d, peripherals::PA5>,
        pb5: Peri<'d, peripherals::PB5>,
        pb4: Peri<'d, peripherals::PB4>,
        pa15: Peri<'d, peripherals::PA15>,
    ) -> Self {
        let mut spi_cfg = SpiConfig::default();
        // Pro MK3 firmware 483 uses SPI1 at PCLK2 / 4 (CR1 = 0x034c)
        // for the same 03h reads. PCLK2 in CoreFW is 108 MHz.
        spi_cfg.frequency = Hertz(27_000_000);

        let spi = Spi::new_blocking(spi1, pa5, pb5, pb4, spi_cfg);
        let cs = Output::new(pa15, Level::High, Speed::VeryHigh);

        Self { _spi: spi, cs }
    }

    #[cfg(not(feature = "launchpad-pro-mk3"))]
    fn f401() -> Self {
        use stm32_metapac::{
            RCC,
            gpio::vals::Moder,
            spi::vals::{Br, Mstr},
        };
        const X: bool = cfg!(feature = "launchpad-x");
        const SCK: usize = if X { 13 } else { 5 };
        critical_section::with(|_| {
            if X {
                RCC.ahb1enr().modify(|w| w.set_gpioben(true));
                RCC.apb1enr().modify(|w| w.set_spi2en(true));
                RCC.apb1rstr().modify(|w| w.set_spi2rst(true));
                RCC.apb1rstr().modify(|w| w.set_spi2rst(false));
            } else {
                RCC.ahb1enr().modify(|w| w.set_gpioaen(true));
                RCC.apb2enr().modify(|w| w.set_spi1en(true));
                RCC.apb2rstr().modify(|w| w.set_spi1rst(true));
                RCC.apb2rstr().modify(|w| w.set_spi1rst(false));
            }

            // Deassert CS before changing modes. AF5 on the high three
            // pins of the respective AFR, SCK pulled down, MISO low speed.
            const MASK: u32 = (0x3f << (2 * SCK)) | (3 << (2 * CS));
            const OUTPUTS: u32 = MASK & !(3 << (2 * (SCK + 1)));
            PINS.bsrr().write(|w| w.set_bs(CS, true));
            PINS.afr(SCK / 8)
                .modify(|w| w.0 = (w.0 & 0x000f_ffff) | 0x5550_0000);
            PINS.otyper().modify(|w| w.0 &= !((7 << SCK) | (1 << CS)));
            PINS.pupdr()
                .modify(|w| w.0 = (w.0 & !MASK) | (2 << (2 * SCK)));
            PINS.ospeedr().modify(|w| w.0 = (w.0 & !MASK) | OUTPUTS);
            PINS.moder().modify(|w| {
                w.set_moder(CS, Moder::OUTPUT);
                w.0 = (w.0 & !(0x3f << (2 * SCK))) | (0x2a << (2 * SCK));
            });
        });
        // Mode 0, 8-bit full duplex, software NSS. APB1 at 42 MHz or
        // APB2 at 84 MHz both give the previous 10.5 MHz flash clock.
        PORT.cr2().write(|w| w.set_ssoe(true));
        PORT.cr1().write(|w| {
            w.set_mstr(Mstr::MASTER);
            w.set_ssm(true);
            w.set_ssi(true);
            w.set_br(if X { Br::DIV4 } else { Br::DIV8 });
            w.set_spe(true);
        });
        Self(core::marker::PhantomData)
    }

    fn select(&mut self, active: bool) {
        #[cfg(not(feature = "launchpad-pro-mk3"))]
        PINS.bsrr().write(|w| {
            if active {
                w.set_br(CS, true)
            } else {
                w.set_bs(CS, true)
            }
        });
        #[cfg(feature = "launchpad-pro-mk3")]
        self.cs
            .set_level(if active { Level::Low } else { Level::High });
    }

    #[inline(always)]
    fn wait(mask: u32, expected: u32) -> Result<()> {
        for _ in 0..10_000 {
            let status = PORT.sr().read().0;
            if status & 0x70 != 0 {
                return Err(Error::Io);
            }
            if status & mask == expected {
                return Ok(());
            }
        }
        Err(Error::Timeout)
    }

    #[inline(never)]
    fn byte(&mut self, value: u8) -> Result<u8> {
        Self::wait(2, 2)?;
        let dr = unsafe { PORT.as_ptr().cast::<u8>().add(12) };
        unsafe { dr.write_volatile(value) };
        Self::wait(1, 1)?;
        Ok(unsafe { dr.read_volatile() })
    }

    // RM0385 §32.5. Keep up to four frames in flight on the F745.
    // Even if an interrupt runs for the entire transfer the four-byte
    // receive FIFO can hold them all. The F401 has a single receive slot.
    #[cfg(feature = "launchpad-pro-mk3")]
    fn read_fifo(out: &mut [u8]) -> Result<()> {
        let dr = unsafe { PORT.as_ptr().cast::<u8>().add(12) };
        let count = out.len();
        for _ in 0..count.min(4) {
            Self::wait(2, 2)?;
            unsafe { dr.write_volatile(0) };
        }
        for (i, b) in out.iter_mut().enumerate() {
            Self::wait(1, 1)?;
            *b = unsafe { dr.read_volatile() };
            if i + 4 < count {
                Self::wait(2, 2)?;
                unsafe { dr.write_volatile(0) };
            }
        }
        Ok(())
    }

    #[inline(never)]
    pub(crate) fn transaction(
        &mut self,
        command: &[u8],
        data: &[u8],
        out: &mut [u8],
    ) -> Result<()> {
        self.select(true);
        let result = (|| {
            for &b in command.iter().chain(data) {
                self.byte(b)?;
            }
            #[cfg(feature = "launchpad-pro-mk3")]
            Self::read_fifo(out)?;
            #[cfg(not(feature = "launchpad-pro-mk3"))]
            for b in out {
                *b = self.byte(0)?;
            }
            Self::wait(0x80, 0)
        })();
        self.select(false);
        cortex_m::asm::delay(216);
        result
    }
}
