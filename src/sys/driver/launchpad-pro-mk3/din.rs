// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

//! Pro MK3 hardware MIDI. In the 483 trace UART4 drives OUT 1 on PA0
//! and receives IN on PC11. UART7 mirrors OUT 1 on PE8. Both transmitters
//! use inverted TX, unlike the independent UART5 link to the M0.
use super::driver::common::din::{self, Output};
use embassy_stm32::{
    Peri,
    gpio::Pull,
    interrupt::{self, InterruptExt},
    peripherals,
    usart::{Config, Uart, UartTx},
};
use stm32_metapac as pac;

static SECOND: Output = Output::new();
pub fn init(
    port: Peri<'static, peripherals::UART4>,
    rx: Peri<'static, peripherals::PC11>,
    tx: Peri<'static, peripherals::PA0>,
    other: Peri<'static, peripherals::UART7>,
    tx2: Peri<'static, peripherals::PE8>,
) {
    let mut config = Config::default();
    config.baudrate = 31_250;
    config.rx_pull = Pull::Up;
    config.invert_tx = true;
    // Keep ownership of the pins for the lifetime of the two ISRs.
    core::mem::forget(Uart::new_blocking(port, rx, tx, config).unwrap());
    core::mem::forget(UartTx::new_blocking(other, tx2, config).unwrap());
    pac::UART4.cr1().modify(|w| w.set_rxneie(true));
    for irq in [interrupt::UART4, interrupt::UART7] {
        irq.set_priority(interrupt::Priority::P2);
        irq.unpend();
        unsafe {
            irq.enable();
        }
    }
}
pub fn send(data: &[u8]) {
    din::OUT.send(data);
    SECOND.send(data);
    pac::UART4.cr1().modify(|w| w.set_txeie(true));
    pac::UART7.cr1().modify(|w| w.set_txeie(true));
}
fn transmit(port: pac::usart::Usart, tx: &Output) {
    if port.isr().read().txe() {
        if let Some(byte) = tx.next() {
            port.tdr().write(|w| w.set_dr(byte as u16));
        } else {
            port.cr1().modify(|w| w.set_txeie(false));
        }
    }
}
#[cortex_m_rt::interrupt]
fn UART4() {
    let port = pac::UART4;
    let sr = port.isr().read();
    let errors = sr.0 & 15;
    if sr.rxne() || errors != 0 {
        let byte = port.rdr().read().dr() as u8;
        if errors != 0 {
            port.icr().write(|w| w.0 = errors);
        }
        din::receive((errors == 0).then_some(byte));
    }
    transmit(port, &din::OUT);
}
#[cortex_m_rt::interrupt]
fn UART7() {
    transmit(pac::UART7, &SECOND);
}
