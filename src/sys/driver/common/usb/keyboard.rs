// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

use super::queues::Ring;

pub const INTERFACE: u8 = 2;
pub const ENDPOINT: usize = 2;
pub type Report = [u8; 8];

// Report-only keyboard. One modifier bitmap, a reserved byte and six
// keyboard usages. No output report or host-controlled lock LEDs.
#[rustfmt::skip]
pub const REPORT_DESCRIPTOR: &[u8] = &[
    0x05, 0x01, 0x09, 0x06, 0xa1, 0x01, // Generic Desktop, Keyboard, Application
    0x05, 0x07, 0x19, 0xe0, 0x29, 0xe7, // Keyboard modifiers
    0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02,
    0x75, 0x08, 0x95, 0x01, 0x81, 0x01, // Reserved
    0x19, 0x00, 0x2a, 0xdf, 0x00, 0x26, 0xdf, 0x00,
    0x95, 0x06, 0x81, 0x00, 0xc0,       // Six-key array
];

#[rustfmt::skip]
pub const DESCRIPTORS: &[u8] = &[
    9, 4, INTERFACE, 0, 1, 3, 0, 0, 0,
    9, 0x21, 0x11, 0x01, 0, 1, 0x22, REPORT_DESCRIPTOR.len() as u8, 0,
    7, 5, 0x80 | ENDPOINT as u8, 3, 8, 0, 1,
];

#[derive(Clone, Copy)]
struct Key {
    pad: u8,
    usage: u8,
    modifiers: u8,
}

pub struct Keyboard {
    held: [Key; 6],
    // Each bit names a held slot. Pad zero is a valid physical input.
    active: u8,
    pub report: Report,
    // Preserve both edges of short taps between host polls.
    pending: Ring<Report, 5>,
    pub idle: u8,
    elapsed: u16,
}

impl Keyboard {
    pub const fn new() -> Self {
        Self {
            held: [Key {
                pad: 0,
                usage: 0,
                modifiers: 0,
            }; 6],
            active: 0,
            report: [0; 8],
            pending: Ring::new([0; 8]),
            idle: 0,
            elapsed: 0,
        }
    }

    pub fn reset(&mut self) {
        self.active = 0;
        self.report = [0; 8];
        self.pending.clear();
        self.set_idle(0);
    }

    pub fn set_idle(&mut self, rate: u8) {
        self.idle = rate;
        self.elapsed = 0;
    }

    pub fn key(&mut self, pad: u8, usage: u8, modifiers: u8, down: bool) {
        let mut active = self.active;
        while active != 0 {
            let i = active.trailing_zeros() as usize;
            if self.held[i].pad == pad {
                if !down {
                    self.active &= !(1 << i);
                    self.update();
                }
                return;
            }
            active &= active - 1;
        }
        let i = (!self.active).trailing_zeros() as usize;
        if down && i < self.held.len() {
            self.held[i] = Key {
                pad,
                usage,
                modifiers,
            };
            self.active |= 1 << i;
            self.update();
        }
    }

    #[inline(never)]
    fn update(&mut self) {
        // Recompute shared keys and modifiers when either pad is released.
        let mut report = [0; 8];
        let mut pos = 2;
        let mut active = self.active;
        while active != 0 {
            let key = self.held[active.trailing_zeros() as usize];
            active &= active - 1;
            report[0] |= key.modifiers;
            if (0xe0..=0xe7).contains(&key.usage) {
                report[0] |= 1 << (key.usage - 0xe0);
            } else if key.usage != 0 && !report[2..pos].contains(&key.usage) {
                report[pos] = key.usage;
                pos += 1;
            }
        }
        if report != self.report {
            self.report = report;
            if !self.pending.push(report) {
                // A stalled host must always catch up to the latest state,
                // especially a release. Drop obsolete intermediate edges.
                self.pending.clear();
                self.pending.push(report);
            }
        }
    }

    pub fn release_all(&mut self) {
        if self.active != 0 || !self.pending.is_empty() {
            self.send_release();
        }
    }

    pub fn send_release(&mut self) {
        self.active = 0;
        self.report = [0; 8];
        self.pending.clear();
        self.pending.push(self.report);
    }

    // One tick per millisecond. HID idle rates are in units of 4 ms.
    pub fn tick(&mut self, ready: bool) -> Option<Report> {
        self.elapsed = self.elapsed.saturating_add(1);
        if !ready {
            return None;
        }
        let report = if let Some(next) = self.pending.pop() {
            next
        } else if self.idle != 0 && self.elapsed >= u16::from(self.idle) * 4 {
            self.report
        } else {
            return None;
        };
        self.elapsed = 0;
        Some(report)
    }
}
