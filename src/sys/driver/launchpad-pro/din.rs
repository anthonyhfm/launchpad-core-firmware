// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister
//! The original Pro uses USART3 on PB10 and PB11. The grid already sets
//! their pin modes. A byte interrupt avoids reserving DMA buffers or tasks
//! in the 20 KiB RAM shared with native apps.
use crate::sys::driver::common::din;
use embassy_stm32::{
    Peri,
    interrupt::{self, InterruptExt},
    peripherals,
};
use stm32_metapac as pac;

pub fn init(
    _port: Peri<'static, peripherals::USART3>,
    _rx: Peri<'static, peripherals::PB11>,
    _tx: Peri<'static, peripherals::PB10>,
) {
    pac::RCC.apb1enr().modify(|w| w.set_usart3en(true));
    let uart = pac::USART3;
    uart.cr1().write(|w| w.set_ue(false));
    uart.cr2().write(|_| {});
    uart.cr3().write(|_| {});
    uart.brr()
        .write(|w| w.set_brr(36_000_000u32.div_ceil(31_250) as u16));
    uart.cr1().write(|w| {
        w.set_ue(true);
        w.set_te(true);
        w.set_re(true);
        w.set_rxneie(true);
    });
    let irq = interrupt::USART3;
    // The scan's BASEPRI critical section must mask this IRQ.
    irq.set_priority(interrupt::Priority::P2);
    irq.unpend();
    unsafe {
        irq.enable();
    }
}
pub fn send(data: &[u8]) {
    din::OUT.send(data);
    pac::USART3.cr1().modify(|w| w.set_txeie(true));
}
#[cortex_m_rt::interrupt]
fn USART3() {
    let port = pac::USART3;
    let sr = port.sr().read();
    if sr.rxne() || sr.0 & 15 != 0 {
        // On F1 a read of SR followed by DR clears errors and RXNE.
        let byte = port.dr().read().dr() as u8;
        din::receive((sr.0 & 15 == 0).then_some(byte));
    }
    if sr.txe() {
        if let Some(byte) = din::OUT.next() {
            port.dr().write(|w| w.set_dr(byte as u16));
        } else {
            port.cr1().modify(|w| w.set_txeie(false));
        }
    }
}
