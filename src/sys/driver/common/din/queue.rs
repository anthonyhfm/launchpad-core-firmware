// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

//! Bounded MIDI buffers shared by the two Pro sequencer drivers.
type Packet = [u8; 3];

struct Ring<T, const N: usize> {
    entries: [T; N],
    head: u8,
    len: u8,
}

impl<T: Copy, const N: usize> Ring<T, N> {
    const fn new(value: T) -> Self {
        assert!(N > 0 && N <= 255);
        Self {
            entries: [value; N],
            head: 0,
            len: 0,
        }
    }
    fn push(&mut self, value: T) -> bool {
        if self.len as usize == N {
            return false;
        }
        self.entries[(self.head as usize + self.len as usize) % N] = value;
        self.len += 1;
        true
    }
    fn pop(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        let value = self.entries[self.head as usize];
        self.head = (self.head + 1) % (N as u8);
        self.len -= 1;
        Some(value)
    }
}

pub(super) struct Rx {
    queue: Ring<Packet, 8>,
    status: u8,
    key: u8,
    lost: bool,
}
impl Rx {
    pub(super) const NEW: Self = Self {
        queue: Ring::new([0; 3]),
        status: 0,
        key: 0xff,
        lost: false,
    };
    pub(super) fn reset(&mut self) {
        self.status = 0;
        self.key = 0xff;
        self.lost = true;
    }
    pub(super) fn ingest(&mut self, byte: u8) {
        // Preserve the boundary between the interrupted input and the
        // next complete message. The main loop drains this every millisecond.
        if self.lost {
            return;
        }
        let event = match byte {
            // Real-time bytes can occur anywhere, even between a key
            // and its velocity, and never cancel running status.
            0xf8 | 0xfa | 0xfb | 0xfc => [byte, 0, 0],
            0xf8..=0xff => return,
            0x80..=0xf7 => {
                self.status = byte;
                self.key = 0xff;
                return;
            }
            _ if !matches!(self.status, 0x80..=0x9f) => return,
            _ if self.key == 0xff => {
                self.key = byte;
                return;
            }
            _ => [self.status, core::mem::replace(&mut self.key, 0xff), byte],
        };
        if !self.queue.push(event) {
            self.reset();
        }
    }
    pub(super) fn read(&mut self) -> Option<Packet> {
        if let Some(p) = self.queue.pop() {
            return Some(p);
        }
        // A dropped input may have been a release. Clear monitored notes
        // once all complete messages preceding the overrun have reached the app.
        core::mem::take(&mut self.lost).then_some([0xff, 0, 0])
    }
}

// Enough for simultaneous releases and attacks on four tracks. A dense
// sustained pattern can exceed the physical cable bandwidth on either Pro.
const DEPTH: usize = if cfg!(feature = "launchpad-pro-mk3") {
    144
} else {
    66
};
pub(super) struct Tx {
    queue: Ring<Packet, DEPTH>,
    realtime: Ring<u8, 8>,
    position: u8,
    release: u16,
}
impl Tx {
    pub(super) const NEW: Self = Self {
        queue: Ring::new([0; 3]),
        realtime: Ring::new(0),
        position: 0,
        release: 0,
    };
    pub(super) fn send(&mut self, data: &[u8]) {
        match *data {
            [s @ (0xf8 | 0xfa | 0xfb | 0xfc)] => {
                if !self.realtime.push(s) && s != 0xf8 {
                    self.realtime.pop();
                    self.realtime.push(s);
                }
            }
            // The Pro MK3 surface also sends Custom controls, program
            // changes and aftertouch. Leave space for a full chord change.
            #[cfg(feature = "launchpad-pro-mk3")]
            [s @ (0xa0..=0xbf | 0xe0..=0xef), a, b] if (self.queue.len as usize) < DEPTH - 64 => {
                self.queue.push([s, a, b]);
            }
            #[cfg(feature = "launchpad-pro-mk3")]
            [s @ 0xc0..=0xdf, a] if (self.queue.len as usize) < DEPTH - 64 => {
                self.queue.push([s, a, 0]);
            }
            [s @ 0x80..=0x9f, n, v] => {
                // Drop only whole messages. If a release cannot fit,
                // drain the intact burst and silence its affected channel.
                if self.release == 0 && self.queue.push([s, n, v]) {
                    return;
                }
                if s < 0x90 || v == 0 {
                    self.release |= 1 << (s & 15);
                }
            }
            _ => {}
        }
    }
    pub(super) fn next(&mut self) -> Option<u8> {
        if let Some(byte) = self.realtime.pop() {
            return Some(byte);
        }
        if self.queue.len == 0 {
            if self.release == 0 {
                return None;
            }
            let ch = self.release.trailing_zeros() as u8;
            self.release &= self.release - 1;
            self.queue.push([0xb0 | ch, 123, 0]);
        }
        let msg = &self.queue.entries[self.queue.head as usize];
        let byte = msg[self.position as usize];
        self.position += 1;
        let short = cfg!(feature = "launchpad-pro-mk3") && matches!(msg[0], 0xc0..=0xdf);
        if self.position == if short { 2 } else { 3 } {
            self.position = 0;
            self.queue.pop();
        }
        Some(byte)
    }
}
