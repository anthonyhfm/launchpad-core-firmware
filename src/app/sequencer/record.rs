// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

//! Live overdub, measured in 483 around 0x08060afe and 0x0806128c.
//! A take reserves its voice on attack. It becomes part of the pattern
//! once its key has been released and the step's recording window closes.
use super::{NONE, Player, Project, player, project::Event};

// Eight new voices can be reserved while a previous chord is still down.
// The F103 boards have a smaller keyboard buffer and 20 KiB total RAM.
const CAPACITY: usize = if cfg!(feature = "components") {
    136
} else {
    16
};

#[derive(Clone, Copy)]
struct Take {
    start: u32,
    // Velocity zero means the entry is free. Gate zero means still held.
    event: Event,
    pitch: u8,
    // Position in this step's eight-entry attack ring, or zero for a
    // sustained note which started in an earlier recording window.
    position: u8,
}
impl Take {
    const EMPTY: Self = Self {
        start: 0,
        event: [0; 6],
        pitch: 0,
        position: 0,
    };
}

pub(super) struct Recorder {
    takes: [Take; CAPACITY],
    deadline: u32,
    reserved: u8,
    next: u8,
}
impl Recorder {
    pub const NEW: Self = Self {
        takes: [Take::EMPTY; CAPACITY],
        deadline: 0,
        reserved: 0,
        next: 0,
    };

    pub fn attack(
        &mut self,
        p: &Project,
        player: &Player,
        t: usize,
        free: bool,
        pitch: u8,
        v: u8,
    ) -> bool {
        let (pattern, step, micro, start, deadline) = player.record_position(p, t, free);
        self.deadline = deadline;
        let code = p.relative(t, pitch);
        let sub = step | micro << 5;
        let mut occupied = self.reserved;
        let mut same = NONE;
        for &[id, s, n, ..] in p.notes(pattern, step) {
            occupied |= 1 << (id >> 5);
            if n == code && s == sub {
                same = id >> 5;
            }
        }
        if occupied == 255 {
            occupied = self.reserved;
        }
        let mut voice = occupied.trailing_ones() as u8;
        let mut entry = None;
        let mut displaced = None;
        let position = self.next + 1;
        for take in &mut self.takes {
            if take.position == 0 {
                if take.event[3] == 0 && entry.is_none() {
                    entry = Some(take);
                }
            } else if take.event[1] == sub && take.event[2] == code {
                take.event[3] = v;
                take.event[4] = 0;
                return true;
            } else if take.position == position {
                // A ninth new attack steals the first one, even if its key
                // is still held. Its eventual release will have no effect.
                voice = take.event[0] >> 5;
                entry = Some(take);
            } else if take.event[0] >> 5 == same {
                displaced = Some(take);
            }
        }
        let Some(entry) = entry else {
            return false;
        };
        if same != NONE {
            // Reserve matching voices for overdubs. Move an earlier attack
            // out of that voice if the step had no free positions.
            if let Some(other) = displaced {
                other.event[0] = pattern | voice << 5;
                self.reserved |= 1 << voice;
            }
            voice = same;
        }
        self.reserved |= 1 << voice;
        self.next = position & 7;
        *entry = Take {
            start,
            pitch,
            position,
            event: [pattern | voice << 5, sub, code, v, 0, 7],
        };
        true
    }

    pub fn due(&self, player: &Player) -> bool {
        self.reserved != 0 && player.elapsed().wrapping_sub(self.deadline) as i32 >= 0
    }

    // A Note Off timestamps just its key. A window boundary commits
    // released keys, reserving held ones for a later Note Off. Transport
    // Stop / disarm closes the entire take at the quantized position.
    pub fn finish(&mut self, p: &mut Project, n: u8, end: u32, boundary: bool) -> bool {
        let mut ok = true;
        for take in &mut self.takes {
            if take.event[3] == 0 {
                continue;
            }
            if n != NONE && take.pitch != n {
                continue;
            }
            if !boundary && take.event[4] == 0 {
                let rate = if cfg!(feature = "launchpad-pro-mk3") {
                    player::RATES[p.patterns[(take.event[0] & 31) as usize][2] as usize]
                } else {
                    6
                };
                let length = end.wrapping_sub(take.start) as i32;
                take.event[4] = (length.clamp(0, 768) * 6 / rate as i32).clamp(1, 192) as u8;
            }
            if n == NONE {
                take.position = 0;
            }
            if take.position == 0 && take.event[4] != 0 {
                ok &= p.record(take.event);
                take.event[3] = 0;
            }
        }
        if n == NONE {
            self.reserved = 0;
            self.next = 0;
        }
        ok
    }
}
