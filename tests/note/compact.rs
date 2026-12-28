// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

use super::*;

fn editor(a: &mut NoteApp) {
    pad(a, 96, true);
    for _ in 0..350 {
        a.on_tick();
    }
    pad(a, 96, false);
    assert_eq!(color(91), 0);
    assert_eq!(color(96), 0x4fff5f);
}

#[test]
fn setup_selects_separate_instruments() {
    let mut setup = app::setup::SetupApp::new();
    for (p, mode, note) in [
        (21, AppId::Note, 37),
        (22, AppId::Scale, 38),
        (23, AppId::Chord, 55),
    ] {
        setup.on_enter();
        assert_ne!(color(p) & 0xffff00, 0);
        tap(&mut setup, p as u8);
        assert_eq!(setup.finish_setup(), Some(mode));
        let mut a = NoteApp::new();
        a.scale_only = mode == AppId::Scale;
        a.chord_mode = mode == AppId::Chord;
        a.on_enter();
        tap(&mut a, 96);
        assert_eq!(a.take_requested_app_switch(), None);
        tap(&mut a, 12);
        assert_eq!(messages(), [[0x90, note, 98], [0x80, note, 0]]);
    }
}

#[test]
fn toggle_keeps_editor_open_and_syncs_setup_selection() {
    let mut a = start();
    pad(&mut a, 11, true);
    editor(&mut a);
    assert_eq!(messages(), [[0x90, 36, 98], [0x80, 36, 0]]);
    pad(&mut a, 11, false);
    tap(&mut a, 88);
    assert_eq!(a.take_requested_app_switch(), Some(AppId::Scale));
    assert_eq!(color(81), 0xdfdf6f);
    for p in [84, 42, 52, 18] {
        tap(&mut a, p);
    }
    assert!(messages().is_empty());
    tap(&mut a, 96);
    tap(&mut a, 21);
    assert_eq!(messages(), [[0x9f, 45, 98], [0x8f, 45, 0]]);
    editor(&mut a);
    tap(&mut a, 88);
    assert_eq!(a.take_requested_app_switch(), Some(AppId::Note));
    assert_eq!(color(85), 0xdfdf6f);
    tap(&mut a, 96);
    tap(&mut a, 21);
    assert_eq!(messages(), [[0x9f, 43, 98], [0x8f, 43, 0]]);
}

#[test]
fn colours_and_overlap_follow_hardware() {
    let mut a = start();
    let (root, tone) = if cfg!(feature = "launchpad-s-and-mini-common") {
        (0xff0000, 0xff9000)
    } else {
        (0xdf1fff, 0x4fbfff)
    };
    assert_eq!([color(11), color(12), color(13)], [root, 0, tone]);
    pad(&mut a, 16, true);
    assert_eq!(color(21), 0x00ff00);
    pad(&mut a, 21, true);
    pad(&mut a, 16, false);
    assert_eq!(messages(), [[0x90, 41, 98]]);
    tap(&mut a, 91);
    assert_eq!(messages(), [[0x80, 41, 0]]);
    assert_ne!(color(91), tone);
    assert_eq!(color(92), tone);
    tap(&mut a, 94);
    assert_ne!(color(94), root);
    assert_eq!(color(93), root);
    tap(&mut a, 11);
    assert_eq!(messages(), [[0x90, 49, 98], [0x80, 49, 0]]);
}
