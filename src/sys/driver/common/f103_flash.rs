// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use super::grid::Grid;
use crate::storage::{Error, Result};
use embassy_stm32::{Peri, peripherals};
use stm32_metapac::FLASH;

#[cfg(feature = "launchpad-pro")]
pub(crate) const START: u32 = 0x0801_bc00;
#[cfg(feature = "launchpad-mk2")]
pub(crate) const START: u32 = 0x0801_0000;
#[cfg(feature = "launchpad-mk2")]
pub(crate) const END: u32 = 0x0802_0000;
#[cfg(feature = "launchpad-pro")]
pub(crate) const END: u32 = START + 16 * 1024;
pub(crate) const PAGE: u32 = 1024;

pub(crate) struct Flash {
    _flash: Peri<'static, peripherals::FLASH>,
}

impl Flash {
    pub fn new(flash: Peri<'static, peripherals::FLASH>) -> Self {
        Self { _flash: flash }
    }

    pub fn probe(&self) -> Result<()> {
        if unsafe { (0x1fff_f7e0 as *const u16).read_volatile() } != 128 {
            return Err(Error::WrongChip);
        }
        Ok(())
    }

    pub fn bytes(&self) -> &[u8] {
        unsafe { core::slice::from_raw_parts(START as *const u8, (END - START) as usize) }
    }

    pub fn erase_page(&mut self, offset: u32) -> Result<()> {
        if offset % PAGE != 0 || offset >= END - START {
            return Err(Error::Bounds);
        }
        let erased = || {
            let page = (START + offset) as *const u32;
            (0..PAGE / 4).all(|i| unsafe { page.add(i as usize).read_volatile() } == u32::MAX)
        };
        if erased() {
            return Ok(());
        }
        unlock()?;
        let result = cortex_m::interrupt::free(|_| {
            Grid::blank_assert();
            FLASH.cr().write(|w| w.set_per(true));
            FLASH.ar().write(|w| w.set_far(START + offset));
            FLASH.cr().modify(|w| w.set_strt(true));
            let _ = FLASH.cr().read();
            wait()
        });
        lock();
        result?;
        if !erased() {
            return Err(Error::Io);
        }
        Ok(())
    }

    #[inline(never)]
    pub fn program(&mut self, offset: u32, data: &[u8]) -> Result<()> {
        if offset & 1 != 0
            || data.len() & 1 != 0
            || offset >= END - START
            || data.len() > (END - START - offset) as usize
        {
            return Err(Error::Bounds);
        }
        unlock()?;
        FLASH.cr().write(|w| w.set_pg(true));
        let mut addr = (START + offset) as *mut u16;
        let result = data.as_chunks::<2>().0.iter().try_for_each(|&pair| {
            let value = u16::from_le_bytes(pair);
            if value != 0xffff {
                cortex_m::interrupt::free(|_| {
                    Grid::blank_assert();
                    unsafe { addr.write_volatile(value) };
                    cortex_m::asm::dsb();
                    wait()
                })?;
            }
            if unsafe { addr.read_volatile() } != value {
                return Err(Error::Io);
            }
            addr = addr.wrapping_add(1);
            Ok(())
        });
        lock();
        result
    }
}

fn unlock() -> Result<()> {
    if FLASH.sr().read().bsy() {
        return Err(Error::Busy);
    }
    FLASH.sr().write(|w| {
        w.set_eop(true);
        w.set_pgerr(true);
        w.set_wrprterr(true);
    });
    if FLASH.cr().read().lock() {
        FLASH.keyr().write_value(0x4567_0123);
        FLASH.keyr().write_value(0xcdef_89ab);
    }
    if FLASH.cr().read().lock() {
        return Err(Error::Io);
    }
    Ok(())
}

fn lock() {
    FLASH.cr().write(|w| w.set_lock(true));
}

#[inline(never)]
fn wait() -> Result<()> {
    for _ in 0..1_000_000 {
        let status = FLASH.sr().read();
        if !status.bsy() {
            if status.wrprterr() || status.pgerr() || !status.eop() {
                return Err(Error::Io);
            }
            FLASH.sr().write(|w| w.set_eop(true));
            return Ok(());
        }
    }
    Err(Error::Timeout)
}
