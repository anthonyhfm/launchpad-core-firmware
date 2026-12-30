// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

//! Standalone output shared by the Pro MK3 Live pages. The sequencer can
//! keep playing while Note, Chord or a Custom Mode owns the surface.
use super::MidiPort;
use crate::driver;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

// Each source already accounts for overlapping voices within its own engine.
// Keep one bit per channel and source here. The surface and player call this
// synchronously from the app loop, the UART interrupt only reads the TX FIFO.
static HELD: [AtomicU32; 128] = [const { AtomicU32::new(0) }; 128];

fn output(data: &[u8]) {
    driver::send_midi(MidiPort::Midi, data);
    if data[0] != 0xf0 {
        driver::send_midi(MidiPort::Din, data);
    }
}

fn send(data: &[u8], shift: u8) {
    if let [status @ 0x80..=0x9f, key @ 0..=127, velocity] = *data {
        let held = &HELD[key as usize];
        let channel = status & 15;
        let source = 1u32 << (channel + shift);
        let other = source.rotate_left(16);
        if status >= 0x90 && velocity != 0 {
            if held.fetch_or(source, Relaxed) & other != 0 {
                output(&[0x80 | channel, key, 0]);
            }
        } else if held.fetch_and(!source, Relaxed) & other != 0 {
            return;
        }
    }
    output(data);
}

pub(super) fn sequence(data: &[u8]) {
    send(data, 0);
}

pub(super) fn instrument(data: &[u8]) {
    send(data, 16);
}
