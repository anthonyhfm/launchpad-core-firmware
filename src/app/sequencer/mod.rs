// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

//! Launchpad Pro MK3 User Guide §9, pp. 33–51. Surface indices are decimal.
//! View numbers follow Programmer's Reference p. 7 only on the Pro MK3 wire.
mod colors;
#[cfg(feature = "launchpad-pro-mk3")]
mod controls;
mod input;
#[cfg(not(feature = "launchpad-pro-mk3"))]
mod lite;
mod player;
#[cfg(feature = "launchpad-pro-mk3")]
mod print;
mod project;
mod record;
#[cfg(feature = "launchpad-pro-mk3")]
mod render;
#[cfg(feature = "launchpad-pro-mk3")]
mod transfer;
#[cfg(not(feature = "launchpad-pro-mk3"))]
pub(super) use project::Transfer;
#[cfg(feature = "launchpad-pro-mk3")]
use transfer::Request;
#[cfg(feature = "launchpad-pro-mk3")]
pub(super) use transfer::Transfer;

use super::{AftertouchEvent, App, MidiEvent, MidiPort, SurfaceEvent};
use crate::{driver, sys::led, utils::device::is_grid};
#[cfg(feature = "launchpad-pro-mk3")]
use controls::Action;
use player::Player;
#[cfg(feature = "launchpad-pro-mk3")]
use project::DEFAULT_PATTERN;
use project::{NONE, Project};
const PRO3: bool = cfg!(feature = "launchpad-pro-mk3");
#[cfg(feature = "launchpad-pro-mk3")]
const SETTINGS: u8 = 6;
#[cfg(feature = "launchpad-pro-mk3")]
const STEPS: u8 = 7;
#[cfg(feature = "launchpad-pro-mk3")]
const VELOCITY: u8 = 8;
#[cfg(feature = "launchpad-pro-mk3")]
const PATTERN: u8 = 9;
#[cfg(feature = "launchpad-pro-mk3")]
const PROBABILITY: u8 = 10;
#[cfg(feature = "launchpad-pro-mk3")]
const MUTATION: u8 = 11;
#[cfg(feature = "launchpad-pro-mk3")]
const MICRO: u8 = 12;
#[cfg(feature = "launchpad-pro-mk3")]
const PROJECTS: u8 = 13;
#[cfg(feature = "launchpad-pro-mk3")]
const PATTERNS: u8 = 14;
#[cfg(feature = "launchpad-pro-mk3")]
const TEMPO: u8 = 15;
#[cfg(feature = "launchpad-pro-mk3")]
const SWING: u8 = 16;

// These views select a whole set of patterns rather than an individual track.
#[cfg(feature = "launchpad-pro-mk3")]
fn overview(page: u8) -> bool {
    match page {
        PATTERNS => true,
        #[cfg(feature = "launchpad-pro-mk3")]
        PROJECTS => true,
        _ => false,
    }
}

// 483 starts the red preview at about 150 ms. Its pad release takes
// about 12 ms longer than its attack, so physical taps end at about
// 137 ms. Allow for the Pro MK3 debounce.
#[cfg(feature = "launchpad-pro-mk3")]
const SCENE_TAP_TICKS: u16 = 149;

#[inline(never)]
fn send(ch: u8, n: u8, v: u8) {
    output(&[if v == 0 { 0x80 } else { 0x90 } | ch, n, v]);
}
#[inline(never)]
fn realtime(status: u8) {
    #[cfg(feature = "launchpad-pro-mk3")]
    if !crate::sys::settings::with(|s| s.midi.transmit_clock) {
        return;
    }
    output(&[status]);
}
#[cfg(feature = "launchpad-pro-mk3")]
use super::live_midi::sequence as output;
#[cfg(not(feature = "launchpad-pro-mk3"))]
fn output(msg: &[u8]) {
    driver::send_midi(MidiPort::Midi, msg);
    #[cfg(feature = "launchpad-pro")]
    driver::send_midi(MidiPort::Din, msg);
}
// A pattern chain stores its endpoints in two nibbles.
#[cfg(feature = "launchpad-pro-mk3")]
fn extend_chain(old: u8, held: bool, n: u8) -> u8 {
    if held {
        (n.min(old >> 4) << 4) | n.max(old & 7)
    } else {
        n * 17
    }
}
fn grid_index(pad: u8) -> u8 {
    (8 - pad / 10) * 8 + pad % 10 - 1
}
#[cfg(feature = "launchpad-pro-mk3")]
fn pattern_at(i: u8) -> u8 {
    (i % 8 / 2) * 8 + i / 8 * 2 + i % 2
}
#[cfg(feature = "launchpad-pro-mk3")]
struct Slots {
    current: u8,
    remembered: u8,
    colors: [u8; 64],
    saving: bool,
    save_color: u8,
    delay: u8,
    pending_downbeat: bool,
    request: Request,
    active: Request,
}

// Keep the small surface state at low offsets and the project pool last.
#[repr(C)]
pub struct Sequencer {
    #[cfg(feature = "launchpad-pro-mk3")]
    pub layout: u8,
    #[cfg(feature = "launchpad-pro-mk3")]
    pub last_page: u8,
    #[cfg(not(feature = "launchpad-pro-mk3"))]
    mute_key: bool,
    shift: bool,
    clear: bool,
    #[cfg(feature = "launchpad-pro-mk3")]
    duplicate: bool,
    #[cfg(feature = "launchpad-pro-mk3")]
    copy: [u8; 3],
    #[cfg(feature = "launchpad-pro-mk3")]
    mixer: Action,
    #[cfg(feature = "launchpad-pro-mk3")]
    mix_key: u8,
    #[cfg(feature = "launchpad-pro-mk3")]
    mix_ms: u16,
    #[cfg(feature = "launchpad-pro-mk3")]
    mix_used: bool,
    #[cfg(feature = "launchpad-pro-mk3")]
    edit_key: u8,
    unquantized: bool,
    selected: [u8; 4],
    held_step: u8,
    #[cfg(feature = "launchpad-pro-mk3")]
    held_ms: u16,
    #[cfg(feature = "launchpad-pro-mk3")]
    held_micro: u8,
    #[cfg(feature = "launchpad-pro-mk3")]
    held_patterns: [u8; 4],
    #[cfg(feature = "launchpad-pro-mk3")]
    held_scenes: u16,
    #[cfg(feature = "launchpad-pro-mk3")]
    lower_pads: u16,
    #[cfg(feature = "launchpad-pro-mk3")]
    held_scene: u8,
    #[cfg(feature = "launchpad-pro-mk3")]
    scene_modified: bool,
    pub track: usize,
    #[cfg(feature = "launchpad-pro-mk3")]
    slots: Slots,
    #[cfg(not(feature = "launchpad-pro-mk3"))]
    autosave: project::Autosave,
    #[cfg(not(feature = "launchpad-pro-mk3"))]
    save_pending: bool,
    #[cfg(feature = "launchpad-pro-mk3")]
    settle: u16,
    #[cfg(feature = "launchpad-pro-mk3")]
    pending_settings: bool,
    #[cfg(feature = "launchpad-pro-mk3")]
    animation: u16,
    #[cfg(feature = "launchpad-pro-mk3")]
    scene_ms: u16,
    #[cfg(feature = "launchpad-pro-mk3")]
    repeats: u8,
    #[cfg(feature = "launchpad-pro-mk3")]
    repeat: u16,
    #[cfg(feature = "launchpad-pro-mk3")]
    arrow_key: u8,
    feedback: u16,
    error: bool,
    record: bool,
    #[cfg(feature = "launchpad-pro-mk3")]
    record_key: u8,

    #[cfg(feature = "launchpad-pro-mk3")]
    record_ms: u16,
    #[cfg(feature = "launchpad-pro-mk3")]
    previous_mix: Action,
    #[cfg(feature = "launchpad-pro-mk3")]
    pub repeat_layout: bool,
    #[cfg(feature = "launchpad-pro-mk3")]
    pub live_changed: bool,
    held: [u8; 32],
    preview: [u8; 8],
    #[cfg(feature = "launchpad-pro-mk3")]
    preview_ms: u8,
    #[cfg(feature = "launchpad-pro-mk3")]
    note_ms: u16,
    recorder: record::Recorder,
    player: Player,
    input: input::Input,
    project: Project,
    #[cfg(feature = "launchpad-pro-mk3")]
    printer: print::Printer,
    #[cfg(feature = "launchpad-pro-mk3")]
    queued: Project,
}
impl Sequencer {
    pub const NEW: Self = Self {
        project: Project::ZERO,
        player: Player::ZERO,
        #[cfg(feature = "launchpad-pro-mk3")]
        printer: print::Printer::NEW,
        #[cfg(feature = "launchpad-pro-mk3")]
        queued: Project::ZERO,
        #[cfg(feature = "launchpad-pro-mk3")]
        layout: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        last_page: 0,
        track: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        slots: Slots {
            current: 0,
            remembered: 0,
            colors: [0; 64],
            saving: false,
            save_color: 0,
            delay: 0,
            pending_downbeat: false,
            request: Request::Idle,
            active: Request::Idle,
        },
        #[cfg(not(feature = "launchpad-pro-mk3"))]
        autosave: project::Autosave::NEW,
        #[cfg(not(feature = "launchpad-pro-mk3"))]
        save_pending: false,
        #[cfg(feature = "launchpad-pro-mk3")]
        settle: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        pending_settings: false,
        #[cfg(feature = "launchpad-pro-mk3")]
        animation: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        scene_ms: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        repeats: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        repeat: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        arrow_key: 0,
        feedback: 0,
        error: false,
        record: false,
        #[cfg(feature = "launchpad-pro-mk3")]
        record_key: 0,

        #[cfg(feature = "launchpad-pro-mk3")]
        record_ms: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        previous_mix: Action::Off,
        #[cfg(feature = "launchpad-pro-mk3")]
        repeat_layout: false,
        #[cfg(feature = "launchpad-pro-mk3")]
        live_changed: false,
        recorder: record::Recorder::NEW,
        input: input::Input::NEW,
        #[cfg(not(feature = "launchpad-pro-mk3"))]
        mute_key: false,
        shift: false,
        clear: false,
        #[cfg(feature = "launchpad-pro-mk3")]
        duplicate: false,
        #[cfg(feature = "launchpad-pro-mk3")]
        copy: [0; 3],
        #[cfg(feature = "launchpad-pro-mk3")]
        mixer: Action::Off,
        #[cfg(feature = "launchpad-pro-mk3")]
        mix_key: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        mix_ms: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        mix_used: false,
        #[cfg(feature = "launchpad-pro-mk3")]
        edit_key: 0,
        unquantized: false,
        selected: [0; 4],
        held_step: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        held_ms: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        held_micro: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        held_patterns: [0; 4],
        #[cfg(feature = "launchpad-pro-mk3")]
        held_scenes: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        lower_pads: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        held_scene: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        scene_modified: false,
        held: [0; 32],
        preview: [0; 8],
        #[cfg(feature = "launchpad-pro-mk3")]
        preview_ms: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        note_ms: 0,
    };
    #[cfg(feature = "launchpad-pro-mk3")]
    pub fn capture(&mut self, note: &super::note::NoteApp, masters: &[u8; 8]) {
        self.project.root = note.root;
        self.project.scale = note.scale as u8;
        let prefs = &mut self.project.live;
        prefs[0] = note.config.channel;
        prefs[1] = note.scale_only as u8;
        prefs[2..4].copy_from_slice(&note.width);
        prefs[4..].copy_from_slice(masters);
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    pub fn restore(&mut self, note: &mut super::note::NoteApp, masters: &mut [u8; 8]) {
        self.live_changed = false;
        note.root = self.project.root;
        note.scale = self.project.scale as usize;
        let prefs = &self.project.live;
        note.set_channel(prefs[0] as usize);
        note.scale_only = prefs[1] != 0;
        note.width.copy_from_slice(&prefs[2..4]);
        masters.copy_from_slice(&prefs[4..]);
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    pub fn mute_layer(&self) -> u8 {
        (self.layout != SETTINGS && self.mixer == Action::Mute) as u8
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    pub fn set_mute_layer(&mut self, mute: bool) {
        self.mixer = if mute { Action::Mute } else { Action::Off };
        self.mix_key = 0;
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    pub fn busy(&self) -> bool {
        // The 483 accepts debounced key-down events during the last
        // part of the save animation. The LEDs finish independently.
        self.printer.busy()
            || self.feedback > 13 && !self.error
            || !matches!(self.slots.request, Request::Idle | Request::Remember(_))
            || self.reading()
            || matches!(self.slots.active, Request::Clear(_))
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    pub fn enable_print(&mut self, enabled: bool) {
        if !enabled {
            self.printer = print::Printer::NEW;
        }
        self.printer.enabled = enabled;
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    pub fn blur(&mut self) {
        self.leave_surface();
        self.release_input(self.channel());
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    pub(super) fn leave_surface(&mut self) {
        self.release();
        #[cfg(feature = "launchpad-pro-mk3")]
        {
            self.lower_pads = 0;
        }
        self.shift = false;
        self.edit_key = 0;
        self.record_key = 0;
        self.duplicate = false;
        self.clear = false;
        self.copy = [NONE; 3];
        self.mix_key = 0;
    }
    // Keep the large constant initializer zero-filled so it compiles to
    // memset instead of embedding the entire empty event pool in flash.
    #[inline(never)]
    pub fn init(&mut self) {
        #[cfg(feature = "launchpad-pro-mk3")]
        {
            self.unquantized = crate::sys::settings::with(|s| s.midi.unquantized);
        }
        #[cfg(feature = "launchpad-pro-mk3")]
        {
            self.layout = STEPS;
            self.last_page = STEPS;
        }
        #[cfg(feature = "launchpad-pro-mk3")]
        {
            self.slots.current = NONE;
        }
        #[cfg(feature = "launchpad-pro-mk3")]
        {
            self.copy = [NONE; 3];
            self.animation = 600;
        }
        self.held.fill(NONE);
        self.preview.fill(NONE);
        #[cfg(feature = "launchpad-pro-mk3")]
        self.release();
        self.held_step = NONE;
        self.player = Player::NEW;
        self.project.init();
        self.player.reset(&self.project);
    }
    fn pattern(&self) -> u8 {
        self.player.pattern(self.track)
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    fn cursor(&self) -> u8 {
        if self.player.playing && self.held_step == NONE && self.held_micro == NONE {
            self.player.step(self.track)
        } else {
            self.selected[self.track]
        }
    }
    fn channel(&self) -> u8 {
        self.project.tracks[self.track][0]
    }
    fn pitch(&self, i: u8) -> u8 {
        let [_, kind, base] = self.project.tracks[self.track];
        let row = (63 - i) / 8;
        let x = i % 8;
        let root = self.project.root;
        let n = match kind {
            0 if x < 4 => base + 4 * row + x,
            1 => {
                let scale = super::note::sequencer_scale(self.project.scale);
                let d = if x as usize == scale.len() {
                    12
                } else if let Some(&v) = scale.get(x as usize) {
                    v
                } else {
                    return NONE;
                };
                base.wrapping_add(root + 12 * row + d)
            }
            2 => {
                let key = if x == 7 && row.is_multiple_of(2) {
                    12
                } else if let Some(key) = super::note::piano_key(51 + 10 * (row % 2) + x) {
                    key
                } else {
                    return NONE;
                };
                base + root + 12 * (row / 2) + key
            }
            _ => return NONE,
        };
        if n < 128 { n } else { NONE }
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    fn preview_off(&mut self) {
        self.release_preview(8);
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    fn release_preview(&mut self, voices: usize) {
        self.preview_ms = 0;
        for i in 0..voices {
            let n = core::mem::replace(&mut self.preview[i], NONE);
            if n != NONE {
                self.pad_voice(n, 0);
            }
        }
    }
    // note() transfers a pitch to the last pad that played it. There
    // is at most one owner in held, including across transpositions.
    #[cfg(feature = "launchpad-pro-mk3")]
    fn release_pad(&mut self, k: usize) -> Option<u8> {
        let n = core::mem::replace(&mut self.held[k], NONE);
        if n == NONE || self.input.sounding(n) {
            return None;
        }
        self.finish_take(n);
        Some(n)
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    fn release_notes(&mut self, count: usize) {
        for k in 0..count {
            if let Some(n) = self.release_pad(k) {
                self.pad_voice(n, 0);
            }
        }
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    fn release(&mut self) {
        // Switching pages releases a tapped scene immediately. Holding
        // for its assignment preview or editing the scene cancels launch.
        #[cfg(feature = "launchpad-pro-mk3")]
        if self.layout == PATTERNS && self.held_scene != NONE {
            self.scene_pad(self.held_scene, false);
        }
        self.preview_off();
        self.release_notes(32);
        #[cfg(feature = "launchpad-pro-mk3")]
        {
            self.printer.held = false;
        }
        self.arrow_key = 0;
        self.repeat = 0;
        self.held_step = NONE;
        self.held_micro = NONE;
        #[cfg(feature = "launchpad-pro-mk3")]
        {
            self.held_scene = NONE;
            self.held_patterns = [0; 4];
            self.held_scenes = 0;
            self.scene_ms = 0;
            self.scene_modified = false;
            self.slots.saving = false;
        }
    }
    #[cfg(not(feature = "launchpad-pro-mk3"))]
    fn recall(&mut self) {
        match self.autosave.open(&mut self.project) {
            Ok(true) => {
                self.load_arrangement();
                self.player.reset(&self.project);
                self.select_position();
            }
            Ok(false) => {}
            Err(_) => self.feedback(false),
        }
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    pub fn recall(&mut self) {
        if self.slots.current == NONE {
            // Save and Clear update this cache. Opening Projects during
            // playback never needs another flash scan.
            self.slots.remembered = project::catalog(&mut self.slots.colors);
            // The very first read precedes transport and MIDI clocks.
            self.slots.current = self.slots.remembered;
            match self.project.load(self.slots.current) {
                Ok(found) => {
                    self.live_changed = found;
                    self.load_arrangement();
                    self.player.load_project(&self.project, false);
                    self.select_position();
                }
                Err(_) => self.feedback(false),
            }
        }
    }
    // A settings sector erase can take longer than one MIDI Clock.
    #[cfg(feature = "launchpad-pro-mk3")]
    pub(super) fn defer_settings(&mut self) -> bool {
        self.pending_settings = !self.player.idle();
        if self.pending_settings {
            self.settle = 300;
        }
        self.pending_settings
    }
    // Batch rapid slot changes. Never erase a catalog just for the
    // startup location in the middle of playback.
    #[cfg(feature = "launchpad-pro-mk3")]
    pub(super) fn remember(&mut self, _leaving: bool) {
        {
            use crate::sys::settings;
            if settings::with(|s| s.midi.unquantized) != self.unquantized {
                settings::update(|s| s.midi.unquantized = self.unquantized);
                self.pending_settings = true;
            }
        }
        if core::mem::take(&mut self.pending_settings) {
            crate::sys::settings::save();
        }
        if self.slots.current != NONE && self.slots.current != self.slots.remembered {
            if _leaving {
                if project::remember(self.slots.current).is_ok() {
                    self.slots.remembered = self.slots.current;
                }
            } else {
                self.slots.request = Request::Remember(self.slots.current);
            }
        }
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    fn select_slot(&mut self, slot: u8) {
        self.slots.current = slot;
        self.settle = 300;
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    pub fn view(&mut self, layout: u8, track: usize) {
        #[cfg(feature = "launchpad-pro-mk3")]
        self.recall();
        if PRO3 && (layout != self.layout || self.track != track) {
            self.mix_key = 0;
        }
        // Rows shared by both pages keep their held notes. The slider or
        // microstep controls take ownership of just the rows they replace.
        if (STEPS..=MICRO).contains(&layout)
            && (STEPS..=MICRO).contains(&self.layout)
            && self.track == track
        {
            self.release_notes(match layout {
                STEPS => 0,
                _ => 16,
            });
            if layout != MICRO && self.held_micro != NONE {
                self.preview_off();
                self.held_micro = NONE;
            }
        } else {
            self.release();
        }
        if matches!(layout, STEPS..=MICRO | PATTERNS) {
            self.last_page = layout;
        }
        if self.track != track {
            self.release_input(self.channel());
        }
        self.layout = layout;
        self.track = track;
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    pub fn shift(&mut self, down: bool) {
        if down && self.mix_key != 0 {
            self.mix_used = true;
        }
        self.shift = down;
        self.draw();
    }
    fn feedback(&mut self, success: bool) {
        // About 400 ms at 33 RTC ticks per application tick.
        self.feedback = if PRO3 { 397 } else { 400 };
        self.error = !success;
    }
    fn load_arrangement(&mut self) {
        #[cfg(not(feature = "launchpad-pro-mk3"))]
        {
            self.player.mute = self.project.arrangement[3];
        }
        #[cfg(feature = "launchpad-pro-mk3")]
        {
            self.player.solo = 0;
            [
                self.player.scene,
                self.player.scene_start,
                self.player.scene_end,
                self.player.mute,
            ] = self.project.arrangement;
        }
    }
    // A queued selection is already the choice for Print and Save,
    // even while a head is still playing out the previous pattern.
    #[cfg(feature = "launchpad-pro-mk3")]
    fn selected_chain(&self, t: usize) -> u8 {
        match self.player.queued(t) {
            NONE => self.project.chains[t],
            chain => chain,
        }
    }
    fn select_position(&mut self) {
        for t in 0..4 {
            self.selected[t] = self.player.step(t);
        }
    }
    fn stop(&mut self) {
        if self.player.playing {
            self.select_position();
        }
        self.end_recording();
        self.record = false;
        self.player.stop();
        #[cfg(feature = "launchpad-pro-mk3")]
        for op in [&mut self.slots.request, &mut self.slots.active] {
            if matches!(op, Request::Queue(_)) {
                *op = Request::Idle;
            }
        }
        #[cfg(not(feature = "launchpad-pro-mk3"))]
        {
            // Called by both transport Stop and application exit, after
            // the take has closed and all gate releases have been sent.
            self.project.arrangement[3] = self.player.mute;
            self.save_pending = true;
        }
    }
    fn release_input(&mut self, ch: u8) {
        self.finish_take(NONE);
        // 483 releases the pads first, then the external keyboard in
        // input channel order, regardless of which channel plays the track.
        for source in 0..16 {
            for n in self.input.clear(source) {
                self.player.live(ch, n, 0);
            }
        }
    }
    fn pad_voice(&mut self, n: u8, v: u8) {
        if v != 0 {
            self.input.claim(n);
        } else if self.input.sounding(n) {
            return;
        }
        self.player.live(self.channel(), n, v);
    }
    fn finish_take(&mut self, n: u8) {
        if self.record
            && !self
                .recorder
                .finish(&mut self.project, n, self.player.elapsed(), false)
        {
            self.feedback(false);
        }
    }
    fn end_recording(&mut self) {
        if self.record && self.player.playing {
            let end = self
                .player
                .record_position(&self.project, self.track, self.unquantized)
                .3;
            if !self.recorder.finish(&mut self.project, NONE, end, false) {
                self.feedback(false);
            }
        }
    }
    fn recording(&mut self, t: usize, n: u8, v: u8) {
        if !self.record || !self.player.playing {
            return;
        }
        self.finish_take(n);
        if !self
            .recorder
            .attack(&self.project, &self.player, t, self.unquantized, n, v)
        {
            self.feedback(false);
        }
    }
    fn incoming_note(&mut self, ch: u8, key: u8, velocity: u8) {
        // 483 routes the MIDI input through the selected track, including
        // its scale quantizer, irrespective of the incoming channel.
        let t = self.track;
        let n = self.project.midi(t, self.project.relative(t, key));
        if let Some((note, previous)) = self.input.event(ch, key, n, velocity != 0) {
            if previous != NONE {
                self.player.live(self.channel(), previous, 0);
                self.finish_take(previous);
            }
            self.player.live(self.channel(), note, velocity);
            if velocity == 0 {
                self.finish_take(note);
            } else {
                self.recording(t, note, velocity);
            }
        }
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    fn voice(&self, n: u8, s: u8, m: u8) -> Option<usize> {
        self.project
            .notes(self.pattern(), s)
            .iter()
            .find(|e| self.project.matches(e, n, m))
            .map(|e| (e[0] >> 5) as usize)
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    fn assigned(&self, n: u8, s: u8, m: u8) -> bool {
        self.voice(n, s, m).is_some()
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    fn chord_assigned(&self, s: u8, m: u8) -> bool {
        let mut held = false;
        for &n in &self.held {
            if n != NONE {
                if !self.assigned(n, s, m) {
                    return false;
                }
                held = true;
            }
        }
        held
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    fn note(&mut self, i: u8, down: bool, v: u8) {
        let k = (i - 32) as usize;
        let p = self.pattern();
        let s = self.selected[self.track];
        let m = self.held_micro;
        let editing = self.held_step != NONE || m != NONE;
        if !down {
            if let Some(n) = self.release_pad(k) {
                if editing && self.note_ms < 300 && !self.player.playing && self.assigned(n, s, m) {
                    self.audition(n, 0);
                } else {
                    self.pad_voice(n, 0);
                }
            }
            return;
        }
        let n = self.pitch(i);
        if n == NONE {
            return;
        }
        if editing {
            if !self.project.assign(p, s, n, 96, m, true) {
                self.feedback(false);
            } else if let Some(ix) = self.preview.iter().position(|&x| x == n) {
                self.preview[ix] = NONE;
                self.pad_voice(n, 0);
            } else if !self.player.playing && self.assigned(n, s, m) {
                self.audition(n, 96);
            }
        } else {
            if let Some(old) = self.held.iter().position(|&x| x == n) {
                self.held[old] = NONE;
                self.pad_voice(n, 0);
            }
            // The Pro MK3 driver applies the global setting to raw M0
            // samples. Other pressure-sensitive models provide 7-bit input.
            #[cfg(all(feature = "pressure-sensitive", not(feature = "launchpad-pro-mk3")))]
            let v = super::note::NoteApp::velocity(v);
            self.pad_voice(n, v);
            self.held[k] = n;
            self.note_ms = 0;
            self.recording(self.track, n, v);
        }
    }
    // A held key can hand its sounding note to the step preview on release
    // without a second attack. Repeated microsteps do retrigger.
    #[cfg(feature = "launchpad-pro-mk3")]
    fn audition(&mut self, n: u8, v: u8) {
        if n == NONE || self.held.contains(&n) {
            return;
        }
        if let Some(i) = self.preview.iter().position(|&x| x == n) {
            if v == 0 {
                return;
            }
            self.preview[i] = NONE;
            self.pad_voice(n, 0);
        }
        // Release in voice order, including for strummed notes whose
        // microstep or physical release order differs from insertion order.
        let step = self.selected[self.track];
        if let Some(slot) = self.voice(n, step, NONE) {
            let old = core::mem::replace(&mut self.preview[slot], n);
            if old != NONE {
                self.pad_voice(old, 0);
            }
            if v != 0 {
                self.pad_voice(n, v);
            }
        }
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    fn preview_at(&mut self, micro: u8) {
        let p = self.pattern();
        let s = self.selected[self.track];
        let events = self.project.notes(p, s);
        // Keep a small local copy so the sounding set can be changed while
        // iterating without searching the entire pool for every voice.
        let mut notes = [project::EMPTY; 8];
        let len = events.len();
        notes[..len].copy_from_slice(events);
        for e in &notes[..len] {
            if (micro == NONE && e[0] >> 5 < 6) || e[1] >> 5 == micro {
                self.audition(self.project.midi(self.track, e[2]), e[3]);
            }
        }
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    fn preview(&mut self, strum: bool) {
        // On 483 changing velocity or gate retriggers voice slots 1–6.
        // Slots 7 and 8 keep sounding until the held step is released.
        if !strum {
            self.release_preview(6);
        }
        if self.note_ms >= 300 && self.held.iter().any(|&n| n != NONE) {
            return;
        }
        if !self.player.playing {
            if !strum {
                // The retrigger is immediate even for late microsteps.
                self.preview_at(NONE);
            } else if self.held_micro == NONE {
                self.preview_at(0);
                self.preview_ms = 100;
            } else {
                self.preview_at(self.held_micro);
            }
        }
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    fn modify(&mut self, p: u8, s: u8, m: u8) -> bool {
        if self.clear {
            self.project.replace(p, s, m, None);
        } else if self.duplicate {
            if self.copy[0] == NONE {
                self.copy = [p, s, m];
            } else if self.copy[0] < 32
                && (self.copy[1] == NONE) == (s == NONE)
                && (self.copy[2] == NONE) == (m == NONE)
                && !self.project.replace(p, s, m, Some(self.copy))
            {
                self.feedback(false);
            }
        } else {
            return false;
        }
        true
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    fn step(&mut self, i: u8, m: u8, down: bool) {
        if !down {
            if m == NONE && i == self.held_step {
                self.held_step = NONE;
                if self.held_micro == NONE {
                    self.preview_off();
                }
            } else if m != NONE && m == self.held_micro {
                self.held_micro = NONE;
                self.preview_off();
            }
            return;
        }
        let p = self.pattern();
        if PRO3 && self.layout == PATTERN {
            let [a, b, _, _] = &mut self.project.patterns[p as usize];
            if self.shift {
                *a = i
            } else {
                *b = i
            }
            return;
        }
        let modified = self.modify(p, i, m);
        if !modified && m == NONE && self.held_step != NONE && self.held_ms >= 300 {
            let gate = ((i.wrapping_sub(self.held_step) & 31) + 1) * 6;
            for e in self.project.edit(p, self.held_step) {
                e[4] = if gate == 12 && e[4] == 12 { 6 } else { gate };
            }
            self.preview(false);
            return;
        }
        self.preview_off();
        self.selected[self.track] = i;
        // These are independent selectors. Holding a subdivision while
        // moving between steps changes the edit target without auditioning
        // the entire new step. Releasing it leaves a held step editable.
        if m == NONE {
            self.held_step = i;
            self.held_ms = 0;
        } else {
            self.held_micro = m;
        }
        if !modified {
            let m = self.held_micro;
            let remove = self.chord_assigned(i, m);
            for k in 0..32 {
                let n = self.held[k];
                if n != NONE && !self.project.assign(p, i, n, 96, m, remove) {
                    self.feedback(false);
                }
            }
        }
        if m != NONE || self.held_micro == NONE {
            self.preview(true);
        }
    }
    #[inline(never)]
    #[cfg(feature = "launchpad-pro-mk3")]
    fn patterns(&mut self, i: u8, down: bool) {
        if i >= 48 {
            self.scene_pad(i - 48, down);
            return;
        }
        if i >= 32 {
            return;
        }
        let p = pattern_at(i);
        let t = (p / 8) as usize;
        let n = p & 7;
        if !down {
            self.held_patterns[t] &= !(1 << n);
            return;
        }
        if self.modify(p, NONE, NONE) {
            self.player.edit_pattern(p);
            return;
        }

        // Each track extends its own range until its last pad is up.
        // Tapping an interior pad doesn't shorten an existing range.
        let held = self.held_patterns[t] != 0;
        self.held_patterns[t] |= 1 << n;
        if PRO3 && self.held_scene != NONE {
            let chain = &mut self.project.scenes[self.held_scene as usize][t];
            *chain = extend_chain(*chain, held, n);
            self.scene_modified = true;
        } else {
            let chain = extend_chain(self.selected_chain(t), held, n);
            self.player.chain(&mut self.project, t, chain, self.shift);
            if !self.player.playing {
                self.select_position();
            }
        }
    }

    #[cfg(feature = "launchpad-pro-mk3")]
    fn scene_pad(&mut self, s: u8, down: bool) {
        let mask = 1 << s;
        if !down {
            self.held_scenes &= !mask;
            // Changing into Patterns while holding a bottom pad leaves
            // a single release on that page, which 483 treats as a tap.
            if s != self.held_scene && (!PRO3 || self.held_scene != NONE) {
                return;
            }
            self.held_scene = NONE;
            if self.scene_modified || self.scene_ms >= SCENE_TAP_TICKS {
                return;
            }
            self.launch_scene(s, s);
        } else if self.clear || self.duplicate {
            self.scene_modified = true;
            if self.clear {
                self.project.scenes[s as usize] = [0; 4];
            } else if self.copy[0] == NONE {
                self.copy = [32, s, NONE];
            } else if self.copy[0] == 32 {
                self.project.scenes[s as usize] = self.project.scenes[self.copy[1] as usize];
            }
        } else if self.held_scenes == 0 {
            self.held_scenes = mask;
            self.held_scene = s;
            self.scene_ms = 0;
            self.scene_modified = false;
            // Patterns held before a scene are assigned in one gesture,
            // including chains from several tracks.
            for t in 0..4 {
                if self.held_patterns[t] != 0 {
                    self.project.scenes[s as usize][t] = self.selected_chain(t);
                    self.scene_modified = true;
                }
            }
        } else {
            self.held_scenes |= mask;
            let (a, b) = if PRO3 && self.held_scene != NONE {
                (self.held_scene, self.held_scene)
            } else {
                (self.player.scene_start, self.player.scene_end)
            };
            self.held_scene = NONE;
            self.scene_modified = true;
            if s < a || s > b {
                self.launch_scene(s.min(a), s.max(b));
            }
        }
    }

    #[cfg(feature = "launchpad-pro-mk3")]
    fn launch_scene(&mut self, start: u8, end: u8) {
        self.player.scene_start = start;
        self.player.scene_end = end;
        if !self.player.playing {
            self.player.scene(&mut self.project, start);
            self.select_position();
        } else if self.shift {
            self.player.instant_scene(&mut self.project, start);
        } else {
            self.player.queue_scene(&self.project);
        }
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    fn grid(&mut self, pad: u8, down: bool, v: u8) {
        let i = grid_index(pad);
        // A release can cross a temporary view, but it cannot launch a
        // scene in a project loaded after that pad went down.
        #[cfg(feature = "launchpad-pro-mk3")]
        if i >= 48 {
            let mask = 1 << (i - 48);
            if down {
                self.lower_pads |= mask;
            } else {
                if self.layout == PATTERNS && self.lower_pads & mask == 0 {
                    return;
                }
                self.lower_pads &= !mask;
            }
        }
        match self.layout {
            #[cfg(feature = "launchpad-pro-mk3")]
            PROJECTS => {
                if down && self.player.lead_in.is_none() {
                    if self.clear {
                        // Only the white working slot is actionable in 483.
                        if i != self.slots.current {
                            return;
                        }
                        self.clear = false;
                        self.slots.request = Request::Clear(i);
                    } else if self.slots.saving {
                        self.save(i)
                    } else {
                        self.slots.request = if self.player.playing && !self.shift {
                            // The press decides which boundary to use. Reading
                            // the target can take several more MIDI clocks.
                            self.player.queued_project = i;
                            self.slots.pending_downbeat = false;
                            self.slots.delay = if self.slots.colors[i as usize] == NONE {
                                0
                            } else {
                                17
                            };
                            Request::Queue(i)
                        } else {
                            self.player.queued_project = NONE;
                            Request::Open(i)
                        };
                    }
                }
            }
            #[cfg(feature = "launchpad-pro-mk3")]
            PATTERNS => self.patterns(i, down),
            SETTINGS => {
                if down {
                    match i {
                        5..=7 => {
                            self.project.tracks[self.track][1] = i - 5;
                            self.project.tracks[self.track][2] = 36;
                        }
                        16..=31 => {
                            if let Some(root) = super::note::piano_key(pad) {
                                self.project.root = root;
                            }
                        }
                        32..=47 => {
                            self.project.scale = i - 32;
                        }
                        48..=63 => {
                            if self.channel() == i - 48 {
                                return;
                            }
                            self.release_input(self.channel());
                            self.player.silence(self.track);
                            self.project.tracks[self.track][0] = i - 48;
                        }
                        _ => {}
                    }
                }
            }
            TEMPO | SWING => {}
            _ if i < 32 => self.step(i, NONE, down),
            MICRO if i < 38 => self.step(self.cursor(), i - 32, down),
            MICRO if i < 48 => {}
            STEPS => self.note(i, down, v),
            _ if i >= 48 => self.note(i, down, v),
            _ if down => {
                let p = self.pattern();
                if PRO3 && self.layout == PATTERN {
                    let pat = &mut self.project.patterns[p as usize];
                    match i {
                        32..=39 => pat[2] = i - 32,
                        44..=47 => pat[3] = i - 44,
                        _ => {}
                    }
                } else if !self.player.playing || self.held_step != NONE {
                    // The running playhead displays parameters. Only a
                    // physically held step is editable during playback.
                    let selected = self.cursor();
                    for e in self.project.edit(p, selected) {
                        match self.layout {
                            VELOCITY => e[3] = ((i - 31) * 8).min(127),
                            PROBABILITY if PRO3 && i < 40 => e[5] = (e[5] & !7) | (i - 32),
                            MUTATION if PRO3 && i < 40 => e[5] = (e[5] & 7) | ((i - 32) << 3),
                            _ => {}
                        }
                    }
                    if self.held_step != NONE && self.layout == VELOCITY {
                        self.preview(false);
                    }
                }
            }
            _ => {}
        }
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    fn can_scroll(&self, i: u8, kind: u8, base: u8) -> bool {
        if overview(self.layout) || self.layout == SETTINGS {
            return false;
        }
        if self.layout == TEMPO && self.player.synced() {
            return false;
        }
        if matches!(self.layout, TEMPO | SWING) {
            return i < 2;
        }
        match i {
            0 => base == 244 || base < [108, 108, 120][kind as usize],
            1 => base != if kind == 1 { 244 } else { 0 },
            2 => kind == 0 && base > 0,
            _ => kind == 0 && base < 120,
        }
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    fn arrow(&mut self, i: u8) {
        let up = i == 0 || i == 3;
        let [_, kind, base] = &mut self.project.tracks[self.track];
        let (value, step, min, max) = match self.layout {
            TEMPO => (&mut self.project.bpm, 1, 40, 240),
            SWING => (&mut self.project.swing, 1, 20, 80),
            _ if *kind == 0 => {
                if i < 2 {
                    if *base == 0 && up {
                        *base = 4;
                        return;
                    }
                    if up && *base > 104 {
                        return;
                    }
                    (base, 16, 0, 120)
                } else {
                    (base, 4, 0, 120)
                }
            }
            _ if i < 2 && *kind == 1 => {
                // One octave below MIDI zero leaves valid keys on upper rows.
                let offset = if *base == 244 { -12 } else { *base as i16 };
                *base = (offset + if up { 12 } else { -12 }).clamp(-12, 108) as u8;
                return;
            }
            _ if i < 2 => (base, 12, 0, 120),
            _ => return,
        };
        *value = if up {
            value.saturating_add(step).min(max)
        } else {
            value.saturating_sub(step).max(min)
        };
    }
    pub(super) fn tick_player(&mut self, external: bool) -> bool {
        #[cfg(feature = "launchpad-pro-mk3")]
        if !external && self.settle > 0 && self.player.idle() {
            self.settle -= 1;
            if self.settle == 0 {
                if self.pending_transfer() || self.slots.active != Request::Idle {
                    self.settle = 1;
                }
                if self.settle == 0 {
                    self.remember(false);
                }
            }
        }
        #[cfg(feature = "launchpad-pro-mk3")]
        if !external && self.player.load_due() {
            self.slots.delay = self.slots.delay.saturating_sub(1);
        }
        let changed = self.player.tick(&mut self.project, external);
        if self.recorder.due(&self.player)
            && !self.recorder.finish(&mut self.project, NONE, 0, true)
        {
            self.feedback(false);
        }
        #[cfg(feature = "launchpad-pro-mk3")]
        let changed = self.activate_if_ready() || changed;
        changed
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    pub fn background_tick(&mut self, root: u8, scale: usize) {
        if self.slots.current != NONE {
            self.printer.tick(&self.project, &mut self.player);
            self.animation = (self.animation + 1) % 1200;
            self.feedback = self.feedback.saturating_sub(1);
            self.project.root = root;
            self.project.scale = scale as u8;
            self.tick_player(false);
        }
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    pub fn background_midi(&mut self, event: MidiEvent) {
        if self.slots.current != NONE {
            self.clock(event, false, false);
        }
    }
    pub(super) fn clock(&mut self, event: MidiEvent, keys: bool, visible: bool) {
        #[cfg(feature = "launchpad-pro-mk3")]
        if matches!(event.status, 0xf8 | 0xfa | 0xfb | 0xfc)
            && !crate::sys::settings::with(|s| s.midi.receive_clock)
        {
            return;
        }
        let din = cfg!(any(
            feature = "launchpad-pro",
            feature = "launchpad-pro-mk3"
        )) && event.port == MidiPort::Din;
        if !din && event.port != MidiPort::Midi && (!PRO3 || event.status < 0xf8) {
            return;
        }
        match event.status {
            0xfa | 0xfb if !self.player.playing => {
                self.preview_off();
                self.player
                    .start(&mut self.project, event.status == 0xfb, true);
            }
            0xfa | 0xfb if self.player.external => realtime(event.status),
            0xfc if self.player.synced() => {
                if self.player.locked() {
                    realtime(0xfc);
                }
                if self.player.external {
                    self.stop();
                }
            }
            0xf8 => {
                if !self.tick_player(true) {
                    return;
                }
            }
            // The DIN receiver synthesizes Reset only on a UART or queue error.
            // Like 483, ordinary controller changes do not release held keys.
            0xff if din => self.release_input(self.channel()),
            0x80..=0x9f if keys && event.data1 < 128 && event.data2 < 128 => {
                self.incoming_note(
                    event.status & 15,
                    event.data1,
                    if event.status < 0x90 { 0 } else { event.data2 },
                );
            }
            _ => return,
        }
        if visible {
            self.draw();
        }
    }
}
#[cfg(not(feature = "launchpad-pro-mk3"))]
impl Sequencer {
    pub(super) fn pending_transfer(&self) -> bool {
        self.save_pending
    }

    pub(super) fn prepare_transfer(&mut self, job: &mut Transfer) {
        self.save_pending = false;
        self.autosave.transfer(&self.project, job);
    }

    pub(super) fn finish_transfer(&mut self, job: &Transfer, result: crate::storage::Result<bool>) {
        self.autosave.complete(job);
        if result != Ok(false) {
            self.feedback(result.is_ok());
        }
    }
}

impl App for Sequencer {
    fn on_enter(&mut self) {
        self.recall();
        self.draw();
    }
    fn on_exit(&mut self) {
        self.blur();
        #[cfg(feature = "launchpad-pro-mk3")]
        {
            self.mixer = Action::Off;
        }
        self.stop();
        self.player.disconnect();
        #[cfg(feature = "launchpad-pro-mk3")]
        self.remember(true);
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    fn on_surface(&mut self, e: SurfaceEvent) {
        #[cfg(feature = "launchpad-pro-mk3")]
        {
            self.repeat_layout = false;
        }
        if e.pressed && self.mix_key != 0 {
            self.mix_used = true;
        }
        if is_grid(e.index) {
            self.grid(e.index, e.pressed, e.value.clamp(1, 127));
        } else {
            self.control(e.index, e.pressed);
        }
        self.draw();
    }
    #[cfg(not(feature = "launchpad-pro-mk3"))]
    fn on_surface(&mut self, e: SurfaceEvent) {
        self.surface(e)
    }
    #[cfg(not(feature = "launchpad-pro-mk3"))]
    fn on_tick(&mut self) {
        if self.feedback != 0 {
            self.feedback -= 1;
            if self.feedback == 0 {
                self.draw();
            }
        }
        if self.tick_player(false) {
            self.draw();
        }
    }
    fn on_midi(&mut self, event: MidiEvent) {
        self.clock(event, true, true);
    }
    fn on_aftertouch(&mut self, _: AftertouchEvent) {}
    #[cfg(feature = "launchpad-pro-mk3")]
    fn on_tick(&mut self) {
        self.mix_ms = self.mix_ms.saturating_add(1);
        self.record_ms = self.record_ms.saturating_add(1);
        self.held_ms = self.held_ms.saturating_add(1);
        self.note_ms = self.note_ms.saturating_add(1);
        // Long note holds show matching steps. Only the keys still
        // being played should sound once that highlight appears.
        if self.note_ms == 300 && self.held.iter().any(|&n| n != NONE) {
            self.preview_off();
        }
        if self.preview_ms > 0 {
            self.preview_ms -= 1;
            if self.preview_ms.is_multiple_of(20) {
                self.preview_at(5 - self.preview_ms / 20);
            }
        }
        let mut draw =
            PRO3 && (self.held_step != NONE && self.held_ms == 300 || self.note_ms == 300);
        #[cfg(feature = "launchpad-pro-mk3")]
        if self.held_scene != NONE {
            self.scene_ms = self.scene_ms.saturating_add(1);
            draw |= self.scene_ms == 150;
        }
        #[cfg(feature = "launchpad-pro-mk3")]
        self.printer.tick(&self.project, &mut self.player);
        #[cfg(feature = "launchpad-pro-mk3")]
        {
            self.animation = (self.animation + 1) % 1200;
            draw |= self.animation.is_multiple_of(24);
        }
        if self.layout == TEMPO && self.player.synced() {
            self.repeat = 0;
        }
        if self.repeat > 0 {
            self.repeat -= 1;
            if self.repeat == 0 {
                self.arrow(matches!(self.arrow_key, 70 | 92) as u8);
                self.repeats = self.repeats.saturating_add(1);
                self.repeat = match self.repeats {
                    1 => 500,
                    2 => 250,
                    3..=19 => 120,
                    20..=39 => 70,
                    40..=99 => 30,
                    _ => 20,
                };
                draw = true;
            }
        }
        if self.feedback != 0 {
            self.feedback -= 1;
            draw |= self.feedback == 0;
            #[cfg(feature = "launchpad-pro-mk3")]
            {
                draw |= self.animation.is_multiple_of(25);
            }
        }
        if self.tick_player(false) || draw {
            self.draw();
        }
    }
}
