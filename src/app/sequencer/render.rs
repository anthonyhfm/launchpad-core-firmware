// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

use super::{colors::*, *};

#[cfg(feature = "launchpad-pro-mk3")]
const COLORS: [u32; 8] = [
    0xff3518, 0xff9218, 0xebff18, 0x00ff59, 0x14d7d7, 0x1849ff, 0x5d18ff, 0xaa31b6,
];
// Each pair gives the mixed and full colours for a chord.
// Levels 5 through 12 share a shade on both velocity ramps.
const VELOCITIES: [[u32; 2]; 9] = [
    [0x493514, 0xffb64d],
    [0x493510, 0xffb641],
    [0x493508, 0xffb228],
    [0x493104, 0xffae18],
    [0x493104, 0xffae10],
    [0x492804, 0xff8a0c],
    [0x491c00, 0xff6908],
    [0x491800, 0xff5108],
    [0x491000, 0xff3904],
];
#[cfg(feature = "launchpad-pro-mk3")]
const CHANCE: [u32; 8] = [
    0xffca65, 0xffdb65, 0xfff765, 0xe7ff65, 0xc6ff65, 0xa6ff65, 0x86ff65, 0x65ff65,
];
#[cfg(feature = "launchpad-pro-mk3")]
const MUTATIONS: [u32; 8] = [
    0xff7d00, 0xf36d20, 0xe35d41, 0xd24d61, 0xc23d82, 0xb22da2, 0xa21cbe, 0x9210df,
];
const PEACH: u32 = 0xffba69;
const ORANGE: u32 = 0xff3d18;
fn pad(i: u8) -> u8 {
    81 - 10 * (i / 8) + i % 8
}
#[cfg(feature = "launchpad-pro-mk3")]
fn in_chain(i: u8, c: u8) -> bool {
    i >= c >> 4 && i <= c & 15
}

impl Sequencer {
    fn pulse(&self, low: u32, high: u32) -> u32 {
        // The step editor has a free-running 1.2 s pulse. Patterns and
        // scenes instead breathe between 40% and 100% over two beats.
        let f = if PRO3 && self.layout == PATTERNS {
            102 + self.player.beat.abs_diff(24) as u32 * 154 / 24
        } else {
            self.animation.abs_diff(600) as u32 * 256 / 600
        };
        let blend = |mask| ((low & mask) * (256 - f) + (high & mask) * f) >> 8 & mask;
        blend(0xff00ff) | blend(0xff00)
    }
    // A row occupies one byte, most significant pad first. Compose the
    // hundreds, tens and units once per frame. The lower 32 pads are dark.
    fn number(&self) -> (u32, u32) {
        if self.layout == TEMPO && self.player.synced() {
            // The reference displays “Syn” instead of the tempo.
            return (0xeebd55d5, RED);
        }
        let v = if self.layout == TEMPO {
            self.project.bpm
        } else {
            self.project.swing
        };
        const DIGITS: [u32; 10] = [
            0x7050507, 0x2020202, 0x3010203, 0x7030107, 0x4050701, 0x3020103, 0x2020303, 0x3010101,
            0x7070507, 0x3030101,
        ];
        let mask = [0, 0x80808080, 0xc04080c0][(v / 100) as usize]
            | DIGITS[(v / 10 % 10) as usize] << 3
            | DIGITS[(v % 10) as usize];
        (mask, if self.layout == TEMPO { BLUE } else { ORANGE })
    }
    #[inline(never)]
    fn cell(&self, i: u8) -> u32 {
        let p = &self.project;
        let t = self.track;
        let pattern = self.pattern();
        let selected = self.cursor();
        let [a, b, _rate, _d] = if PRO3 {
            p.patterns[pattern as usize]
        } else {
            DEFAULT_PATTERN
        };
        match self.layout {
            #[cfg(feature = "launchpad-pro-mk3")]
            PROJECTS => {
                let c = self.slots.colors[i as usize];
                if PRO3 && self.feedback > 0 && !self.error {
                    if i == self.destination().unwrap_or(self.slots.current)
                        && (self.animation / 25).is_multiple_of(2)
                    {
                        COLORS[self.slots.save_color as usize]
                    } else {
                        0
                    }
                } else if self.destination() == Some(i) {
                    self.pulse(0, COLORS[self.slots.save_color as usize])
                } else if i == self.player.queued_project && !self.flash() {
                    WHITE
                } else if i == self.slots.current {
                    if self.slots.saving {
                        self.pulse(0, COLORS[self.slots.save_color as usize])
                    } else {
                        WHITE
                    }
                } else if self.clear {
                    0
                } else if c == NONE {
                    0x004d18
                } else {
                    COLORS[c as usize]
                }
            }
            #[cfg(feature = "launchpad-pro-mk3")]
            PATTERNS if i < 32 => {
                let pat = pattern_at(i);
                let track = (pat / 8) as usize;
                if self.copy == [pat, NONE, NONE] {
                    GREEN
                } else if self.held_scene != NONE && self.scene_ms >= 150 {
                    if in_chain(pat % 8, p.scenes[self.held_scene as usize][track]) {
                        RED
                    } else {
                        DIM[track]
                    }
                } else if in_chain(pat % 8, self.player.queued(track)) {
                    if self.flash() {
                        TRACK[track]
                    } else {
                        DIM[track]
                    }
                } else if self.player.pattern(track) == pat {
                    self.pulse(0, TRACK[track])
                } else if in_chain(pat % 8, p.chains[track]) {
                    TRACK[track]
                } else {
                    DIM[track]
                }
            }
            #[cfg(feature = "launchpad-pro-mk3")]
            PATTERNS => {
                if i < 48 {
                    return 0;
                }
                let s = i - 48;
                if self.copy == [32, s, NONE] {
                    GREEN
                } else if self.held_scene == s && self.scene_ms >= 150 {
                    RED
                } else if self.player.queued_scene != NONE
                    && (self.player.scene_start..=self.player.scene_end).contains(&s)
                {
                    if self.flash() { 0x004d00 } else { GREY }
                } else if self.player.scene == s && p.scenes[s as usize] == p.chains {
                    self.pulse(0, GREEN)
                } else if self.player.scene == s && self.player.scene_start != self.player.scene_end
                {
                    self.pulse(GREY, WHITE)
                } else if self.player.scene != NONE
                    && self.player.scene_start != self.player.scene_end
                    && (self.player.scene_start..=self.player.scene_end).contains(&s)
                {
                    0x004d00
                } else {
                    GREY
                }
            }

            SETTINGS => match i {
                5..=7 => {
                    if i - 5 == p.tracks[t][1] {
                        0xffff00
                    } else {
                        0x4d4d00
                    }
                }
                0..=3 | 8..=11 => match p.tracks[t][1] {
                    2 if i == 0 || i == 3 => 0,
                    1 if i.is_multiple_of(8) => ROOT[t],
                    2 if i == 8 => ROOT[t],
                    _ => TRACK[t],
                },
                16..=31 => match super::super::note::piano_key(pad(i)) {
                    Some(k) if k == p.root => 0xdf1cff,
                    Some(k)
                        if super::super::note::sequencer_scale(p.scale)
                            .iter()
                            .any(|&v| v == (k + 12 - p.root) % 12) =>
                    {
                        0x4dbeff
                    }
                    Some(_) => 0x3d3d3d,
                    None => 0,
                },
                32..=47 => {
                    if i - 32 == p.scale {
                        0xdfdf6d
                    } else {
                        0x002d3d
                    }
                }
                48..=63 => {
                    if i - 48 == self.channel() {
                        TRACK[t]
                    } else if let Some(other) = p.tracks.iter().rposition(|v| v[0] == i - 48) {
                        DIM[other]
                    } else {
                        GREY
                    }
                }
                _ => 0,
            },
            _ if i < 32 => {
                if PRO3 && self.layout == PATTERN && i == if self.shift { a } else { b } {
                    return PEACH;
                }
                if self.copy == [pattern, i, NONE] {
                    return GREEN;
                }
                if self.held_step != NONE
                    && self.held_ms >= 300
                    && p.notes(pattern, self.held_step)
                        .iter()
                        .any(|e| (i.wrapping_sub(self.held_step) & 31) * 6 < e[4])
                {
                    return self.pulse(0x004d00, GREEN);
                }
                let notes = p.notes(pattern, i);
                if self.held_step == i
                    || self.held_micro != NONE && i == selected
                    || !notes.is_empty() && self.note_ms >= 300 && self.chord_assigned(i, NONE)
                {
                    return RED;
                }
                let outside = (i.wrapping_sub(a) & 31) >= player::length(a, b);
                let color = match (outside, notes.is_empty()) {
                    (true, true) => 0,
                    (true, false) => 0x4d0000,
                    (false, true) => DARK,
                    (false, false) => BLUE,
                };
                if self.player.playing && self.player.step(t) == i {
                    WHITE
                } else if !self.player.playing && i == selected {
                    self.pulse(color, WHITE)
                } else {
                    color
                }
            }
            #[cfg(feature = "launchpad-pro-mk3")]
            PATTERN if i < 48 => match i {
                32..=39 => {
                    if i - 32 == _rate {
                        0xffa220
                    } else {
                        0x4d2d08
                    }
                }
                44..=47 => {
                    if i - 44 == _d {
                        0xff75be
                    } else {
                        0x4d2039
                    }
                }
                _ => 0,
            },
            VELOCITY | PROBABILITY | MUTATION if i < 48 => {
                let events = p.notes(pattern, selected);
                let Some(_e) = events.first() else {
                    return 0;
                };
                let k = (i - 32) as usize;
                match self.layout {
                    VELOCITY => {
                        let mut bright = true;
                        let mut lit = false;
                        for e in events {
                            let on = k * 8 < e[3] as usize;
                            bright &= on;
                            lit |= on;
                        }
                        let shade = k.min(4) + k.saturating_sub(11);
                        if lit {
                            VELOCITIES[shade][bright as usize]
                        } else {
                            0
                        }
                    }
                    #[cfg(feature = "launchpad-pro-mk3")]
                    PROBABILITY | MUTATION => {
                        let (level, colors) = if self.layout == PROBABILITY {
                            (_e[5] & 7, &CHANCE)
                        } else {
                            (_e[5] >> 3, &MUTATIONS)
                        };
                        if k <= level as usize { colors[k] } else { 0 }
                    }
                    _ => 0,
                }
            }
            MICRO if i < 48 => {
                let m = i - 32;
                if m >= 6 {
                    0
                } else if self.copy == [pattern, selected, m] {
                    GREEN
                } else if self.held_micro == m {
                    RED
                } else if p.notes(pattern, selected).iter().any(|e| e[1] >> 5 == m) {
                    if self.note_ms >= 300 && self.chord_assigned(selected, m) {
                        RED
                    } else {
                        PEACH
                    }
                } else {
                    0x4d351c
                }
            }
            _ => {
                let n = self.pitch(i);
                if n == NONE {
                    0
                } else if (self.held_step != NONE || self.held_micro != NONE)
                    && self.assigned(n, selected, self.held_micro)
                {
                    RED
                } else if self.held.contains(&n)
                    || self.input.sounding(n)
                    || self.player.sounding(t, n)
                {
                    WHITE
                } else if p.tracks[t][1] != 0 && n % 12 == p.root {
                    ROOT[t]
                } else {
                    TRACK[t]
                }
            }
        }
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    fn flash(&self) -> bool {
        self.player.beat % 24 >= 12
    }
    #[inline(never)]
    pub fn draw(&self) {
        let numeric = matches!(self.layout, TEMPO | SWING);
        let (mut mask, ink) = if numeric { self.number() } else { (0, 0) };
        for i in 0..64 {
            let c = if numeric {
                let lit = mask >> 31;
                mask <<= 1;
                if lit == 0 {
                    0
                } else if (2..5).contains(&(i % 8)) {
                    WHITE
                } else {
                    ink
                }
            } else {
                self.cell(i)
            };
            if PRO3 {
                led::set_raw(pad(i), c);
            } else {
                led::set(pad(i), c);
            }
        }
        use controls::{Action::*, buttons};
        if PRO3 {
            for i in [102, 104, 106, 108] {
                led::set_raw(i, 0);
            }
            for i in 94..=96 {
                led::set_raw(
                    i,
                    if self.shift {
                        AMBER
                    } else if self.layout == SETTINGS && i != 96 {
                        0x244d24
                    } else {
                        GREY
                    },
                );
            }
        }
        for binding in buttons() {
            let k = binding.0;
            let action = self.action(binding);
            let c = match action {
                Off if PRO3
                    && !self.shift
                    && matches!((k, self.layout), (7, TEMPO) | (8, SWING)) =>
                {
                    self.pulse(DARK, ACTIVE)
                }
                Off => 0,
                Shift => {
                    if self.shift {
                        AMBER
                    } else {
                        GREY
                    }
                }
                #[cfg(not(feature = "launchpad-pro-mk3"))]
                Play if self.feedback != 0 && !self.player.playing => {
                    if self.error {
                        RED
                    } else {
                        GREEN
                    }
                }
                Play => {
                    if PRO3 && self.shift && self.player.playing {
                        0
                    } else if self.shift {
                        AMBER
                    } else if self.player.playing {
                        ACTIVE
                    } else {
                        DARK
                    }
                }
                Record => {
                    if self.record {
                        RED
                    } else {
                        DARK
                    }
                }
                #[cfg(feature = "launchpad-pro-mk3")]
                Print => {
                    let on = if self.printer.feedback > 0 {
                        (self.printer.feedback / 65).is_multiple_of(2)
                    } else {
                        self.printer.held
                    };
                    if self.layout == PATTERNS {
                        if on { ACTIVE } else { DARK }
                    } else if on {
                        TRACK[self.track]
                    } else {
                        DIM[self.track]
                    }
                }
                #[cfg(feature = "launchpad-pro-mk3")]
                Track(t) if self.printer.feedback > 0 => {
                    let i = t as usize;
                    if i != self.printer.track {
                        0
                    } else if (self.printer.feedback / 65).is_multiple_of(2) {
                        DIM[i]
                    } else {
                        TRACK[i]
                    }
                }
                #[cfg(feature = "launchpad-pro-mk3")]
                Track(t) if self.printer.held => self.pulse(0, TRACK[t as usize]),
                RecordQuantize => record_quantize(self.unquantized),
                Clear => {
                    if self.clear {
                        RED
                    } else {
                        DARK
                    }
                }
                Duplicate => {
                    if self.duplicate {
                        GREEN
                    } else {
                        DARK
                    }
                }
                Mute | Solo => {
                    if self.mixer == action {
                        BLUE
                    } else {
                        GREY
                    }
                }
                Arrow(i) => {
                    let [_, kind, base] = self.project.tracks[self.track];
                    if !self.can_scroll(i, kind, base) {
                        0
                    } else if self.arrow_key == k {
                        WHITE
                    } else if self.layout == TEMPO {
                        BLUE
                    } else if self.layout == SWING {
                        ORANGE
                    } else {
                        DIM[self.track]
                    }
                }
                Track(t) => {
                    let i = t as usize;
                    if self.mixer == Mute && (!PRO3 || self.layout != SETTINGS) {
                        if self.player.mute & (1 << t) == 0 {
                            BLUE
                        } else {
                            GREY
                        }
                    } else if self.mixer == Solo {
                        if self.player.solo & (1 << t) != 0 {
                            AMBER
                        } else {
                            GREY
                        }
                    } else if i == self.track
                        && !overview(self.layout)
                        && !matches!(self.layout, TEMPO | SWING)
                    {
                        TRACK[i]
                    } else {
                        DIM[i]
                    }
                }
                #[cfg(feature = "launchpad-pro-mk3")]
                View(PROJECTS) if self.feedback != 0 => {
                    if self.error {
                        RED
                    } else if !(self.animation / 25).is_multiple_of(2) {
                        0
                    } else {
                        GREEN
                    }
                }
                #[cfg(feature = "launchpad-pro-mk3")]
                View(PROJECTS) if self.slots.saving => self.pulse(0, WHITE),
                #[cfg(feature = "launchpad-pro-mk3")]
                View(PROJECTS) if self.destination().is_some() => self.pulse(DARK, GREEN),
                #[cfg(feature = "launchpad-pro-mk3")]
                View(PROJECTS) if self.shift => AMBER,
                View(_) if self.shift && binding.1 != binding.2 => AMBER,
                View(STEPS) if PRO3 && k == 97 => match self.layout {
                    SETTINGS => self.pulse(0x244d24, 0x82ff82),
                    TEMPO | SWING => 0x244d24,
                    _ => 0x82ff82,
                },
                #[cfg(feature = "launchpad-pro-mk3")]
                View(PROJECTS) if self.layout == SETTINGS => GREY,
                View(STEPS) if (STEPS..=MICRO).contains(&self.layout) => ACTIVE,
                View(page) if page == STEPS || overview(page) => {
                    if page == self.layout {
                        ACTIVE
                    } else {
                        DARK
                    }
                }
                View(page) => {
                    if page == self.layout {
                        ROOT[self.track]
                    } else {
                        DIM[self.track]
                    }
                }
            };
            led::set_raw(k, c);
        }
        #[cfg(feature = "launchpad-pro-mk3")]
        if self.slots.saving && self.layout == PROJECTS {
            for (i, c) in COLORS.into_iter().enumerate() {
                led::set_raw(101 + i as u8, self.pulse(0, c));
            }
        }
    }
}
