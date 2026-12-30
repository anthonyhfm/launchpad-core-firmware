// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

//! Digital keys are scanned separately from the pressure sensors.
//! The 483 checks a contact again on scan four, releases it on the
//! first open sample and waits four scans before rearming (0x08024a90).

use super::map::BUTTON_REMAP;

pub(super) const COUNT: usize = 42;
// Top, left, right, mixers, Track Select, Shift, Setup. If several
// switches close together the ordering matters for modifier chords.
const PADS: [u8; COUNT] = [
    91, 92, 93, 94, 95, 96, 97, 98, 80, 70, 60, 50, 40, 30, 20, 10, 89, 79, 69, 59, 49, 39, 29, 19,
    1, 2, 3, 4, 5, 6, 7, 8, 101, 102, 103, 104, 105, 106, 107, 108, 90, 0,
];
pub(super) const ORDER: [usize; COUNT] = {
    let mut order = [0; COUNT];
    let mut j = 0;
    while j < COUNT {
        let mut i = 64;
        while BUTTON_REMAP[i] != PADS[j] || (BUTTON_REMAP[i] == 0 && i != 78) {
            i += 1;
        }
        order[j] = i - 64;
        j += 1;
    }
    order
};

#[derive(Clone, Copy)]
enum Contact {
    Idle,
    Check(u8),
    Rearm(u8),
}

pub(super) struct Buttons {
    prev: u16,
    contacts: [Contact; COUNT],
}

impl Buttons {
    pub(super) const NEW: Self = Self {
        prev: 0,
        contacts: [Contact::Idle; COUNT],
    };

    pub(super) fn due(&mut self, now: u16) -> bool {
        // Five milliseconds on the 32768 Hz timer. Keep phase despite
        // variable M0 poll latency and skip missed scans after a flash erase.
        const PERIOD: u16 = 164;
        let delta = now.wrapping_sub(self.prev);
        if delta < PERIOD {
            return false;
        }
        self.prev = if delta >= 2 * PERIOD {
            now
        } else {
            self.prev.wrapping_add(PERIOD)
        };
        true
    }

    pub(super) fn sample(&mut self, index: usize, held: bool, down: bool) -> bool {
        let state = &mut self.contacts[index];
        if held {
            if !down {
                *state = Contact::Rearm(4);
            }
            return down;
        }
        *state = match *state {
            Contact::Idle if down => Contact::Check(3),
            Contact::Check(1) => {
                *state = Contact::Idle;
                return down;
            }
            Contact::Check(n) => Contact::Check(n - 1),
            Contact::Rearm(1) | Contact::Idle => Contact::Idle,
            Contact::Rearm(n) => Contact::Rearm(n - 1),
        };
        false
    }
}
