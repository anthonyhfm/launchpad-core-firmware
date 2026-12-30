// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

//! Pro MK3 User Guide §9.11. Live enables Print to Clip on the DAW port.
//! Firmware 483 exports one pattern per group, with at most 42 notes per
//! packet. Stream the chain instead of allocating an entire clip in RAM.
use super::{MidiPort, Player, Project, driver, player};

const NOTES: usize = 42;
const PAYLOAD: usize = 3 + NOTES * 6;
const HEADER: usize = 18;

pub(super) struct Printer {
    pub enabled: bool,
    pub held: bool,
    pub feedback: u16,
    pub track: usize,
    pattern: u8,
    last: u8,
    position: u8,
    step: u8,
    cursor: u8,
    tick: u32,
    id: u32,
    crc: u32,
    delay: u8,
}

// One beat is 500 Live units, independent of the current tempo. Preserve
// the reference Q14 rounding, including half-unit ties on triplet grids.
fn time(tick: u32, swing: u8) -> u64 {
    // At 1/4 with ping-pong and eight chained patterns a long final
    // gate can run past the end of the unsigned 32-bit Q14 range.
    let tick = u64::from(tick);
    const CLOCK: u64 = (500 << 14) / 24;
    let rem = tick % 12;
    let first = CLOCK * swing as u64 / 50;
    let last = CLOCK * (100 - swing) as u64 / 50;
    (tick - rem) * CLOCK + rem.min(6) * first + rem.saturating_sub(6) * last
}
fn put(out: &mut [u8], time: u64) {
    let mut value = (time + 8192) >> 14;
    for b in out.iter_mut().rev() {
        *b = (value & 127) as u8;
        value >>= 7;
    }
}
fn nibbles(out: &mut [u8], value: u32) {
    for (i, b) in out.iter_mut().enumerate() {
        *b = (value >> (28 - i * 4)) as u8 & 15;
    }
}
impl Printer {
    pub const NEW: Self = Self {
        enabled: false,
        held: false,
        feedback: 0,
        track: 0,
        pattern: 0,
        last: 0,
        position: 0,
        step: 0,
        cursor: 0,
        tick: 0,
        id: 0,
        crc: 0,
        delay: 0,
    };
    pub fn busy(&self) -> bool {
        self.feedback != 0 || self.delay != 0
    }
    pub fn start(&mut self, c: u8, t: usize) {
        *self = Self {
            enabled: true,
            held: self.held,
            track: t,
            feedback: 300,
            delay: 1,
            pattern: t as u8 * 8 + (c >> 4),
            last: t as u8 * 8 + (c & 7),
            crc: !0,
            ..Self::NEW
        };
        self.send(1, &[1]);
    }
    fn send(&mut self, kind: u8, data: &[u8]) {
        let mut frame = [0; HEADER + PAYLOAD + 1];
        frame[..8].copy_from_slice(&[0xf0, 0, 0x20, 0x29, 2, 0x0e, 3, kind]);
        nibbles(&mut frame[8..16], self.id);
        frame[16] = 4;
        frame[17] = self.track as u8;
        let end = HEADER + data.len();
        frame[HEADER..end].copy_from_slice(data);
        frame[end] = 0xf7;
        driver::send_midi(MidiPort::Daw, &frame[..=end]);
        self.id += 1;
        if kind == 2 {
            // 483's type-4 transfer covers one zero byte per payload
            // byte, including the group offsets and the final clip length.
            self.crc = crate::storage::update_crc(self.crc, &[0; PAYLOAD][..data.len()]);
        }
    }
    pub fn tick(&mut self, p: &Project, player: &mut Player) {
        self.feedback = self.feedback.saturating_sub(1);
        if self.delay == 0 {
            return;
        }
        self.delay -= 1;
        if self.delay != 0 {
            return;
        }
        while self.pattern <= self.last {
            let settings = p.patterns[self.pattern as usize];
            let rate = player::RATES[settings[2] as usize];
            let mut data = [0u8; PAYLOAD];
            let mut len = 3;
            let mut base = time(
                self.tick + player::micro_tick(rate, self.cursor / 8) as u32,
                p.swing,
            );
            put(&mut data[..3], base);
            while self.position < player::steps(settings) {
                if self.cursor == 0 {
                    self.step = player::step_at(
                        settings,
                        if settings[3] == 3 {
                            player.random()
                        } else {
                            self.position
                        },
                    );
                }
                let notes = p.notes(self.pattern, self.step);
                // Walk in attack order even when notes were entered out
                // of order. A full frame may end in the middle of a chord.
                while self.cursor < 48 {
                    let micro = self.cursor / 8;
                    let voice = self.cursor % 8;
                    let Some(&[_, s, code, v, gate, fx]) = notes.get(voice as usize) else {
                        self.cursor = (micro + 1) * 8;
                        continue;
                    };
                    if s >> 5 == micro {
                        let tick = self.tick + player::micro_tick(rate, micro) as u32;
                        let start = time(tick, p.swing);
                        // Relative timestamps have two seven-bit digits.
                        // A sparse 1/4 ping-pong pattern can exceed 16383
                        // units. 483 emits a status byte in this case.
                        // Use the next absolute offset before that happens.
                        if len == PAYLOAD || (start - base + 8192) >> 14 >= 16384 {
                            if len > 3 {
                                self.send(2, &data[..len]);
                                self.delay = 5;
                                return;
                            }
                            base = start;
                            put(&mut data[..3], base);
                        }
                        let n = player.variation(p, self.track, code, fx);
                        if n != super::NONE {
                            let end = time(tick + player::gate_ticks(rate, gate) as u32, p.swing);
                            put(&mut data[len..len + 2], start - base);
                            put(&mut data[len + 2..len + 4], end - start);
                            data[len + 4] = n;
                            data[len + 5] = v;
                            len += 6;
                        }
                    }
                    self.cursor += 1;
                }
                self.cursor = 0;
                self.tick += rate as u32;
                self.position += 1;
            }
            self.position = 0;
            self.pattern += 1;
            if len > 3 {
                self.send(2, &data[..len]);
                self.delay = 5;
                return;
            }
        }
        let mut duration = [0; 3];
        put(&mut duration, time(self.tick, p.swing));
        self.send(2, &duration);
        let mut end = [0; 8];
        nibbles(&mut end, !self.crc);
        self.send(3, &end);
    }
}
