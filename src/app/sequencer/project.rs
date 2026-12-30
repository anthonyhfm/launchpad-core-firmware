// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

// Sparse CoreFW project format. All fields are bytes, independent of CPU ABI.
// Only the occupied prefix of the sorted event pool goes to coreFS.
use crate::storage::{self, Error, Result};

pub const CAPACITY: usize = if cfg!(feature = "launchpad-pro-mk3") {
    8192
} else if cfg!(feature = "components") {
    1024
} else {
    128
};
pub const NONE: u8 = 255;
pub const DEFAULT_PATTERN: [u8; 4] = [0, 31, 4, 0]; // first, last, rate, direction

// Pattern | voice << 5, step | microstep << 5, relative pitch + 12, velocity, gate
// in microsteps, probability | mutation << 3. Mask the step when sorting.
pub type Event = [u8; 6];
pub const EMPTY: Event = [0, 0, 0, 96, 6, 7];

// Response to all twelve chromatic pitches for each scale in 483. Ties
// are scale-specific (C# rounds up in C minor but down in C blues).
// Pack two pitches per byte at compile time for the 80 KiB targets.
const QUANTIZE: [[u8; 6]; 16] = {
    let offsets = [
        [0, 2, 2, 3, 3, 5, 5, 7, 8, 8, 10, 10],
        [0, 2, 2, 4, 4, 5, 5, 7, 9, 9, 11, 11],
        [0, 2, 2, 3, 3, 5, 5, 7, 9, 9, 10, 10],
        [0, 1, 1, 3, 3, 5, 5, 7, 8, 8, 10, 10],
        [0, 2, 2, 4, 4, 5, 5, 7, 9, 9, 10, 10],
        [0, 2, 2, 3, 3, 5, 5, 7, 9, 9, 11, 11],
        [0, 2, 2, 3, 3, 5, 5, 7, 8, 8, 11, 11],
        [0, 0, 3, 3, 4, 5, 5, 7, 9, 9, 10, 10],
        [0, 0, 3, 3, 3, 5, 6, 7, 7, 10, 10, 10],
        [0, 0, 3, 3, 3, 5, 5, 7, 7, 10, 10, 10],
        [0, 2, 2, 3, 3, 6, 6, 7, 8, 8, 11, 11],
        [0, 2, 2, 3, 3, 6, 6, 7, 9, 9, 10, 10],
        [0, 1, 1, 4, 4, 6, 6, 7, 9, 9, 11, 11],
        [0, 1, 1, 3, 3, 6, 6, 7, 8, 8, 11, 11],
        [0, 2, 2, 4, 4, 6, 6, 8, 8, 8, 10, 10],
        [0, 2, 2, 3, 3, 7, 7, 7, 8, 8, 12, 12],
    ];
    let mut dst = [[0; 6]; 16];
    let mut i = 0;
    while i < 96 {
        let v = offsets[i / 6];
        dst[i / 6][i % 6] = v[i % 6 * 2] | v[i % 6 * 2 + 1] << 4;
        i += 1;
    }
    dst
};

// Keep the large event pool after the frequently accessed fields. This
// keeps offsets encodable by Thumb instructions even on the large targets.
#[repr(C)]
#[cfg_attr(feature = "launchpad-pro-mk3", derive(Clone))]
pub struct Project {
    pub color: u8,
    pub bpm: u8,
    pub swing: u8,
    pub root: u8,
    pub scale: u8,
    pub tracks: [[u8; 3]; 4], // channel, type, bottom note
    pub chains: [u8; 4],      // inclusive first and last pattern, nibbles
    pub arrangement: [u8; 4], // current scene, chain start and end, mute mask
    pub scenes: [[u8; 4]; 16],
    pub patterns: [[u8; 4]; 32],
    // Note channel, Scale switch, chromatic/scale strides, Custom 1–8.
    // Always round-trip these, including on targets with no Live editor.
    pub live: [u8; 12],
    len: usize,
    pool: [Event; CAPACITY],
}
impl Project {
    pub const ZERO: Self = Self {
        color: 0,
        bpm: 0,
        swing: 0,
        root: 0,
        scale: 0,
        tracks: [[0; 3]; 4],
        chains: [0; 4],
        arrangement: [0; 4],
        scenes: [[0; 4]; 16],
        patterns: [[0; 4]; 32],
        live: [0; 12],
        len: 0,
        pool: [[0; 6]; CAPACITY],
    };
    #[inline(never)]
    pub fn init(&mut self) {
        self.live[2..4].fill(5);
        self.color = 3;
        self.bpm = 120;
        self.swing = 50;
        self.tracks = [[0, 0, 36], [1, 1, 36], [2, 1, 36], [3, 1, 36]];
        self.patterns.fill(DEFAULT_PATTERN);
    }
    pub fn relative(&self, t: usize, n: u8) -> u8 {
        n + 12 - if self.tracks[t][1] == 0 { 0 } else { self.root }
    }
    // Root and scale are performance settings. Never destructively
    // transpose the pool on a scale, root or track type change.
    pub fn midi(&self, t: usize, mut code: u8) -> u8 {
        let kind = self.tracks[t][1];
        if kind == 1 {
            let pc = code % 12;
            let pair = QUANTIZE[self.scale as usize][(pc >> 1) as usize];
            code = code - pc + ((pair >> ((pc & 1) * 4)) & 15);
        }
        let n = (code + if kind == 0 { 0 } else { self.root }).wrapping_sub(12);
        if n < 128 { n } else { NONE }
    }
    #[inline(never)]
    fn range(&self, pattern: u8, step: u8) -> core::ops::Range<usize> {
        let events = &self.pool[..self.len];
        let key = |p: u8, s: u8| ((p & 31) as u16) << 5 | (s & 31) as u16;
        let target = key(pattern, step);
        // Find the first voice, stopping early on empty or sparse steps.
        let (mut start, mut end) = (0, events.len());
        while start < end {
            let mid = start + (end - start) / 2;
            let e = &events[mid];
            if key(e[0], e[1]) < target {
                start = mid + 1;
            } else {
                end = mid;
            }
        }
        while end < events.len() && key(events[end][0], events[end][1]) == target {
            end += 1;
        }
        start..end
    }
    pub fn notes(&self, p: u8, s: u8) -> &[Event] {
        &self.pool[self.range(p, s)]
    }
    pub fn edit(&mut self, p: u8, s: u8) -> &mut [Event] {
        let r = self.range(p, s);
        &mut self.pool[r]
    }
    // Insertion and deletion can overlap the occupied tail.
    #[inline(never)]
    fn move_tail(&mut self, from: usize, to: usize) {
        if from != to {
            self.pool.copy_within(from..self.len, to);
        }
        self.len = self.len - from + to;
    }
    pub fn matches(&self, e: &Event, n: u8, micro: u8) -> bool {
        (micro == NONE || e[1] >> 5 == micro) && self.midi(((e[0] & 31) / 8) as usize, e[2]) == n
    }
    // A deleted voice leaves a hole. 483 takes the first free position
    // when building a chord, including after a save and reload.
    fn insert(&mut self, mut e: Event) -> bool {
        let r = self.range(e[0], e[1]);
        if r.len() == 8 || self.len == CAPACITY {
            return false;
        }
        let mut i = r.start;
        while i < r.end && (self.pool[i][0] >> 5) as usize == i - r.start {
            i += 1;
        }
        let voice = (i - r.start) as u8;
        e[0] = (e[0] & 31) | voice << 5;
        self.move_tail(i, i + 1);
        self.pool[i] = e;
        true
    }
    // A recorded event has a reserved voice, even when earlier members
    // of the chord are still held. Overdubbing resets FX for this step.
    pub(super) fn record(&mut self, e: Event) -> bool {
        let r = self.range(e[0], e[1]);
        let mut i = r.start;
        while i < r.end && self.pool[i][0] < e[0] {
            i += 1;
        }
        if i == r.end || self.pool[i][0] != e[0] {
            if self.len == CAPACITY {
                return false;
            }
            self.move_tail(i, i + 1);
        }
        self.pool[i] = e;
        for x in self.edit(e[0], e[1]) {
            x[5] = 7;
        }
        true
    }
    // NONE targets a whole step. Removing a drum hit from Steps removes
    // all repeats of that pitch, while editing a microstep changes just one.
    pub fn assign(&mut self, p: u8, s: u8, n: u8, v: u8, micro: u8, toggle: bool) -> bool {
        let mut e = EMPTY;
        let m = if micro == NONE { 0 } else { micro };
        let mut removed = false;
        for i in self.range(p, s).rev() {
            let old = self.pool[i];
            e[5] = old[5];
            if old[1] >> 5 == m {
                e[4] = old[4];
            }
            if self.matches(&old, n, micro) {
                if !toggle {
                    return true;
                }
                self.move_tail(i + 1, i);
                removed = true;
            }
        }
        if removed {
            return true;
        }
        e[..4].copy_from_slice(&[p, s | m << 5, self.relative((p / 8) as usize, n), v]);
        self.insert(e)
    }

    #[cfg(not(feature = "launchpad-pro-mk3"))]
    pub fn clear_step(&mut self, pattern: u8, step: u8) {
        let range = self.range(pattern, step);
        self.move_tail(range.end, range.start);
    }
    #[cfg(any(test, feature = "launchpad-pro-mk3"))]
    fn selection(&self, p: u8, s: u8) -> core::ops::Range<usize> {
        if s == NONE {
            self.range(p, 0).start..self.range(p, 31).end
        } else {
            self.range(p, s)
        }
    }
    // Check space before replacing anything. A whole pattern is contiguous
    // and can be copied with one tail move, even in a full project.
    #[cfg(any(test, feature = "launchpad-pro-mk3"))]
    pub fn replace(&mut self, p: u8, s: u8, m: u8, src: Option<[u8; 3]>) -> bool {
        if src == Some([p, s, m]) {
            return true;
        }
        let r = self.selection(p, s);
        if m != NONE {
            let mut buf = [EMPTY; 8];
            let mut n = 0;
            if let Some([a, b, c]) = src {
                for &e in self.notes(a, b) {
                    if e[1] >> 5 == c {
                        buf[n] = e;
                        n += 1;
                    }
                }
            }
            let remove = r.clone().filter(|&i| self.pool[i][1] >> 5 == m).count();
            if r.len() + n - remove > 8 || self.len + n - remove > CAPACITY {
                return false;
            }
            let fx = self.pool[r.clone()].first().map_or(7, |e| e[5]);
            for i in r.rev() {
                if self.pool[i][1] >> 5 == m {
                    self.move_tail(i + 1, i);
                }
            }
            for mut e in buf[..n].iter().copied() {
                e[0] = p;
                e[1] = s | (m << 5);
                e[5] = fx;
                self.insert(e);
            }
            return true;
        }
        let input = src.map_or(0..0, |[a, b, _]| self.selection(a, b));
        let n = input.len();
        if self.len + n - r.len() > CAPACITY {
            return false;
        }
        self.move_tail(r.end, r.start + n);
        let from = if input.start >= r.end {
            input.start + n - r.len()
        } else {
            input.start
        };
        for i in 0..n {
            let mut e = self.pool[from + i];
            e[0] = (e[0] & !31) | p;
            if s != NONE {
                e[1] = (e[1] & !31) | s;
            }
            self.pool[r.start + i] = e;
        }
        if s == NONE {
            self.patterns[p as usize] =
                src.map_or(DEFAULT_PATTERN, |[a, _, _]| self.patterns[a as usize]);
        }
        true
    }
    // The original Pro has a dedicated Double key. Never erase steps
    // parked outside the current loop, or leave a partial copy on overflow.
    fn header(&self) -> [u8; 9] {
        [
            b'S', b'E', b'Q', 2, self.color, self.bpm, self.swing, self.root, self.scale,
        ]
    }
    // The dirty check sees exactly the bytes that go to coreFS. Exclude
    // unused event capacity, in-memory padding, and the transport position.
    fn contents<'a>(&'a self, header: &'a [u8; 9], chains: &'a [u8; 4]) -> [&'a [u8]; 8] {
        [
            header,
            self.tracks.as_flattened(),
            chains,
            self.scenes.as_flattened(),
            self.patterns.as_flattened(),
            &self.arrangement,
            &self.live,
            self.pool[..self.len].as_flattened(),
        ]
    }
    #[cfg(test)]
    pub(super) fn write_file(&self, path: &str, chains: &[u8; 4]) -> Result<()> {
        self.write_with(path, chains, &mut || {})
    }
    #[cfg(any(test, feature = "launchpad-pro-mk3"))]
    fn write_with(&self, path: &str, chains: &[u8; 4], poll: &mut dyn FnMut()) -> Result<()> {
        storage::write_parts_with(path, &self.contents(&self.header(), chains), poll)
    }
    #[cfg(not(feature = "launchpad-pro-mk3"))]
    fn read(&mut self, r: &mut storage::Reader<'_>) -> Result<()> {
        self.read_with(r, &mut || {})
    }
    fn read_with(&mut self, r: &mut storage::Reader<'_>, poll: &mut dyn FnMut()) -> Result<()> {
        let mut h = [0; 9];
        r.exact(&mut h)?;
        if &h[..3] != b"SEQ"
            || !matches!(h[3], 1 | 2)
            || h[4] > 7
            || !(40..=240).contains(&h[5])
            || !(20..=80).contains(&h[6])
            || h[7] > 11
            || h[8] > 15
        {
            return Err(Error::Corrupt);
        }
        [self.color, self.bpm, self.swing, self.root, self.scale] = h[4..].try_into().unwrap();
        for block in [
            self.tracks.as_flattened_mut(),
            &mut self.chains,
            self.scenes.as_flattened_mut(),
            self.patterns.as_flattened_mut(),
            &mut self.arrangement,
        ] {
            r.exact(block)?;
        }
        if h[3] == 2 {
            r.exact(&mut self.live)?;
            if self.live[1] > 1
                || self.live[2..4].iter().any(|b| !(1..=5).contains(b))
                || self.live.iter().any(|&b| b > 15)
            {
                return Err(Error::Corrupt);
            }
        }
        let [scene, start, end, mute] = self.arrangement;
        if (scene != NONE && scene > 15) || start > end || end > 15 || mute > 15 {
            return Err(Error::Corrupt);
        }
        for &[ch, kind, base] in &self.tracks {
            if ch > 15 || kind > 2 || (base > 127 && !(kind == 1 && base == 244)) {
                return Err(Error::Corrupt);
            }
        }
        for chains in [&self.chains[..], self.scenes.as_flattened()] {
            for &c in chains {
                if c >> 4 > c & 15 || c & 15 > 7 {
                    return Err(Error::Corrupt);
                }
            }
        }
        for &[a, b, rate, d] in &self.patterns {
            if (a | b) > 31 || rate > 7 || d > 3 {
                return Err(Error::Corrupt);
            }
        }
        if !r.remaining().is_multiple_of(6) || r.remaining() / 6 > CAPACITY {
            return Err(Error::Corrupt);
        }
        self.len = r.remaining() / 6;
        let data = self.pool[..self.len].as_flattened_mut();
        if cfg!(feature = "launchpad-pro-mk3") {
            // Each chunk takes less than a tick, even on a full project.
            for chunk in data.chunks_mut(512) {
                r.exact(chunk)?;
                poll();
            }
        } else {
            r.exact(data)?;
        }
        let mut last = 0u32;
        for i in 0..self.len {
            if cfg!(feature = "launchpad-pro-mk3") && i.is_multiple_of(256) {
                poll();
            }
            let [mut p, mut s, mut n, v, mut g, fx] = self.pool[i];
            let pos = (((p & 31) as u32) << 5 | (s & 31) as u32) << 3;
            if h[3] == 1 {
                // Older CoreFW projects stored absolute notes and whole-step
                // gates. Convert only after checking the original schema.
                if p >= 32 || s >= 32 || n > 127 || g & 7 > 5 {
                    return Err(Error::Corrupt);
                }
                if last > pos {
                    let voice = last - pos;
                    if voice > 7 {
                        return Err(Error::Corrupt);
                    }
                    p |= (voice as u8) << 5;
                }
                n = self.relative(((p & 31) / 8) as usize, n);
                s |= g << 5;
                g = ((g >> 3) + 1) * 6;
                self.pool[i] = [p, s, n, v, g, fx];
            }
            let k = pos | (p >> 5) as u32;
            if k < last
                || s >> 5 >= 6
                || n > 139
                || v == 0
                || v > 127
                || g == 0
                || g > 192
                || fx > 63
            {
                return Err(Error::Corrupt);
            }
            last = k + 1;
        }
        Ok(())
    }
}

#[cfg(not(feature = "launchpad-pro-mk3"))]
#[path = "project/single.rs"]
mod single;
#[cfg(not(feature = "launchpad-pro-mk3"))]
pub(super) use single::Autosave;
#[cfg(not(feature = "launchpad-pro-mk3"))]
pub(crate) use single::Transfer;

#[cfg(feature = "launchpad-pro-mk3")]
#[path = "project/slots.rs"]
mod slots;
#[cfg(feature = "launchpad-pro-mk3")]
pub(super) use slots::{catalog, remember, remember_with, remove_with};
#[cfg(all(test, feature = "launchpad-pro-mk3"))]
pub(super) use slots::{exists, remove};
