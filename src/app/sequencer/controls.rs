// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

//! Physical CoreFW addresses. Each binding drives both input and its LED.
//! The Live page keys on Pro MK3 still pass through DawApp's navigation.
use super::super::daw::navigation::SEQUENCER_TICKS;
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Off,
    Shift,
    Play,
    Record,
    RecordQuantize,
    #[cfg(feature = "launchpad-pro-mk3")]
    Print,
    Clear,
    Duplicate,
    Mute,
    Solo,
    Arrow(u8),
    Track(u8),
    View(u8),
}
use Action::*;

pub(super) type Binding = (u8, Action, Action);
const fn key(k: u8, action: Action) -> Binding {
    (k, action, action)
}

// Pro MK3 User Guide §9. The right edge follows firmware 483.
const SCENES: &[Binding] = &[
    #[cfg(feature = "launchpad-pro-mk3")]
    key(89, View(PATTERNS)),
    key(79, View(STEPS)),
    #[cfg(feature = "launchpad-pro-mk3")]
    key(69, View(PATTERN)),
    key(59, View(VELOCITY)),
    #[cfg(feature = "launchpad-pro-mk3")]
    key(49, View(PROBABILITY)),
    #[cfg(feature = "launchpad-pro-mk3")]
    key(39, View(MUTATION)),
    key(29, View(MICRO)),
];

const PRO_MK3: &[Binding] = &[
    key(90, Shift),
    key(80, Arrow(0)),
    key(70, Arrow(1)),
    key(91, Arrow(2)),
    key(92, Arrow(3)),
    (97, View(STEPS), View(SETTINGS)),
    #[cfg(feature = "launchpad-pro-mk3")]
    key(98, View(PROJECTS)),
    key(60, Clear),
    key(50, Duplicate),
    (40, Off, RecordQuantize),
    key(20, Play),
    #[cfg(feature = "launchpad-pro-mk3")]
    key(19, Print),
    key(10, Record),
    key(2, Mute),
    (7, Off, View(TEMPO)),
    (8, Off, View(SWING)),
    key(101, Track(0)),
    key(103, Track(1)),
    key(105, Track(2)),
    key(107, Track(3)),
];

pub(super) fn buttons() -> impl Iterator<Item = &'static Binding> {
    PRO_MK3.iter().chain(SCENES)
}

impl Sequencer {
    pub(super) fn action(&self, &(_, normal, shifted): &Binding) -> Action {
        #[cfg(feature = "launchpad-pro-mk3")]
        {
            if normal == Print
                && (!self.printer.enabled || !matches!(self.layout, STEPS..=MICRO | PATTERNS))
            {
                return Off;
            }
            if self.shift && normal == shifted && !matches!(normal, Shift | Play | View(PROJECTS)) {
                return Off;
            }
            if self.layout == SETTINGS && self.shift && normal == View(PROJECTS) {
                return Off;
            }
            if self.layout == SETTINGS
                && !matches!(normal, Shift | Track(_) | View(PROJECTS))
                && shifted != View(SETTINGS)
            {
                return Off;
            }
            if matches!(normal, Arrow(_)) && matches!(self.layout, PATTERNS | PROJECTS)
                || matches!(normal, Clear | Duplicate)
                    && matches!(self.layout, PATTERN | TEMPO | SWING)
                || normal == Duplicate && self.layout == PROJECTS
            {
                return Off;
            }
        }
        if self.shift || (self.mixer != Off && matches!(shifted, Track(_))) {
            shifted
        } else {
            normal
        }
    }

    fn track_button(&mut self, t: u8) {
        #[cfg(feature = "launchpad-pro-mk3")]
        if self.printer.held {
            self.printer
                .start(self.selected_chain(t as usize), t as usize);
            return;
        }
        let mask = 1 << t;
        match if self.layout == SETTINGS && PRO3 {
            Off
        } else {
            self.mixer
        } {
            Mute => self.player.mute ^= mask,
            Solo => self.player.solo ^= mask,
            _ => {
                self.view(
                    if overview(self.layout) || matches!(self.layout, TEMPO | SWING) {
                        STEPS
                    } else {
                        self.layout
                    },
                    t as usize,
                );
                return;
            }
        }
        self.mix_used = true;
        for i in 0..4 {
            if !self.player.audible(i) {
                self.player.silence(i);
            }
        }
    }

    pub(super) fn control(&mut self, k: u8, down: bool) {
        // The even Track Select keys have no normal sequencer binding.
        #[cfg(feature = "launchpad-pro-mk3")]
        if down && self.slots.saving && self.layout == PROJECTS && (101..=108).contains(&k) {
            self.slots.save_color = k - 101;
            return;
        }
        let Some(binding) = buttons().find(|b| b.0 == k) else {
            return;
        };
        let action = self.action(binding);
        if action == Shift {
            self.shift = down;
            return;
        }
        // Release the physical key even when Shift was lifted first.
        if !down {
            #[cfg(feature = "launchpad-pro-mk3")]
            if k == 19 {
                self.printer.held = false;
            }
            if self.arrow_key == k {
                self.arrow_key = 0;
                self.repeat = 0;
            }
            if self.edit_key == k {
                self.clear = false;
                self.duplicate = false;
                self.copy = [NONE; 3];
            }
            if k == self.record_key {
                self.record_key = 0;
                if self.record && self.record_ms >= SEQUENCER_TICKS {
                    self.end_recording();
                    self.record = false;
                }
            }
            if self.mix_key == k {
                self.mix_key = 0;
                if self.mix_used || self.mix_ms >= SEQUENCER_TICKS {
                    self.mixer = self.previous_mix;
                    #[cfg(feature = "launchpad-pro-mk3")]
                    if self.held_scene != NONE {
                        self.release();
                    }
                }
            }
            return;
        }
        #[cfg(feature = "launchpad-pro-mk3")]
        if self.slots.saving {
            if action == View(PROJECTS) {
                self.save(self.destination().unwrap_or(self.slots.current));
                return;
            }
            self.slots.saving = false;
        }
        match action {
            #[cfg(feature = "launchpad-pro-mk3")]
            View(PROJECTS) if self.shift => {
                self.slots.saving = true;
                self.slots.save_color = self.project.color;
            }
            View(page) => {
                #[cfg(feature = "launchpad-pro-mk3")]
                {
                    self.repeat_layout = matches!(k, 7 | 8 | 79 | 89 | 98);
                    // Reopening Steps, Patterns or Projects latches Mute
                    // just like changing pages, even if the layout ID repeats.
                    if self.repeat_layout {
                        self.mix_key = 0;
                    }
                }
                let next = if PRO3 && k == 97 && !self.shift {
                    self.last_page
                } else if self.layout == page && (!PRO3 || (VELOCITY..=MICRO).contains(&page)) {
                    STEPS
                } else {
                    page
                };
                if next != self.layout {
                    self.view(next, self.track);
                } else if PRO3 && k == 89 {
                    self.release();
                }
            }
            Play if self.player.playing && self.shift => {}
            Play if self.player.playing => {
                if self.player.external && !self.player.locked() {
                    realtime(0xfc);
                }
                self.stop();
            }
            Play => {
                self.preview_off();
                self.player.start(&mut self.project, self.shift, false);
            }
            Record => {
                self.end_recording();
                self.record = !self.record;
                self.record_ms = 0;
                self.record_key = k;
            }
            #[cfg(feature = "launchpad-pro-mk3")]
            Print => {
                if self.layout == PATTERNS {
                    self.printer.held = true;
                } else {
                    self.printer
                        .start(self.selected_chain(self.track), self.track);
                }
            }
            RecordQuantize => {
                self.unquantized = !self.unquantized;
                // Save at the next idle tick. A take must never wait for flash.
                #[cfg(feature = "launchpad-pro-mk3")]
                if self.settle == 0 {
                    self.settle = 1;
                }
            }
            Mute | Solo => {
                self.previous_mix = self.mixer;
                self.mixer = if self.mixer == action { Off } else { action };
                self.mix_key = k;
                self.mix_used = false;
                self.mix_ms = 0;
            }
            Clear | Duplicate => {
                self.edit_key = k;
                self.clear = action == Clear;
                self.duplicate = action == Duplicate;
                self.copy = [NONE; 3];
            }
            Arrow(i) => {
                let [_, kind, base] = self.project.tracks[self.track];
                if !self.can_scroll(i, kind, base) {
                    return;
                }
                self.arrow_key = k;
                if matches!(self.layout, TEMPO | SWING) {
                    self.repeats = 0;
                    self.repeat = 500;
                }
                self.arrow(i);
            }
            Track(t) => self.track_button(t),
            _ => {}
        }
    }
}
