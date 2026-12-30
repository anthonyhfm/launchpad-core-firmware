// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

use super::*;

// MIDI clocks per step, in surface order. At faster rates several
// microsteps can share an attack clock. The 8-clock triplet rounds
// up to the next tick. All other rates, including 16, round down.
pub(super) const RATES: [u8; 8] = [24, 16, 12, 8, 6, 4, 3, 2];
pub(super) fn micro_tick(rate: u8, micro: u8) -> u8 {
    match rate {
        8 => (rate * micro).div_ceil(6),
        _ => rate * micro / 6,
    }
}
pub(super) fn gate_ticks(rate: u8, gate: u8) -> u16 {
    (gate as u16 * rate as u16 / 6).max(1)
}
// Every RGB driver requests one millisecond from a 32,768 Hz Embassy
// ticker, which rounds up to 33 ticks. Reduce by 8, then multiply by
// five to make the pulse divisible by 50 for every swing percentage.
// Treating each callback as exactly 1 ms would lose 0.84 BPM at 120 BPM.
const PULSE: u32 = 60 * 32_768 / 8 * 5;
const INCREMENT: u32 = 24 * 33 / 8 * 5;
#[cfg(not(test))]
const _: () = assert!(embassy_time::TICK_HZ == 32_768);
#[cfg(feature = "launchpad-pro-mk3")]
pub(super) fn length(first: u8, last: u8) -> u8 {
    // Loop endpoints are independent. Step 31 to step 2 spans four steps.
    (last.wrapping_sub(first) & 31) + 1
}
#[cfg(feature = "launchpad-pro-mk3")]
pub(super) fn steps([a, b, _, dir]: [u8; 4]) -> u8 {
    length(a, b) << (dir == 2) as u8
}
#[inline(never)]
#[cfg(feature = "launchpad-pro-mk3")]
fn duration(pattern: [u8; 4]) -> u32 {
    steps(pattern) as u32 * RATES[pattern[2] as usize] as u32
}
#[cfg(feature = "launchpad-pro-mk3")]
fn chain_ticks(p: &Project, t: usize, chain: u8) -> u32 {
    let mut total = 0;
    for i in chain >> 4..=chain & 7 {
        total += duration(p.patterns[t * 8 + i as usize]);
    }
    total
}

#[derive(Clone, Copy, Default)]
// F103s have 20 KiB RAM and keep 32 of these. Only value copies
// of the fields are used, so an unaligned halfword is fine here.
#[cfg_attr(
    any(feature = "launchpad-pro", feature = "launchpad-mk2"),
    repr(C, packed)
)]
struct Gate {
    left: u16,
    note: u8,
}

#[derive(Clone, Copy)]
#[repr(C)]
struct Head {
    pattern: u8,
    step: u8,
    // Ping-pong leg (0 forward, 1 reverse) or the random step count.
    #[cfg(feature = "launchpad-pro-mk3")]
    progress: u8,
    tick: u8,
    #[cfg(feature = "launchpad-pro-mk3")]
    queued: u8,
    #[cfg(feature = "launchpad-pro-mk3")]
    rate: u8,
    #[cfg(feature = "launchpad-pro-mk3")]
    direction: u8,
    channel: u8,
    len: u8,
    // While stopped, Clear/Duplicate can open a pattern for editing
    // without changing the saved chain or the position for Continue.
    #[cfg(feature = "launchpad-pro-mk3")]
    editor: u8,
    gates: [Gate; 8], // soonest release first, oldest first on ties
}
impl Head {
    fn clocks(&self) -> u8 {
        #[cfg(feature = "launchpad-pro-mk3")]
        {
            self.rate
        }
        #[cfg(not(feature = "launchpad-pro-mk3"))]
        {
            6
        }
    }

    const NEW: Self = Self {
        pattern: 0,
        step: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        progress: 0,
        tick: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        queued: NONE,
        #[cfg(feature = "launchpad-pro-mk3")]
        rate: RATES[DEFAULT_PATTERN[2] as usize],
        #[cfg(feature = "launchpad-pro-mk3")]
        direction: 0,
        channel: 0,
        len: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        editor: 0,
        gates: [Gate { left: 0, note: 0 }; 8],
    };
    #[cfg(feature = "launchpad-pro-mk3")]
    fn select(&mut self, project: &Project, pattern: u8) {
        self.pattern = pattern;
        self.editor = pattern;
        let [a, b, rate, dir] = project.patterns[pattern as usize];
        self.rate = RATES[rate as usize];
        self.direction = dir;
        self.progress = 0;
        self.tick = 0;
        self.step = if dir == 1 { b } else { a };
    }

    #[cfg(feature = "launchpad-pro-mk3")]
    fn reverse(&self) -> bool {
        self.direction == 1 || self.direction == 2 && self.progress != 0
    }

    #[cfg(feature = "launchpad-pro-mk3")]
    fn endpoint(&self, [a, b, _, _]: [u8; 4]) -> bool {
        if self.direction == 3 {
            self.progress + 1 == length(a, b)
        } else {
            self.step == if self.reverse() { a } else { b }
        }
    }

    // The range is live. The 483 compares the physical step to both
    // endpoints on every move (0x0802d7e6). Cutting the current step
    // out of the loop completes the pattern at the next step boundary.
    // A queued launch can also take over at the top of a ping-pong loop.
    #[cfg(feature = "launchpad-pro-mk3")]
    fn next_step(&self, pattern: [u8; 4]) -> Option<u8> {
        let [a, b, _, dir] = pattern;
        if self.direction == 3 {
            return (self.progress + 1 < length(a, b)).then(|| (a + self.progress + 1) & 31);
        }
        // Compare positions relative to the loop start, including wraps.
        let pos = self.step.wrapping_sub(a) & 31;
        let last = b.wrapping_sub(a) & 31;
        if pos > last {
            return None;
        }
        if self.reverse() {
            return (pos != 0).then_some(self.step.wrapping_sub(1) & 31);
        }
        if pos != last {
            return Some((self.step + 1) & 31);
        }
        (self.direction == 2 && dir == 2 && self.queued == NONE).then_some(self.step)
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    fn next(&self, chain: u8) -> u8 {
        let n = (self.pattern & 7) + 1;
        if self.queued != NONE {
            self.queued >> 4
        } else if n > chain & 7 {
            chain >> 4
        } else {
            n
        }
    }
    fn slot(&self, n: u8) -> Option<usize> {
        self.gates[..self.len as usize]
            .iter()
            .position(|g| g.note == n)
    }
    fn insert(&mut self, gate: Gate) {
        let mut i = self.len as usize;
        while i > 0 && self.gates[i - 1].left > gate.left {
            self.gates[i] = self.gates[i - 1];
            i -= 1;
        }
        self.gates[i] = gate;
        self.len += 1;
    }
}
#[cfg(feature = "launchpad-pro-mk3")]
pub(super) fn step_at([a, b, _, dir]: [u8; 4], pos: u8) -> u8 {
    let len = length(a, b);
    let i = pos % len;
    if dir == 1 || dir == 2 && (pos / len) & 1 != 0 {
        b.wrapping_sub(i) & 31
    } else {
        (a + i) & 31
    }
}
// A Start can select external transport straight away. Clock on its own
// acquires sync after two quarters of consecutive intervals. Loss of
// the clock releases idle sync, but never starts a free-running pattern.
#[derive(Default)]
struct Clock {
    age: u8,
    intervals: u8,
    elapsed: u16,
    increment: u32,
}
impl Clock {
    fn observe(&mut self, pulse: bool) {
        if !pulse {
            self.age = self.age.saturating_add(1);
            if self.age >= 165 {
                self.increment = 0;
            }
            return;
        }
        let age = core::mem::take(&mut self.age);
        if age <= 85 && self.intervals != 0 {
            self.elapsed += age as u16;
            self.intervals += 1;
            if self.intervals <= 48 {
                return;
            }
            self.increment = (PULSE * 48) / self.elapsed.max(1) as u32;
        }
        self.intervals = 1;
        self.elapsed = 0;
    }
}

// An external Start arms the first note. If Stop interrupts that wait,
// the 483 fires on the first clock of Continue, then takes a second
// clock to resume counting. An explicit project load only arms the note.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NextClock {
    Advance,
    Start,
    #[cfg(feature = "launchpad-pro-mk3")]
    Loaded,
    ResumeStart,
    Hold,
}

pub(super) struct Player {
    heads: [Head; 4],
    pub playing: bool,
    pub external: bool,
    pub mute: u8,
    #[cfg(feature = "launchpad-pro-mk3")]
    pub solo: u8,
    clock: u32,
    incoming: Clock,
    phase: u32,
    next_clock: NextClock,
    pub ticks: u32,
    #[cfg(feature = "launchpad-pro-mk3")]
    rng: u32,
    // At most one track owns the live playing area and MIDI input.
    live_ch: u8,
    live_notes: [u32; 4],
    #[cfg(feature = "launchpad-pro-mk3")]
    pub scene: u8,
    #[cfg(feature = "launchpad-pro-mk3")]
    pub queued_scene: u8,
    #[cfg(feature = "launchpad-pro-mk3")]
    pub queued_project: u8,
    #[cfg(feature = "launchpad-pro-mk3")]
    // Signed clocks to the new downbeat. A read can straddle it at
    // high rates, in which case seek into the new loop on completion.
    pub lead_in: Option<i16>,
    #[cfg(feature = "launchpad-pro-mk3")]
    pub scene_end: u8,
    #[cfg(feature = "launchpad-pro-mk3")]
    pub scene_start: u8,
    #[cfg(feature = "launchpad-pro-mk3")]
    done: u8,
    #[cfg(feature = "launchpad-pro-mk3")]
    // Straight (unswung) clock phase, including while transport is idle.
    pub beat: u8,
    #[cfg(not(feature = "launchpad-pro-mk3"))]
    // A recorded note can start or end between two playhead updates.
    notes_changed: bool,
}
impl Player {
    pub const ZERO: Self = Self {
        heads: [Head {
            #[cfg(feature = "launchpad-pro-mk3")]
            rate: 0,
            #[cfg(feature = "launchpad-pro-mk3")]
            queued: 0,
            ..Head::NEW
        }; 4],
        #[cfg(feature = "launchpad-pro-mk3")]
        queued_scene: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        queued_project: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        rng: 0,
        ..Self::NEW
    };
    pub const NEW: Self = Self {
        heads: [Head::NEW; 4],
        playing: false,
        external: false,
        mute: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        solo: 0,
        clock: 0,
        incoming: Clock {
            age: 0,
            intervals: 0,
            elapsed: 0,
            increment: 0,
        },
        phase: 0,
        next_clock: NextClock::Advance,
        ticks: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        rng: 0x9e3779b9,
        live_ch: 0,
        live_notes: [0; 4],
        #[cfg(feature = "launchpad-pro-mk3")]
        scene: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        queued_scene: NONE,
        #[cfg(feature = "launchpad-pro-mk3")]
        queued_project: NONE,
        #[cfg(feature = "launchpad-pro-mk3")]
        lead_in: None,
        #[cfg(feature = "launchpad-pro-mk3")]
        scene_end: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        scene_start: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        done: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        beat: 0,
        #[cfg(not(feature = "launchpad-pro-mk3"))]
        notes_changed: false,
    };
    #[cfg(feature = "launchpad-pro-mk3")]
    pub(super) fn random(&mut self) -> u8 {
        self.rng = self.rng.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.rng >> 24) as u8
    }
    pub fn pattern(&self, t: usize) -> u8 {
        #[cfg(feature = "launchpad-pro-mk3")]
        {
            self.heads[t].editor
        }
        #[cfg(not(feature = "launchpad-pro-mk3"))]
        {
            self.heads[t].pattern
        }
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    pub fn edit_pattern(&mut self, pattern: u8) {
        if !self.playing {
            self.heads[(pattern / 8) as usize].editor = pattern;
        }
    }
    pub fn step(&self, t: usize) -> u8 {
        self.heads[t].step
    }
    pub fn locked(&self) -> bool {
        self.incoming.increment != 0
    }
    pub fn synced(&self) -> bool {
        self.external || self.locked()
    }
    // An internal catalog write can stall USB for a whole MIDI Clock.
    // Wait until playback, external sync and all live notes have ended.
    #[cfg(feature = "launchpad-pro-mk3")]
    pub fn idle(&self) -> bool {
        !self.playing && !self.synced() && self.live_notes == [0; 4]
    }
    pub fn elapsed(&self) -> u32 {
        self.ticks
            .wrapping_add((self.next_clock == NextClock::Advance) as u32)
    }
    // Record against the next clock. Quantizing a late attack may cross
    // both the end of the current loop and a pattern-chain boundary.
    pub fn record_position(&self, _p: &Project, t: usize, free: bool) -> (u8, u8, u8, u32, u32) {
        let h = &self.heads[t];
        let rate = h.clocks();
        let m = if self.next_clock == NextClock::Advance {
            h.tick + 1
        } else {
            0
        };
        let window = if free { rate } else { rate.div_ceil(2) + 1 };
        let next = m >= window;
        let micro = if !free || next {
            0
        } else {
            // The first subdivision assigned to this clock.
            if rate < 6 {
                (m * 6).div_ceil(rate)
            } else {
                m * 6 / rate
            }
        };
        // Use the same step boundary for the recorded onset and deadline.
        let base = self.elapsed().wrapping_sub(m as u32);
        let boundary = base.wrapping_add(if next { rate as u32 } else { 0 });
        let start = if !next && free {
            self.elapsed()
        } else {
            boundary
        };
        #[cfg(not(feature = "launchpad-pro-mk3"))]
        let (pat, step) = (h.pattern, (h.step + next as u8) & 31);
        #[cfg(feature = "launchpad-pro-mk3")]
        let (pat, step) = if !next {
            (h.pattern, h.step)
        } else if let Some(step) = h.next_step(_p.patterns[h.pattern as usize]) {
            (h.pattern, step)
        } else {
            let pat = t as u8 * 8 + h.next(_p.chains[t]);
            let [a, b, _, d] = _p.patterns[pat as usize];
            (pat, if d == 1 { b } else { a })
        };

        (
            pat,
            step,
            micro,
            start,
            boundary.wrapping_add(window as u32),
        )
    }
    pub fn sounding(&self, t: usize, n: u8) -> bool {
        self.heads[t].slot(n).is_some()
    }
    pub fn audible(&self, t: usize) -> bool {
        let mask = 1 << t;
        let audible = self.mute & mask == 0;
        #[cfg(feature = "launchpad-pro-mk3")]
        let audible = audible && (self.solo == 0 || self.solo & mask != 0);
        audible
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    pub fn queued(&self, t: usize) -> u8 {
        self.heads[t].queued
    }
    pub(super) fn live_note(&self, n: u8) -> bool {
        self.live_notes[(n >> 5) as usize] & (1 << (n & 31)) != 0
    }
    fn sounding_on(&self, ch: u8, n: u8) -> bool {
        self.live_ch == ch && self.live_note(n)
            || self
                .heads
                .iter()
                .any(|h| h.channel == ch && h.slot(n).is_some())
    }
    // A held pad and a pattern may own the same pitch, and two tracks
    // may share a MIDI channel. Retrigger once, release the last owner.
    fn retrigger(&self, ch: u8, n: u8, v: u8) {
        if self.sounding_on(ch, n) {
            send(ch, n, 0);
        }
        send(ch, n, v);
    }
    fn release(&self, ch: u8, n: u8) {
        if !self.sounding_on(ch, n) {
            send(ch, n, 0);
        }
    }
    #[inline(never)]
    pub fn live(&mut self, ch: u8, n: u8, v: u8) {
        let i = (n >> 5) as usize;
        let bit = 1 << (n & 31);
        if v != 0 {
            self.retrigger(ch, n, v);
            self.live_ch = ch;
            self.live_notes[i] |= bit;
        } else {
            if self.live_notes[i] & bit == 0 {
                return;
            }
            self.live_notes[i] &= !bit;
            self.release(ch, n);
        }
    }
    #[inline(never)]
    fn remove_gate(&mut self, t: usize, i: usize) {
        let h = &mut self.heads[t];
        let n = h.gates[i].note;
        let ch = h.channel;
        #[cfg(not(feature = "launchpad-pro-mk3"))]
        {
            self.notes_changed = true;
        }
        h.len -= 1;
        h.gates.copy_within(i + 1..h.len as usize + 1, i);
        self.release(ch, n);
    }
    fn expire(&mut self, t: usize) {
        let h = &mut self.heads[t];
        for g in &mut h.gates[..h.len as usize] {
            g.left -= 1;
        }
        self.release_until(t, 0);
    }
    // Gates are sorted by remaining ticks. Expiry and track silence
    // must release equal-length notes in the same order.
    #[inline(never)]
    fn release_until(&mut self, t: usize, limit: u16) {
        while self.heads[t].len != 0 && self.heads[t].gates[0].left <= limit {
            self.remove_gate(t, 0);
        }
    }
    pub fn silence(&mut self, t: usize) {
        self.release_until(t, u16::MAX);
    }
    pub fn stop(&mut self) {
        if self.playing && !self.external {
            realtime(0xfc);
        }
        for t in 0..4 {
            self.silence(t);
            #[cfg(feature = "launchpad-pro-mk3")]
            {
                self.heads[t].editor = self.heads[t].pattern;
            }
        }
        self.playing = false;
        #[cfg(feature = "launchpad-pro-mk3")]
        {
            self.queued_project = NONE;
            self.lead_in = None;
        }
        self.external = false;
    }
    pub fn disconnect(&mut self) {
        self.incoming = Clock::default();
    }
    #[cfg(not(feature = "launchpad-pro-mk3"))]
    pub fn reset(&mut self, _: &Project) {
        for (t, h) in self.heads.iter_mut().enumerate() {
            *h = Head::NEW;
            // Keep the existing file layout. Each track owns eight slots.
            h.pattern = t as u8 * 8;
        }
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    pub fn reset(&mut self, p: &Project) {
        for t in 0..4 {
            self.heads[t] = Head::NEW;
            self.heads[t].select(p, t as u8 * 8 + (p.chains[t] >> 4));
            if self.heads[t].direction == 3 {
                self.heads[t].step =
                    step_at(p.patterns[self.heads[t].pattern as usize], self.random());
            }
        }
        self.done = 0;
        self.queued_scene = NONE;
    }
    pub fn start(&mut self, p: &mut Project, resume: bool, external: bool) {
        self.stop();
        if !resume {
            #[cfg(feature = "launchpad-pro-mk3")]
            // Stop leaves a pending selection available for the next Play.
            if self.queued_scene != NONE {
                self.scene = self.queued_scene;
                p.chains = p.scenes[self.scene as usize];
            } else {
                for (h, chain) in self.heads.iter().zip(&mut p.chains) {
                    if h.queued != NONE {
                        *chain = h.queued;
                    }
                }
            }
            self.reset(p);
            self.ticks = 0;
        }
        self.external = external || self.locked();
        self.playing = true;
        self.clock = 0;
        self.phase = 0;
        use NextClock::*;
        let first = match (resume, self.next_clock) {
            (false, _) => Start,
            #[cfg(feature = "launchpad-pro-mk3")]
            (true, Loaded) => Start,
            (true, Start) => ResumeStart,
            (true, next) => next,
        };
        self.next_clock = if self.external { first } else { Advance };
        #[cfg(feature = "launchpad-pro-mk3")]
        if !resume {
            self.beat = 0;
        }
        if external || !self.external {
            realtime(if resume { 0xfb } else { 0xfa });
        }
        if !self.external {
            realtime(0xf8);
            if matches!(first, Start | ResumeStart) {
                self.attack(p);
            } else {
                // Continue consumes the next clock, not the last attack.
                self.clock = PULSE;
            }
        }
    }
    pub(super) fn attack(&mut self, p: &Project) {
        for t in 0..4 {
            self.fire(p, t);
        }
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    pub fn chain(&mut self, p: &mut Project, t: usize, chain: u8, instant: bool) {
        if self.playing && !instant {
            self.done &= !(1 << t);
            self.heads[t].queued = chain;
            return;
        }
        self.heads[t].queued = NONE;
        p.chains[t] = chain;
        if self.playing {
            self.seek(p, t, self.ticks);
            // An immediate pattern inherits the transport position, but
            // only a subsequent wrap counts towards advancing the scene.
            self.done &= !(1 << t);
        } else {
            self.realign(p);
        }
    }
    // A stopped pattern selection updates every editor and the point
    // where Continue will pick up, including the fractional step.
    #[cfg(feature = "launchpad-pro-mk3")]
    fn realign(&mut self, p: &Project) {
        for t in 0..4 {
            self.seek(p, t, self.ticks);
        }
        // Earlier cycles don't count towards advancing the new scene.
        self.done = 0;
    }
    // Count into the entire new chain from the transport origin. The old
    // pattern position loses the number of cycles already played. Only
    // an instant scene change counts a prior cycle toward scene advance.
    #[cfg(feature = "launchpad-pro-mk3")]
    fn seek(&mut self, p: &Project, t: usize, time: u32) -> bool {
        let c = p.chains[t];
        let first = t * 8 + (c >> 4) as usize;
        let total = chain_ticks(p, t, c);
        let mut tick = time % total;
        let mut pat = first;
        loop {
            let len = duration(p.patterns[pat]);
            if tick < len {
                break;
            }
            tick -= len;
            pat += 1;
        }
        let h = &mut self.heads[t];
        h.select(p, pat as u8);
        let rate = h.rate as u32;
        let pos = (tick / rate) as u8;
        let pattern = p.patterns[pat];
        h.step = step_at(pattern, pos);
        h.progress = if h.direction == 3 {
            pos
        } else {
            u8::from(h.direction == 2 && pos >= length(pattern[0], pattern[1]))
        };
        h.tick = (tick % rate) as u8;
        time >= total
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    pub fn scene(&mut self, p: &mut Project, i: u8) {
        self.scene = i;
        p.chains = p.scenes[i as usize];
        self.queued_scene = NONE;
        for h in &mut self.heads {
            h.queued = NONE;
        }
        self.realign(p);
    }
    // A manual launch arms every track straight away. A short track
    // may consume its request before track 1 reaches the scene boundary.
    // That boundary latches the scene and arms the other tracks again.
    #[cfg(feature = "launchpad-pro-mk3")]
    pub fn queue_scene(&mut self, p: &Project) {
        self.queued_scene = self.scene_start;
        self.done = 0;
        self.arm_scene(p, self.scene_start);
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    fn arm_scene(&mut self, p: &Project, i: u8) {
        for (h, chain) in self.heads.iter_mut().zip(p.scenes[i as usize]) {
            h.queued = chain;
        }
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    pub fn load_project(&mut self, p: &Project, switched: bool) {
        for t in 0..4 {
            self.silence(t);
        }
        self.reset(p);
        if !self.playing {
            self.ticks = 0;
            // A deliberate stopped slot load arms the new downbeat for
            // Continue. The initial slot at boot has no pending attack.
            self.next_clock = if switched {
                NextClock::Loaded
            } else {
                NextClock::Advance
            };
        } else if !matches!(self.lead_in, Some(remaining) if remaining > 0) {
            if let Some(late) = self.lead_in.take() {
                self.ticks = u32::from(late.unsigned_abs());
            }
            self.realign(p);
        }
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    pub fn instant_scene(&mut self, p: &mut Project, first: u8) {
        // 483 measures each scene by the longest of the four chains.
        // For a single target the reference length is the live selection
        // before switching. A range uses the stored scenes individually.
        let mut lengths = [0; 16];
        let mut total = 0;
        for i in first..=self.scene_end {
            let chains = if first == self.scene_end {
                &p.chains
            } else {
                &p.scenes[i as usize]
            };
            let mut longest = 0;
            for (t, &chain) in chains.iter().enumerate() {
                longest = longest.max(chain_ticks(p, t, chain));
            }
            lengths[i as usize] = longest;
            total += longest;
        }
        let mut time = self.ticks % total;
        let mut i = first;
        while time >= lengths[i as usize] {
            time -= lengths[i as usize];
            i += 1;
        }
        self.scene = i;
        self.queued_scene = NONE;
        p.chains = p.scenes[i as usize];
        self.done = 0;
        for t in 0..4 {
            self.heads[t].queued = NONE;
            if self.seek(p, t, time) {
                self.done |= 1 << t;
            }
        }
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    pub(super) fn variation(&mut self, p: &Project, t: usize, code: u8, fx: u8) -> u8 {
        if self.random() & 7 > fx & 7 {
            return NONE;
        }
        let rnd = self.random() & 127;
        let level = fx >> 3;
        let code = if rnd & 7 < level {
            mutated(code, p.tracks[t][1], level, rnd >> 3)
        } else {
            code
        };
        p.midi(t, code)
    }
    fn fire(&mut self, p: &Project, t: usize) {
        let h = &self.heads[t];
        let rate = h.clocks();
        let tick = h.tick;
        let notes = p.notes(h.pattern, h.step);
        if notes.is_empty() || !self.audible(t) {
            return;
        }
        let ch = p.tracks[t][0];
        // At fast rates two or three subdivisions share a clock. 483
        // still plays their chords in subdivision order. Within each
        // chord it retires retriggers, then makes room by ending the
        // shortest remaining gates before sending the new Note Ons.
        for micro in if cfg!(feature = "launchpad-pro-mk3") {
            0..6
        } else {
            tick..tick + 1
        } {
            if micro_tick(rate, micro) != tick {
                continue;
            }
            // Stage a chord in aligned words. The fourth byte keeps the
            // stride at one Thumb word without changing the event format.
            let mut attacks = [0u32; 8];
            let mut len = 0;
            for &[_, s, code, v, gate, _fx] in notes {
                if s >> 5 != micro {
                    continue;
                }
                #[cfg(feature = "launchpad-pro-mk3")]
                let n = self.variation(p, t, code, _fx);
                #[cfg(not(feature = "launchpad-pro-mk3"))]
                let n = p.midi(t, code);
                if n == NONE {
                    continue;
                }
                if let Some(i) = self.heads[t].slot(n) {
                    self.remove_gate(t, i);
                }
                attacks[len] = u32::from_le_bytes([n, v, gate, 0]);
                len += 1;
            }
            while self.heads[t].len as usize + len > 8 {
                self.remove_gate(t, 0);
            }
            for &note in &attacks[..len] {
                let [n, v, gate, _] = note.to_le_bytes();
                self.retrigger(ch, n, v);
                let h = &mut self.heads[t];
                #[cfg(not(feature = "launchpad-pro-mk3"))]
                {
                    self.notes_changed = true;
                }
                h.channel = ch;
                h.insert(Gate {
                    left: gate_ticks(rate, gate),
                    note: n,
                });
            }
        }
    }
    fn straight_clock(&mut self) {
        #[cfg(feature = "launchpad-pro-mk3")]
        {
            self.beat = (self.beat + 1) % 48;
        }
        realtime(0xf8);
    }
    pub fn tick(&mut self, p: &mut Project, external: bool) -> bool {
        // An internal performance keeps its tempo even if a DAW starts
        // transmitting clocks halfway through.
        if external && self.playing && !self.external {
            return false;
        }
        let was_locked = self.locked();
        self.incoming.observe(external);
        let mut delta = p.bpm as u32 * INCREMENT;
        if external {
            if !self.synced() {
                return false;
            }
            if self.playing && self.next_clock != NextClock::Advance {
                use NextClock::*;
                realtime(0xf8);
                match core::mem::replace(&mut self.next_clock, Advance) {
                    Hold => return false,
                    ResumeStart => self.next_clock = Hold,
                    _ => {}
                }
                self.attack(p);
                return true;
            }
            self.straight_clock();
            if !self.playing {
                return !was_locked;
            }
            // Finish just the fraction not already consumed by swing.
            delta = PULSE - self.clock;
            self.clock = 0;
        } else if self.external {
            if self.next_clock != NextClock::Advance || self.clock >= PULSE - 1 {
                return false;
            }
            // Interpolate within this pulse only. The next straight beat
            // always waits for F8, even after a long USB pause.
            if self.locked() {
                delta = self.incoming.increment;
            }
            delta = delta.min(PULSE - 1 - self.clock);
            self.clock += delta;
        } else if !self.playing && self.locked() {
            return false;
        } else if self.clock == PULSE {
            self.clock = 0;
            delta = PULSE;
        } else {
            self.clock += delta;
            if self.clock >= PULSE {
                self.clock -= PULSE;
                self.straight_clock();
            }
        }
        if !self.playing {
            // Vary the musical sequence with the time spent before Play.
            #[cfg(feature = "launchpad-pro-mk3")]
            {
                self.rng = self.rng.wrapping_add(1);
            }
            return was_locked;
        }
        // The F8 clock is straight. Swing moves the six clocks in each
        // sixteenth for every track together, even across a loop wrap.
        self.phase += delta;
        let mut changed = false;
        loop {
            let part = if self.ticks % 12 < 6 {
                p.swing
            } else {
                100 - p.swing
            };
            let period = (PULSE / 50) * part as u32;
            if self.phase < period {
                break;
            }
            self.phase -= period;
            self.ticks = self.ticks.wrapping_add(1);
            changed |= self.advance_clock(p);
            #[cfg(feature = "launchpad-pro-mk3")]
            if self.load_due() {
                break;
            }
        }
        changed
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    pub fn load_due(&self) -> bool {
        self.lead_in.is_some() && self.queued_project != NONE
    }
    #[cfg(not(feature = "launchpad-pro-mk3"))]
    fn advance_clock(&mut self, p: &mut Project) -> bool {
        // Four tracks share a 32-step loop at six MIDI clocks per step.
        self.notes_changed = false;
        for t in 0..4 {
            self.expire(t);
        }
        let tick = (self.heads[0].tick + 1) % 6;
        for h in &mut self.heads {
            h.tick = tick;
            if tick == 0 {
                h.step = (h.step + 1) & 31;
            }
        }
        self.attack(p);
        tick == 0 || self.notes_changed
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    fn advance_clock(&mut self, p: &mut Project) -> bool {
        if let Some(remaining) = &mut self.lead_in {
            *remaining = remaining.saturating_sub(1);
            if self.queued_project == NONE {
                if *remaining == 0 {
                    self.lead_in = None;
                    self.ticks = 0;
                    self.attack(p);
                    return true;
                }
                return false;
            }
            // Keep the old heads and gates running until the switch.
            // Suppress further attacks for the rest of the old pattern.
        }
        // First collect simultaneous boundaries. Even a one-step track
        // counts once towards the scene and must not restart its neighbours.
        let mut ends = 0;
        let mut changed = false;
        for t in 0..4 {
            self.expire(t);
            let h = &mut self.heads[t];
            h.tick += 1;
            if h.tick < h.rate {
                continue;
            }
            h.tick = 0;
            changed = true;
            let pattern = p.patterns[h.pattern as usize];
            if let Some(next) = h.next_step(pattern) {
                if h.direction == 3 {
                    h.progress += 1;
                } else if next == h.step {
                    // Both endpoints sound twice. Apply a rate edit at
                    // the turn, including when a rate gets faster.
                    h.progress = 1;
                    h.rate = RATES[pattern[2] as usize];
                }
                h.step = next;
            } else {
                ends |= 1 << t;
                if h.queued == NONE && h.pattern & 7 == p.chains[t] & 7 {
                    self.done |= 1 << t;
                }
            }
        }
        if self.done == 15 || (ends & 1 != 0 && self.queued_scene != NONE) {
            self.done = 0;
            if self.queued_scene != NONE || self.scene_start != self.scene_end {
                self.scene = if self.queued_scene != NONE || self.scene >= self.scene_end {
                    self.scene_start
                } else {
                    self.scene + 1
                };
                self.queued_scene = NONE;
                self.arm_scene(p, self.scene);
            }
        }
        // The scene is now selected, but each track finishes its current
        // pattern, retaining held gates and any sub-step phase in progress.
        if changed {
            for t in 0..4 {
                if self.heads[t].tick != 0 {
                    continue;
                }
                let rnd = self.random();
                let h = &mut self.heads[t];
                if ends & (1 << t) != 0 {
                    let next = h.next(p.chains[t]);
                    if h.queued != NONE {
                        p.chains[t] = h.queued;
                        h.queued = NONE;
                    }
                    h.select(p, t as u8 * 8 + next);
                }
                if h.direction == 3 {
                    h.step = step_at(p.patterns[h.pattern as usize], rnd);
                }
            }
        }
        // The reference loads in the last step, up to five clocks
        // before the downbeat. A late request waits another cycle.
        #[cfg(feature = "launchpad-pro-mk3")]
        if self.queued_project != NONE {
            if self.lead_in.is_some() {
                return changed;
            }
            let h = &self.heads[0];
            let rate = h.clocks();
            if h.endpoint(p.patterns[h.pattern as usize]) && h.tick == rate.saturating_sub(5).max(1)
            {
                self.lead_in = Some(i16::from(rate - h.tick));
                return true;
            }
        }
        self.attack(p);
        changed
    }
}

// 483 varies the stored root-relative pitch before scale quantization.
// Drum offsets rise from +1 to the chosen level and then descend from
// -1 to -(level/2). Melodic intervals have non-uniform weights.
#[cfg(feature = "launchpad-pro-mk3")]
fn mutated(code: u8, kind: u8, level: u8, choice: u8) -> u8 {
    const OFFSETS: [u8; 15] = [0, 4, 9, 16, 22, 30, 40, 55, 56, 58, 61, 65, 69, 75, 83];
    const INTERVALS: [i8; 83] = [
        3, 5, 2, -2, 3, -3, 5, 2, -2, 2, -2, 3, -3, 5, -5, 7, 3, -3, 5, -5, 7, -7, 3, -2, 7, -7,
        10, 10, 5, -5, 2, -2, 3, -3, 5, -5, 7, -7, 12, -12, 2, -2, 3, -3, 5, -5, 7, -7, 9, -9, 11,
        -11, 12, -12, 0, 12, 7, 12, -7, 5, 12, 7, 5, -7, 12, 7, 12, -5, -12, 7, 12, -12, -7, 5, -5,
        7, 12, -12, -7, 5, -5, 0, 2,
    ];
    let offset = if kind == 0 {
        let k = choice % (level + level / 2);
        if k < level {
            k as i8 + 1
        } else {
            level as i8 - k as i8 - 1
        }
    } else {
        let row = level as usize - 1 + if kind == 1 { 0 } else { 7 };
        let start = OFFSETS[row];
        let count = OFFSETS[row + 1] - start;
        INTERVALS[(start + choice % count) as usize]
    };
    let n = code.wrapping_add_signed(offset);
    if (2..150).contains(&n) { n } else { code }
}
