// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister
// Copyright (C) 2026 ZephyrCodesStuff

use crate::storage::{Error, Result};
use embassy_stm32::Peri;
use embassy_stm32::gpio::{Level, Output, Speed};
use embassy_stm32::mode::Blocking;
use embassy_stm32::peripherals;
use embassy_stm32::spi::mode::Master;
use embassy_stm32::spi::{Config as SpiConfig, Spi};
use embassy_stm32::time::Hertz;
#[cfg(not(feature = "launchpad-x"))]
use stm32_metapac::SPI1 as PORT;
#[cfg(feature = "launchpad-x")]
use stm32_metapac::SPI2 as PORT;

pub(crate) struct ExtFlash<'d> {
    _spi: Spi<'d, Blocking, Master>,
    cs: Output<'d>,
}

impl<'d> ExtFlash<'d> {
    #[cfg(feature = "launchpad-x")]
    pub fn new(
        spi2: Peri<'d, peripherals::SPI2>,
        pb13: Peri<'d, peripherals::PB13>,
        pb15: Peri<'d, peripherals::PB15>,
        pb14: Peri<'d, peripherals::PB14>,
        pb12: Peri<'d, peripherals::PB12>,
    ) -> Self {
        let mut spi_cfg = SpiConfig::default();
        spi_cfg.frequency = Hertz(10_500_000);

        let spi = Spi::new_blocking(spi2, pb13, pb15, pb14, spi_cfg);
        let cs = Output::new(pb12, Level::High, Speed::VeryHigh);

        Self { _spi: spi, cs }
    }

    #[cfg(feature = "launchpad-mini-mk3")]
    pub fn new(
        spi1: Peri<'d, peripherals::SPI1>,
        pa5: Peri<'d, peripherals::PA5>,
        pa7: Peri<'d, peripherals::PA7>,
        pa6: Peri<'d, peripherals::PA6>,
        pa2: Peri<'d, peripherals::PA2>,
    ) -> Self {
        let mut spi_cfg = SpiConfig::default();
        spi_cfg.frequency = Hertz(10_500_000);

        let spi = Spi::new_blocking(spi1, pa5, pa7, pa6, spi_cfg);
        let cs = Output::new(pa2, Level::High, Speed::VeryHigh);

        Self { _spi: spi, cs }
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
        spi_cfg.frequency = Hertz(10_500_000);

        let spi = Spi::new_blocking(spi1, pa5, pb5, pb4, spi_cfg);
        let cs = Output::new(pa15, Level::High, Speed::VeryHigh);

        Self { _spi: spi, cs }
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

    #[inline(never)]
    pub(crate) fn transaction(
        &mut self,
        command: &[u8],
        data: &[u8],
        out: &mut [u8],
    ) -> Result<()> {
        self.cs.set_low();
        let result = (|| {
            for &b in command.iter().chain(data) {
                self.byte(b)?;
            }
            for b in out {
                *b = self.byte(0)?;
            }
            Self::wait(0x80, 0)
        })();
        self.cs.set_high();
        cortex_m::asm::delay(216);
        result
    }
}
