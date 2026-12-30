// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

pub(super) mod files;
mod protocol;

use super::daw::fader::{Bank, indices};
use super::performance::apply_velocity_curve;
use super::{AftertouchEvent, App, MidiEvent, MidiPort, SurfaceEvent};
#[cfg(components_keyboard)]
use crate::driver;
use crate::{
    sys::{led, settings},
    utils::device::is_grid,
};
use files::Pair;
use protocol::{PRO, Request};

#[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
use super::live_midi::instrument as send;
#[cfg(not(all(corefs, feature = "launchpad-pro-mk3")))]
#[inline(never)]
fn send(data: &[u8]) {
    crate::driver::send_midi(MidiPort::Midi, data);
}

fn index(xy: u8) -> Option<usize> {
    is_grid(xy).then(|| ((8 - xy / 10) * 8 + xy % 10 - 1) as usize)
}

fn xy(i: usize) -> u8 {
    81 - (i as u8 / 8) * 10 + i as u8 % 8
}

#[derive(Clone, Copy)]
struct Pad {
    status: u8,
    number: u8,
    colour: u8,
    on_colour: u8,
    on: u8,
    off: u8,
    flags: u8,
}

impl Pad {
    // Match the universal template option bits. Playing is local to the pad
    // and stays independent of incoming MIDI feedback.
    #[cfg(components_keyboard)]
    const KEY: u8 = 0x0c;
    #[cfg(feature = "launchpad-pro-mk3")]
    const MASTER: u8 = 0x08;
    const PRESSURE: u8 = 0x10;
    const TOGGLE: u8 = 0x20;
    // A remotely activated CC toggle changes the next tap but does not
    // own an outgoing release when the user leaves this slot.
    const REMOTE: u8 = 0x40;
    const PLAYING: u8 = 0x80;

    const EMPTY: Self = Self {
        status: 0,
        number: 0,
        colour: 0,
        on_colour: 0,
        on: 0,
        off: 0,
        flags: 0,
    };

    fn note(self) -> bool {
        self.status & 0xf0 == 0x90
    }
    fn pressure_active(self) -> bool {
        self.flags & (Self::PRESSURE | Self::PLAYING) == (Self::PRESSURE | Self::PLAYING)
    }
    // On notes, Pro MK3 templates only store a release velocity and X
    // templates only store an attack velocity. Use the other, zero-initialized
    // byte for channel pressure and restore it to zero before note-off.
    #[cfg(feature = "pressure-sensitive")]
    fn note_pressure(&mut self) -> &mut u8 {
        if PRO { &mut self.on } else { &mut self.off }
    }
    fn trigger(self) -> bool {
        self.status & 0xf0 == 0xc0 || (!self.note() && self.on == self.off)
    }
}

pub(super) struct Mode {
    pads: [Pad; 64],
    active: u8,
    lightshow: bool,
    transpose: bool,
    octaves: u8,
    bank: Bank,
    channels: [u8; 8],
    // Eight two-tick windows per fader cover short MIDI round trips.
    // Bit 7 marks a valid entry, so the empty mode stays zero-filled.
    recent: [[u8; 8]; 8],
    tick: u8,
    assigned: u8,
    #[cfg(feature = "launchpad-pro-mk3")]
    master_faders: u8,
}

impl Mode {
    const EMPTY: Self = Self {
        pads: [Pad::EMPTY; 64],
        active: 0,
        lightshow: false,
        transpose: false,
        octaves: 0,
        bank: Bank::new(),
        channels: [0; 8],
        recent: [[0; 8]; 8],
        tick: 0,
        assigned: 0,
        #[cfg(feature = "launchpad-pro-mk3")]
        master_faders: 0,
    };

    fn set_fader(&mut self, i: usize, ch: u8, cc: u8, colour: u8, bipolar: bool) {
        let f = &mut self.bank.faders[i];
        self.channels[i] = ch;
        self.assigned |= 1 << i;
        f.cc = cc;
        f.colour = colour;
        f.bipolar = bipolar;
        if bipolar {
            f.value = 64;
        }
    }

    fn fader(&self, i: usize) -> Option<(usize, usize)> {
        let (row, col) = (i / 8, i % 8);
        let (f, step) = if self.bank.horizontal {
            (row, col)
        } else {
            (col, 7 - row)
        };
        (self.assigned & (1 << f) != 0).then_some((f, step))
    }

    #[inline(never)]
    fn render_fader(&self, i: usize) {
        self.bank.faders[i].render(
            self.bank.horizontal,
            i,
            crate::sys::rotation::to_raw_grid_only,
        );
    }

    fn echo_slot(&self) -> usize {
        usize::from((self.tick >> 1) & 7)
    }

    #[inline(never)]
    fn send_fader(&mut self, i: usize) {
        let f = &self.bank.faders[i];
        self.recent[i][self.echo_slot()] = f.value | 128;
        send(&[0xb0 | self.channels[i], f.cc, f.value]);
    }
}

// Do not borrow the playing mode while coreFS is busy. The caller can
// continue dispatching input against the old mapping until commit.
pub(super) enum Transfer {
    Handled,
    Written(u8, Mode),
}

// Keep the readback pair off the stack during a write and vice versa.
#[inline(never)]
fn readback(slot: u8) {
    if let Ok(frame) = Pair::new().read(slot) {
        protocol::reply(slot, frame);
    }
}

pub(super) fn transfer(current: u8, data: &[u8], poll: &mut dyn FnMut()) -> Option<Transfer> {
    match protocol::request(data, current)? {
        Request::Read(slot) => readback(slot),
        Request::Write(slot, body) => {
            let mut mode = Mode::EMPTY;
            if protocol::decode(body, &mut mode).is_some()
                && Pair::write_with(slot, data, poll).is_ok()
            {
                return Some(Transfer::Written(slot, mode));
            }
        }
    }
    Some(Transfer::Handled)
}

pub(super) struct ComponentsApp {
    pub(super) slot: u8,
    #[cfg(feature = "launchpad-pro-mk3")]
    pub(super) masters: [u8; 8],
    pub(super) writing: bool,
    pending_load: bool,
    mode: Mode,
    octave: i8,
    semitone: i8,
}

impl ComponentsApp {
    pub const fn new() -> Self {
        Self {
            slot: 0,
            #[cfg(feature = "launchpad-pro-mk3")]
            masters: [0; 8],
            writing: false,
            pending_load: false,
            mode: Mode::EMPTY,
            octave: 0,
            semitone: 0,
        }
    }

    #[cfg(test)]
    pub fn receive(&mut self, data: &[u8], visible: bool) -> bool {
        let Some(transfer) = transfer(self.slot, data, &mut || {}) else {
            return false;
        };
        self.complete(transfer, visible);
        true
    }

    pub(super) fn complete(&mut self, transfer: Transfer, visible: bool) {
        self.writing = false;
        if let Transfer::Written(slot, mode) = transfer {
            // A switch during the write may have selected this very upload.
            if visible && slot == self.slot {
                self.pending_load = false;
                self.silence(false);
                self.mode = mode;
                self.activate();
            }
            protocol::acknowledge(slot);
        }
        if core::mem::take(&mut self.pending_load) && visible {
            self.select(self.slot);
        }
    }

    #[cold]
    fn select(&mut self, slot: u8) {
        self.silence(false);
        // The outstanding write owns coreFS. Silence the old mapping now
        // and load the most recently requested slot after commit or abort.
        self.slot = slot;
        if self.writing {
            self.pending_load = true;
            return;
        }
        let mut pair = Pair::new();
        self.mode = Mode::EMPTY;
        if let Ok(frame) = pair.read(slot)
            && let Some(Request::Write(id, body)) = protocol::request(frame, slot)
            && id == slot
            && protocol::decode(body, &mut self.mode).is_none()
        {
            // Discard any partial controls from a malformed file.
            self.mode = Mode::EMPTY;
        }
        self.activate();
    }

    fn activate(&mut self) {
        // Resolve only the Pro MK3 template's channel 127 (master) on
        // activation. Reading back the original template remains lossless.
        #[cfg(feature = "launchpad-pro-mk3")]
        {
            let channel = self.masters[self.slot as usize];
            for pad in &mut self.mode.pads {
                if pad.flags & Pad::MASTER != 0 {
                    pad.status = (pad.status & 0xf0) | channel;
                }
            }
            for i in 0..8 {
                if self.mode.master_faders & (1 << i) != 0 {
                    self.mode.channels[i] = channel;
                }
            }
        }
        self.octave = 0;
        self.semitone = 0;
        for slot in 0..8 {
            let button = if PRO { 101 + slot } else { 89 - 10 * slot };
            led::set_raw(
                button,
                if slot == self.slot {
                    0x80ff80
                } else {
                    0x181818
                },
            );
        }
        self.draw_pads(false);
        self.mode
            .bank
            .render(self.mode.assigned, crate::sys::rotation::to_raw_grid_only);
    }

    fn note_offset(&self) -> i16 {
        i16::from(self.octave) * 12 + i16::from(self.semitone)
    }

    #[inline(never)]
    fn number(&self, pad: Pad) -> Option<u8> {
        if !pad.note() {
            return Some(pad.number);
        }
        let value = i16::from(pad.number) + self.note_offset();
        (0..128).contains(&value).then_some(value as u8)
    }

    fn draw_pads(&self, notes_only: bool) {
        for (i, &pad) in self.mode.pads.iter().enumerate() {
            if !notes_only || pad.note() {
                led::novation(
                    xy(i),
                    if self.number(pad).is_some() {
                        pad.colour
                    } else {
                        0
                    },
                );
            }
        }
        for (i, enabled) in [
            self.mode.octaves != 0,
            self.mode.octaves != 0,
            self.mode.transpose,
            self.mode.transpose,
        ]
        .into_iter()
        .enumerate()
        {
            if !PRO {
                led::set_raw(91 + i as u8, if enabled { 0x303030 } else { 0 });
            }
        }
    }

    #[inline(never)]
    fn transpose(&mut self, key: u8) {
        let mut octave = self.octave;
        let mut step = self.semitone;
        match key {
            91 if octave < (self.mode.octaves >> 4) as i8 => octave += 1,
            92 if octave > -((self.mode.octaves & 15) as i8) => octave -= 1,
            93 if self.mode.transpose && step > -11 => step -= 1,
            94 if self.mode.transpose && step < 11 => step += 1,
            _ => return,
        }
        self.silence(true);
        self.octave = octave;
        self.semitone = step;
        self.draw_pads(true);
    }

    #[inline(never)]
    fn light(&self, i: usize, active: bool) {
        if self.mode.lightshow {
            return;
        }
        let p = self.mode.pads[i];
        let colour = if !active {
            p.colour
        } else if p.on_colour != 0 {
            p.on_colour
        } else {
            self.mode.active
        };
        led::novation(xy(i), colour);
    }

    #[inline(never)]
    fn release(&mut self, i: usize) {
        if self.mode.pads[i].flags & (Pad::PLAYING | Pad::REMOTE) == 0 {
            return;
        }
        #[cfg(feature = "pressure-sensitive")]
        if self.mode.pads[i].note() && self.mode.pads[i].pressure_active() {
            self.channel_pressure(i, 0);
        }
        self.mode.pads[i].flags &= !(Pad::PLAYING | Pad::REMOTE);
        let p = self.mode.pads[i];
        if !p.trigger() {
            let status = if PRO && p.note() {
                p.status - 16
            } else {
                p.status
            };
            if let Some(number) = self.number(p) {
                send(&[status, number, p.off]);
            }
        }
        self.light(i, false);
    }

    #[cfg(feature = "pressure-sensitive")]
    #[inline(never)]
    fn channel_pressure(&mut self, i: usize, value: u8) {
        let status = self.mode.pads[i].status;
        let previous = core::mem::replace(self.mode.pads[i].note_pressure(), value);
        if previous == value {
            return;
        }
        // A sensor can fall to zero before note-off. Compare the old and
        // new channel maxima against the other pads in a single pass.
        let mut other = 0;
        for (j, pad) in self.mode.pads.iter_mut().enumerate() {
            if j != i && pad.status == status && pad.pressure_active() {
                other = other.max(*pad.note_pressure());
            }
        }
        if previous.max(other) != value.max(other) {
            send(&[0xd0 | (status & 15), value.max(other)]);
        }
    }

    #[inline(never)]
    fn silence(&mut self, notes_only: bool) {
        #[cfg(components_keyboard)]
        if !notes_only {
            driver::common::usb::release_keyboard();
        }
        for i in 0..64 {
            let pad = self.mode.pads[i];
            if pad.flags & Pad::PLAYING != 0 && (!notes_only || pad.note()) {
                self.release(i);
            }
        }
    }

    #[inline(never)]
    fn play(&mut self, i: usize, event: SurfaceEvent) {
        let p = self.mode.pads[i];
        #[cfg(components_keyboard)]
        if p.status == Pad::KEY {
            driver::common::usb::keyboard_pad(i as u8, p.number, p.on, event.pressed);
            self.light(i, event.pressed);
            return;
        }
        if p.status == 0 {
            return;
        }
        let toggle = p.flags & Pad::TOGGLE != 0 && !p.trigger();
        if !event.pressed {
            if toggle {
                // The note latches, but pressure follows physical contact.
                #[cfg(feature = "pressure-sensitive")]
                if p.note() && p.pressure_active() {
                    self.channel_pressure(i, 0);
                }
            } else {
                self.release(i);
            }
            return;
        }
        if p.flags & (Pad::PLAYING | Pad::REMOTE) != 0 {
            self.release(i);
            if toggle {
                return;
            }
        }
        let Some(number) = self.number(p) else { return };
        if p.note() {
            // Adjacent pads in Bongo Mode retrigger the same voice.
            for j in 0..64 {
                let other = self.mode.pads[j];
                if other.flags & Pad::PLAYING != 0
                    && other.status == p.status
                    && other.number == p.number
                {
                    self.release(j);
                }
            }
        }
        // On a retrigger the Pro MK3 snapshot can still hold pressure in p.on.
        let value = if p.note() && (PRO || p.on == 0) {
            settings::with(|s| {
                if s.velocity_enabled == 0 {
                    127
                } else {
                    apply_velocity_curve(s.velocity_curve, event.value).max(1)
                }
            })
        } else {
            p.on
        };
        if p.status & 0xf0 == 0xc0 {
            send(&[p.status, number]);
        } else {
            send(&[p.status, number, value]);
        }
        self.mode.pads[i].flags |= Pad::PLAYING;
        self.light(i, true);
    }
}

impl App for ComponentsApp {
    fn on_enter(&mut self) {
        self.select(self.slot);
    }
    fn on_exit(&mut self) {
        self.silence(false);
    }

    fn on_surface(&mut self, event: SurfaceEvent) {
        if let Some(i) = index(event.index) {
            if self.pending_load {
                return;
            }
            if let Some((f, step)) = self.mode.fader(i) {
                if event.pressed && self.mode.bank.faders[f].press_custom(step, event.value) {
                    self.mode.send_fader(f);
                }
            } else {
                self.play(i, event);
            }
        } else if event.pressed {
            match event.index {
                101..=108 if PRO => self.select(event.index - 101),
                19 | 29 | 39 | 49 | 59 | 69 | 79 | 89 if !PRO => {
                    self.select((89 - event.index) / 10)
                }
                91..=94 if !PRO => self.transpose(event.index),
                _ => (),
            }
        }
    }

    fn on_midi(&mut self, e: MidiEvent) {
        if e.port != MidiPort::Midi || e.data1 > 127 || e.data2 > 127 {
            return;
        }
        let (status, value) = match e.status & 0xf0 {
            0x80 => (e.status + 16, 0),
            0x90 | 0xb0 => (e.status, e.data2),
            _ => return,
        };
        // In Lighting Custom Modes the three programmer references assign
        // channels 1–3 to static, flashing and pulsing notes and CCs.
        let channel = status & 15;
        let lighting = self.mode.lightshow && channel <= 2;
        // Undo transposition once for the incoming note, including lighting
        // feedback. Keep the comparison signed so out-of-range notes miss.
        let mut number = i16::from(e.data1);
        if status & 0xf0 == 0x90 {
            number -= self.note_offset();
        }
        for i in 0..64 {
            let pad = self.mode.pads[i];
            if i16::from(pad.number) != number {
                continue;
            }
            let effect = lighting && status & 0xf0 == pad.status & 0xf0;
            if !effect && status != pad.status {
                continue;
            }
            if effect {
                let raw = crate::sys::rotation::to_raw_grid_only(xy(i));
                let rgb = led::novation_rgb(value);
                if channel == 1 {
                    led::flash_rgb_raw(raw, rgb[0], rgb[1], rgb[2]);
                } else {
                    led::daw_raw(raw, rgb, None, channel == 2);
                }
            } else if pad.note() && !self.mode.lightshow && self.mode.active == 0 {
                led::novation(xy(i), value);
            } else {
                let active = if pad.note() {
                    value != 0
                } else {
                    value == pad.on
                };
                if !self.mode.lightshow
                    && !pad.note()
                    && pad.flags & Pad::TOGGLE != 0
                    && !pad.trigger()
                {
                    if !active {
                        self.mode.pads[i].flags &= !(Pad::PLAYING | Pad::REMOTE);
                    } else if pad.flags & Pad::PLAYING == 0 {
                        self.mode.pads[i].flags |= Pad::REMOTE;
                    }
                }
                self.light(i, active);
            }
        }
        for i in indices(self.mode.assigned) {
            let f = &mut self.mode.bank.faders[i];
            if status == (0xb0 | self.mode.channels[i])
                && e.data1 == f.cc
                && value != f.value
                && !self.mode.recent[i].contains(&(value | 128))
            {
                f.stop();
                f.value = value;
                self.mode.render_fader(i);
            }
        }
    }

    fn on_aftertouch(&mut self, e: AftertouchEvent) {
        if !cfg!(feature = "pressure-sensitive") {
            return;
        }
        let Some(i) = index(e.index) else { return };
        let p = self.mode.pads[i];
        if !p.note() || !p.pressure_active() {
            return;
        }
        let Some(note) = self.number(p) else { return };
        let channel = p.status & 15;
        match settings::with(|s| s.aftertouch_mode) {
            1 => send(&[0xa0 | channel, note, e.value.min(127)]),
            #[cfg(feature = "pressure-sensitive")]
            2 => self.channel_pressure(i, e.value.min(127)),
            _ => (),
        }
    }

    fn on_tick(&mut self) {
        if self.pending_load {
            return;
        }
        self.mode.tick = self.mode.tick.wrapping_add(1);
        let at = self.mode.echo_slot();
        for i in indices(self.mode.assigned) {
            if self.mode.tick & 1 == 0 {
                self.mode.recent[i][at] = 0;
            }
            let f = &mut self.mode.bank.faders[i];
            if !f.moving() {
                continue;
            }
            if f.tick() {
                self.mode.send_fader(i);
            } else if f.moving() {
                continue;
            }
            // A slow descent can send zero before the LED reaches zero.
            self.mode.render_fader(i);
        }
    }
}
