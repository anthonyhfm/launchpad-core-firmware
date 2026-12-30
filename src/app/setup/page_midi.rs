// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

//! Pro MK3 User Guide §10.5. The fourth Track Select key and the
//! next free CoreFW Setup tab both reach the same MIDI page.
use super::text::Text;
use crate::app::SurfaceEvent;
use crate::sys::{led, settings};

const ACTIVE: u32 = 0xff3dff;
const TITLE: Text = Text::new(
    [0b11111101, 0b11111011, 0b10111011, 0b10111101],
    0b11101110,
    ACTIVE,
    0xdfdf6d,
);

pub(super) fn draw() {
    TITLE.draw();
    led::set_raw(49, ACTIVE);
    led::set_raw(104, ACTIVE);
    let midi = settings::with(|s| s.midi);
    for (pad, on) in [(31, midi.receive_clock), (32, midi.transmit_clock)] {
        led::set(pad, if on { 0x00ff5d } else { 0x3d0000 });
    }
    led::set(37, if midi.thru { 0x3d3d3d } else { ACTIVE });
    led::set(38, if midi.thru { ACTIVE } else { 0x3d3d3d });
}
pub(super) fn input(event: SurfaceEvent) {
    if !event.pressed || !matches!(event.index, 31 | 32 | 37 | 38) {
        return;
    }
    settings::update(|s| match event.index {
        31 => s.midi.receive_clock ^= true,
        32 => s.midi.transmit_clock ^= true,
        pad => s.midi.thru = pad == 38,
    });
    draw();
}
