// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

#![allow(dead_code)]
use std::cell::RefCell;
#[path = "../src/app/apptrait.rs"]
pub mod apptrait;
#[path = "../src/utils/device.rs"]
pub mod device;
#[path = "../src/app/events.rs"]
pub mod events;
#[path = "../src/utils/layout.rs"]
pub mod layout;
#[path = "../src/sys/midi.rs"]
pub mod midi;
#[path = "../src/app/note/mod.rs"]
mod note;
#[path = "../src/app/performance/mod.rs"]
mod performance;

use apptrait::App;
use events::*;
use midi::MidiPort;
use note::NoteApp;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AppId {
    Boot,
    Setup,
    Performance,
    Chord,
    Daw,
    Programmer,
    PaletteEditor,
    Note,
    Scale,
}
#[path = "../src/app"]
mod app {
    pub(crate) use super::events::SurfaceEvent;
    #[cfg(any(
        feature = "launchpad-pro",
        feature = "launchpad-pro-mk3",
        feature = "launchpad-x"
    ))]
    pub(crate) use super::note;
    #[cfg(any(
        feature = "launchpad-pro",
        feature = "launchpad-x",
        feature = "launchpad-mk2",
        feature = "launchpad-pro-mk3"
    ))]
    pub(crate) use super::{AftertouchEvent, App, MidiEvent, performance};
    pub use super::{AppId, apptrait, events};
    #[cfg(any(
        feature = "launchpad-pro",
        feature = "launchpad-x",
        feature = "launchpad-mk2",
        feature = "launchpad-pro-mk3"
    ))]
    pub mod daw;
    pub mod setup;
    pub mod palette_editor {
        pub fn ensure_custom_palette_has_template(_: u8) {}
    }
    #[cfg(any(
        feature = "launchpad-pro",
        feature = "launchpad-pro-mk3",
        feature = "launchpad-x"
    ))]
    #[path = "../../tests/note/setup.rs"]
    mod setup_tests;
}
mod utils {
    pub use super::{device, layout};
}
#[path = "../src/sys/rotation.rs"]
pub mod rotation;
mod sys {
    pub use super::rotation;
    pub use super::{led, midi, settings};
}

thread_local! {
    static DAW:RefCell<Vec<Vec<u8>>>=RefCell::default();
    static TX:RefCell<Vec<Vec<u8>>>=RefCell::default();
    static LED:RefCell<[u32;110]>=RefCell::new([0;110]);
}
mod driver {
    #[cfg(feature = "launchpad-mk2")]
    pub mod launchpad_mk2 {
        pub fn user_channels() -> [u8; 2] {
            [5, 13]
        }
    }
    use super::*;
    pub fn highspeed_leds_enabled() -> bool {
        false
    }
    pub fn brightness() -> u8 {
        7
    }
    pub fn set_brightness(_: u8) {}
    pub fn send_midi(port: MidiPort, data: &[u8]) {
        #[cfg(any(
            feature = "launchpad-pro",
            feature = "launchpad-x",
            feature = "launchpad-mk2",
            feature = "launchpad-pro-mk3"
        ))]
        if port == MidiPort::Daw {
            DAW.with_borrow_mut(|tx| tx.push(data.to_vec()));
            return;
        }
        assert_eq!(port, MidiPort::Midi);
        TX.with_borrow_mut(|tx| tx.push(data.to_vec()));
    }
}
pub mod led {
    pub fn set(i: u8, c: u32) {
        super::LED.with_borrow_mut(|l| l[i as usize] = c);
    }
    pub fn novation_rgb(v: u8) -> [u8; 3] {
        [v; 3]
    }
    pub fn daw_raw(i: u8, rgb: [u8; 3], _: Option<[u8; 3]>, _: bool) {
        set(i, rgb[0] as u32);
    }
    pub use set as set_raw;
    pub use set as pulse_raw;
    pub fn clear() {
        super::LED.with_borrow_mut(|l| l.fill(0));
    }
    pub use set_palette as novation;
    pub use set_palette as novation_raw;
    pub fn set_palette(i: u8, c: u8) {
        set(i, c as u32);
    }
    pub use set_palette as set_palette_raw;
    pub use set_palette as set_legacy_button_cc;
}
pub mod settings {
    pub const PAD_TRIGGER_LEVELS: u8 = 4;
    #[derive(Copy, Clone)]
    pub struct Settings {
        pub user_channels: [u8; 2],
        pub brightness: u8,
        pub palette: u8,
        pub mirror_enabled: u8,
        pub aftertouch_curve: u8,
        pub velocity_enabled: u8,
        pub velocity_curve: u8,
        pub pad_trigger_level: u8,
        pub aftertouch_mode: u8,
    }
    thread_local! {
        static STATE: std::cell::RefCell<Settings> = std::cell::RefCell::new(Settings {
            user_channels:[0;2], brightness:7,palette:4, mirror_enabled:0,aftertouch_curve:0,
            velocity_enabled: 1, velocity_curve: 1, aftertouch_mode: 1, pad_trigger_level: 0,
        });
    }
    pub fn with<T>(f: impl FnOnce(&Settings) -> T) -> T {
        STATE.with_borrow(f)
    }
    pub fn update(f: impl FnOnce(&mut Settings)) {
        STATE.with_borrow_mut(f)
    }
    pub fn get() -> Settings {
        with(|s| *s)
    }
    pub fn save() {}
}

fn start() -> NoteApp {
    let mut a = NoteApp::new();
    a.on_enter();
    a
}
fn pad(a: &mut impl App, index: u8, pressed: bool) {
    a.on_surface(SurfaceEvent {
        index,
        pressed,
        value: 98,
    });
}
fn tap(a: &mut impl App, i: u8) {
    pad(a, i, true);
    pad(a, i, false);
}
fn messages() -> Vec<Vec<u8>> {
    TX.take()
}
fn color(i: usize) -> u32 {
    LED.with_borrow(|l| l[i])
}

#[cfg(feature = "launchpad-pro")]
#[test]
fn shared_voice_and_feedback() {
    let mut a = start();
    assert_eq!(color(11), 0xff00ff);
    assert_eq!(color(12), 0);
    pad(&mut a, 16, true);
    assert_eq!(color(21), 0x00ff00);
    pad(&mut a, 21, true);
    pad(&mut a, 16, false);
    a.on_aftertouch(AftertouchEvent {
        index: 21,
        value: 77,
    });
    assert_eq!(messages(), [[0x90, 41, 98], [0xa0, 41, 77]]);
    let msg = MidiEvent {
        port: MidiPort::Midi,
        status: 0x90,
        data1: 41,
        data2: 64,
    };
    a.on_midi(msg);
    pad(&mut a, 21, false);
    assert_eq!(messages(), [[0x80, 41, 0]]);
    assert_eq!(color(16), 64);
    a.on_midi(MidiEvent { data2: 0, ..msg });
    for invalid in [
        MidiEvent {
            port: MidiPort::Daw,
            ..msg
        },
        MidiEvent {
            status: 0x91,
            ..msg
        },
        MidiEvent { data1: 255, ..msg },
        MidiEvent { data2: 128, ..msg },
    ] {
        a.on_midi(invalid);
    }
    assert_eq!(color(16), 0x00a4ff);
}

fn menu(a: &mut NoteApp) {
    pad(a, 80, true);
    tap(a, 96);
    pad(a, 80, false);
    assert_eq!(color(96), 39);
}

#[cfg(feature = "launchpad-pro")]
#[test]
fn latched_menu_and_scale_on_channel_16() {
    let mut a = start();
    a.config.channel = 15;
    menu(&mut a);
    assert_eq!(messages(), [[0xbf, 80, 127], [0xbf, 80, 0]]);
    assert_eq!(color(42), 0x5000ff);
    assert_eq!(color(51), 0x0000ff);
    assert_eq!(color(81), 0xff5000);
    for p in [41, 52, 85, 88] {
        tap(&mut a, p);
    }
    assert_eq!(a.take_requested_app_switch(), Some(AppId::Scale));
    assert_eq!(color(88), 0x50ff00);
    assert_eq!(color(52), 0x0000ff);
    assert_eq!(color(41), 0x5000ff);
    tap(&mut a, 96);
    for p in [11, 13, 21, 18] {
        tap(&mut a, p);
    }
    assert_eq!(
        messages(),
        [
            [0x9f, 38, 98],
            [0x8f, 38, 0],
            [0x9f, 41, 98],
            [0x8f, 41, 0],
            [0x9f, 43, 98],
            [0x8f, 43, 0],
            [0x9f, 50, 98],
            [0x8f, 50, 0]
        ]
    );
}

#[cfg(feature = "launchpad-pro")]
#[test]
fn translate_only_changes_chromatic_lights() {
    let mut a = start();
    menu(&mut a);
    tap(&mut a, 52);
    tap(&mut a, 96);
    assert_eq!(color(13), 0xff00ff);
    assert_eq!(color(11), 0);
    tap(&mut a, 11);
    assert_eq!(messages()[2], [0x90, 36, 98]);
    menu(&mut a);
    tap(&mut a, 58);
    tap(&mut a, 96);
    assert_eq!(color(11), 0xff00ff);
    tap(&mut a, 21);
    assert_eq!(messages()[2], [0x90, 41, 98]);
}

#[cfg(feature = "launchpad-pro")]
#[test]
fn shift_arrows_and_sequential_stride() {
    let mut a = start();
    a.scale_only = true;
    a.on_enter();
    tap(&mut a, 21);
    pad(&mut a, 80, true);
    tap(&mut a, 93);
    pad(&mut a, 80, false);
    tap(&mut a, 21);
    assert_eq!(
        messages(),
        [
            [0x90, 48, 98],
            [0x80, 48, 0],
            [0xb0, 80, 127],
            [0xb0, 80, 0],
            [0x90, 47, 98],
            [0x80, 47, 0]
        ]
    );
    menu(&mut a);
    tap(&mut a, 82);
    tap(&mut a, 96);
    tap(&mut a, 21);
    assert_eq!(messages()[2], [0x90, 50, 98]);
}

#[cfg(feature = "launchpad-pro")]
#[test]
fn note_alone_is_cc_and_opposing_arrows_reset() {
    let mut a = start();
    pad(&mut a, 96, true);
    for _ in 0..500 {
        a.on_tick();
    }
    pad(&mut a, 96, false);
    assert_eq!(a.take_requested_app_switch(), None);
    assert_eq!(messages(), [[0xb0, 96, 127], [0xb0, 96, 0]]);
    for p in [91, 94] {
        tap(&mut a, p);
    }
    for p in [91, 93] {
        pad(&mut a, p, true);
        tap(&mut a, p + 1);
        pad(&mut a, p, false);
    }
    tap(&mut a, 11);
    assert_eq!(messages(), [[0x90, 36, 98], [0x80, 36, 0]]);
}

#[cfg(feature = "launchpad-pro")]
#[test]
fn every_scale_can_be_selected() {
    let mut a = start();
    menu(&mut a);
    for row in 1..=4 {
        for col in 1..=8 {
            let p = row * 10 + col;
            tap(&mut a, p);
            assert_eq!(color(p as usize), 0x5000ff);
        }
    }
    assert_eq!(messages().len(), 2);
}
#[cfg(feature = "launchpad-pro")]
#[test]
fn release_on_remap_and_exit() {
    let mut a = start();
    pad(&mut a, 11, true);
    tap(&mut a, 94);
    pad(&mut a, 11, false);
    pad(&mut a, 11, true);
    pad(&mut a, 89, true);
    a.on_exit();
    assert_eq!(
        messages(),
        [
            [0x90, 36, 98],
            [0x80, 36, 0],
            [0x90, 37, 98],
            [0xb0, 89, 127],
            [0x80, 37, 0],
            [0xb0, 89, 0]
        ]
    );
}

#[cfg(feature = "launchpad-pro")]
#[test]
fn midi_limits() {
    let mut a = start();
    for _ in 0..12 {
        tap(&mut a, 91);
    }
    tap(&mut a, 72);
    tap(&mut a, 73);
    assert_eq!(messages(), [[0x90, 127, 98], [0x80, 127, 0]]);
    for _ in 0..8 {
        tap(&mut a, 92);
    }
    tap(&mut a, 11);
    tap(&mut a, 93);
    tap(&mut a, 11);
    assert_eq!(messages(), [[0x90, 0, 98], [0x80, 0, 0]]);
}

#[cfg(feature = "launchpad-x")]
#[path = "note/x.rs"]
mod x;

#[cfg(feature = "compact-note")]
#[path = "note/compact.rs"]
mod compact;

#[cfg(feature = "launchpad-mk2")]
#[path = "note/mk2.rs"]
mod mk2;

#[cfg(feature = "launchpad-pro-mk3")]
#[path = "note/pro_mk3.rs"]
mod pro_mk3;

#[cfg(feature = "launchpad-pro")]
#[test]
fn chord_clear_is_reserved_from_host_led_feedback() {
    let mut a = NoteApp::new();
    a.chord_mode = true;
    a.on_enter();
    pad(&mut a, 89, true);
    a.on_midi(MidiEvent {
        port: MidiPort::Midi,
        status: 0xb0,
        data1: 89,
        data2: 22,
    });
    assert_eq!(color(89), 0xff0000);
    pad(&mut a, 89, false);
    assert!(messages().is_empty());
}

#[test]
fn chord_overlaps_and_sustain_balance_note_events() {
    let mut a = NoteApp::new();
    a.chord_mode = true;
    a.on_enter();
    let clear = if cfg!(feature = "launchpad-pro-mk3") {
        60
    } else {
        89
    };
    let controls = [
        clear,
        note::BUTTONS[1],
        note::BUTTONS[2],
        17,
        18,
        27,
        28,
        16,
    ];
    let mut held = [false; 100];
    let mut seed = 483u32;
    for _ in 0..4096 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let i = (seed >> 24) as usize;
        let p = if i < 192 {
            layout::grid_pad(i % 64)
        } else {
            controls[i % 8]
        };
        held[p as usize] ^= true;
        pad(&mut a, p, held[p as usize]);
    }
    a.on_exit();
    let mut sounding = [false; 128];
    for msg in messages() {
        let n = msg[1] as usize;
        match msg[0] {
            0x90 => {
                assert!(!sounding[n] && msg[2] > 0, "duplicate attack {msg:?}");
                sounding[n] = true;
            }
            0x80 => {
                assert!(sounding[n], "unmatched release {msg:?}");
                sounding[n] = false;
            }
            _ => panic!("unexpected MIDI {msg:?}"),
        }
    }
    assert!(!sounding.contains(&true));
}
