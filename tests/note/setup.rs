// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

use super::setup::SetupApp;
#[cfg(not(feature = "launchpad-x"))]
use crate::settings;
use crate::{App, AppId, SurfaceEvent, color, led};

const SHIFT: u8 = if cfg!(feature = "launchpad-pro-mk3") {
    90
} else {
    80
};

fn init() -> SetupApp {
    led::clear();
    let mut setup = SetupApp::new();
    setup.set_current_mode(AppId::Performance);
    setup.on_enter();
    setup
}

fn input(s: &mut SetupApp, index: u8, pressed: bool) {
    let event = SurfaceEvent {
        index,
        pressed,
        value: if pressed { 127 } else { 0 },
    };
    s.on_surface(event);
    s.on_surface_raw(event);
}

fn tap(s: &mut SetupApp, p: u8) {
    input(s, p, true);
    input(s, p, false);
}

#[test]
fn daw_side_led_matches_selected_mode_only_on_original_pro() {
    let mut setup = init();
    tap(&mut setup, 12);
    let green = color(12);
    assert_eq!(green, 0x00ff00);
    assert_eq!(setup.finish_setup(), Some(AppId::Daw));

    let mut daw = super::daw::DawApp::new();
    daw.on_enter();
    if cfg!(feature = "launchpad-pro") {
        assert_eq!(color(99), green);
    } else {
        assert_ne!(color(99), green);
    }
}

#[cfg(feature = "launchpad-pro")]
#[test]
fn instrument_side_led_follows_setup_and_editor_mode_changes() {
    let mut setup = init();
    let mut note = crate::NoteApp::new();
    for (pad, mode) in [(21, AppId::Note), (22, AppId::Scale), (23, AppId::Chord)] {
        tap(&mut setup, pad);
        let selected = color(pad as usize);
        assert_eq!(setup.finish_setup(), Some(mode));
        note.scale_only = mode == AppId::Scale;
        note.chord_mode = mode == AppId::Chord;
        note.on_enter();
        assert_eq!(color(99), selected, "{mode:?}");
        crate::menu(&mut note);
        assert_eq!(color(99), selected, "{mode:?} editor");
        if mode == AppId::Note {
            crate::tap(&mut note, 88);
            assert_eq!(color(99), 0xff0080);
            crate::tap(&mut note, 88);
            assert_eq!(color(99), selected);
        }
        note.on_exit();
    }
}

#[cfg(feature = "launchpad-pro")]
fn open(s: &mut SetupApp, p: u8) {
    tap(s, p);
    assert_ne!(color(SHIFT as usize), 0);
    input(s, SHIFT, true);
}

#[cfg(feature = "launchpad-pro")]
#[test]
fn shift_is_available_only_for_configurable_modes() {
    let mut s = init();
    for p in [21, 13, 22, 23, 12, 11] {
        tap(&mut s, p);
        let supported = matches!(p, 21..=23);
        assert_eq!(color(SHIFT as usize) != 0, supported);
        input(&mut s, SHIFT, true);
        if !supported {
            assert_eq!(color(SHIFT as usize), 0);
            assert_eq!(color(81), 0xff0000);
            assert_ne!(color(21), 0);
        }
        input(&mut s, SHIFT, false);
        assert_eq!(color(81), 0xff0000);
    }
}

#[cfg(feature = "launchpad-pro")]
#[test]
fn cfg_shares_cf_and_lights_exact_g_pads() {
    let mut s = init();
    tap(&mut s, 21);
    let cf: Vec<_> = (51..=85)
        .filter(|p| (1..=5).contains(&(p % 10)))
        .map(|p| (p, color(p) != 0))
        .collect();
    input(&mut s, SHIFT, true);
    for (pad, lit) in cf {
        assert_eq!(color(pad) != 0, lit, "pad {pad}");
    }
    for row in 5..=8 {
        for col in 6..=8 {
            let pad = row * 10 + col;
            let lit = [86, 87, 88, 76, 66, 56, 57, 58, 68].contains(&pad);
            assert_eq!(color(pad), if lit { 0x0080ff } else { 0 }, "pad {pad}");
        }
    }
    input(&mut s, SHIFT, false);
    assert_eq!(color(87), 0);
    assert_eq!(color(21), 0x0080ff);
}

#[cfg(feature = "launchpad-pro")]
#[test]
fn cfg_only_while_held_isolates_palettes_and_keeps_selected_mode() {
    let mut s = init();
    open(&mut s, 22);
    for _ in 0..24 {
        s.on_tick();
    }
    tap(&mut s, 89);
    tap(&mut s, 21);
    assert_eq!(color(81), 0xff0080);
    for (ch, p) in [
        45, 46, 47, 48, 35, 36, 37, 38, 25, 26, 27, 28, 15, 16, 17, 18,
    ]
    .into_iter()
    .enumerate()
    {
        tap(&mut s, p);
        assert_eq!(s.config.note.channel, ch as u8);
        assert_eq!(color(p as usize), 0x0000ff);
    }
    assert_eq!(settings::get().palette, 4);
    assert!(s.take_requested_app_switch().is_none());
    tap(&mut s, 34);
    tap(&mut s, 11);
    assert_eq!(s.config.note.stride, 8);
    input(&mut s, SHIFT, false);
    assert_eq!(color(22), 0xff0080);
    assert_eq!(color(34), 0);
    assert_eq!(s.finish_setup(), Some(AppId::Scale));
}

#[cfg(feature = "launchpad-pro")]
#[test]
fn note_options_survive_setup_exit_and_apply_to_the_instrument() {
    let mut s = init();
    open(&mut s, 21);
    assert_eq!(color(41), 0xffff00);
    tap(&mut s, 41);
    tap(&mut s, 18);
    assert!(!s.config.note.translate);
    assert_eq!(s.finish_setup(), Some(AppId::Note));
    s.on_exit();
    let mut note = crate::start();
    note.config = s.config.note;
    crate::tap(&mut note, 11);
    assert_eq!(crate::messages(), [[0x9f, 36, 98], [0x8f, 36, 0]]);
    led::clear();
    s.set_current_mode(AppId::Note);
    s.on_enter();
    assert_eq!(color(41), 0);
    assert_ne!(color(SHIFT as usize), 0);
    input(&mut s, SHIFT, true);
    assert_eq!(color(18), 0x0000ff);
    input(&mut s, SHIFT, false);
    assert_eq!(color(21), 0x0080ff);
}

#[cfg(feature = "launchpad-pro-mk3")]
#[test]
fn performance_mirror_is_only_on_the_led_page() {
    let mut s = init();
    tap(&mut s, 11);
    assert_eq!(color(90), 0);
    input(&mut s, SHIFT, true);
    assert_eq!(color(11), 0x4000ff);
    assert_eq!(color(90), 0);
    input(&mut s, SHIFT, false);

    tap(&mut s, 79);
    assert_eq!(color(11), 0xff1010);
    tap(&mut s, 11);
    assert_eq!(settings::get().mirror_enabled, 1);
    assert_eq!(color(11), 0x10ff10);
    tap(&mut s, 11);
    assert_eq!(settings::get().mirror_enabled, 0);
    assert_eq!(color(11), 0xff1010);
    assert_eq!(s.finish_setup(), Some(AppId::Performance));
}

#[cfg(feature = "launchpad-pro-mk3")]
#[test]
fn live_replaces_standalone_note_and_scale() {
    let mut s = init();
    tap(&mut s, 12);
    assert_eq!(color(90), 0);
    for p in [21, 22, 23] {
        assert_eq!(color(p), 0);
        tap(&mut s, p as u8);
    }
    assert_eq!(s.finish_setup(), Some(AppId::Daw));
}

#[cfg(feature = "launchpad-pro")]
#[test]
fn chord_config_selects_channel_without_changing_note_or_scale_options() {
    let mut s = init();
    open(&mut s, 23);
    let stride = s.config.note.stride;
    let translate = s.config.note.translate;
    for p in [41, 34, 18] {
        tap(&mut s, p);
    }
    assert_eq!(s.config.note.stride, stride);
    assert_eq!(s.config.note.translate, translate);
    assert_eq!(s.config.note.channel, 15);
    input(&mut s, SHIFT, false);
    assert_eq!(s.finish_setup(), Some(AppId::Chord));
}

#[cfg(feature = "launchpad-x")]
#[test]
fn chord_follows_programmer_without_empty_slots() {
    let mut s = init();
    assert_eq!(color(21), 0x402000);
    tap(&mut s, 21);
    assert_eq!(color(21), 0xff8000);
    for p in [14, 22, 23, 31] {
        assert_eq!(color(p), 0);
        tap(&mut s, p as u8);
    }
    assert_eq!(s.finish_setup(), Some(AppId::Chord));
}
