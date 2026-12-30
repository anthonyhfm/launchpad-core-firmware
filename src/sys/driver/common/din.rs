// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

//! Physical sequencer ports. Only short messages enter these queues.
//! A byte at 31.25 kbit/s takes 320 µs. IRQs shift bytes independently of
//! the one-millisecond surface loop, without borrowing the application.

use core::cell::RefCell;
use critical_section::Mutex;

mod queue;
use queue::{Rx, Tx};

pub struct Output(Mutex<RefCell<Tx>>);
impl Output {
    pub const fn new() -> Self {
        Self(Mutex::new(RefCell::new(Tx::NEW)))
    }
    pub fn send(&self, data: &[u8]) {
        critical_section::with(|cs| self.0.borrow(cs).borrow_mut().send(data));
    }
    pub fn next(&self) -> Option<u8> {
        critical_section::with(|cs| self.0.borrow(cs).borrow_mut().next())
    }
}
pub static OUT: Output = Output::new();
static IN: Mutex<RefCell<Rx>> = Mutex::new(RefCell::new(Rx::NEW));
pub fn receive(value: Option<u8>) {
    critical_section::with(|cs| {
        let mut rx = IN.borrow(cs).borrow_mut();
        if let Some(byte) = value {
            rx.ingest(byte);
        } else {
            rx.reset();
        }
    });
}
pub fn read() -> Option<crate::app::MidiEvent> {
    let [status, data1, data2] = critical_section::with(|cs| IN.borrow(cs).borrow_mut().read())?;
    Some(crate::app::MidiEvent {
        port: crate::sys::midi::MidiPort::Din,
        status,
        data1,
        data2,
    })
}
