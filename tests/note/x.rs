// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

use super::*;

fn hold(a: &mut impl App) {
    pad(a, 96, true);
    for _ in 0..350 {
        a.on_tick();
    }
    pad(a, 96, false);
    assert_eq!(color(96), 0x4fff5f);
    assert_eq!(color(91), 0);
    assert_ne!(color(88), 0);
}

#[test]
fn chromatic_default_and_sequential_scale() {
    let mut a = start();
    assert_eq!(color(11), 0xdf1fff);
    assert_eq!(color(14), 0x4fbfff);
    assert_eq!(color(15), 0);
    tap(&mut a, 96);
    assert_eq!(a.take_requested_app_switch(), None);
    tap(&mut a, 16);
    tap(&mut a, 21);
    assert_eq!(
        messages(),
        [[0x90, 41, 98], [0x80, 41, 0], [0x90, 41, 98], [0x80, 41, 0]]
    );
    hold(&mut a);
    for (p, c) in [
        (85, 0xdfdf6f),
        (86, 0),
        (87, 0),
        (88, 0x3f0000),
        (72, 0),
        (51, 0xff3fff),
        (63, 0x4fbfff),
        (41, 0xdfdf6f),
        (21, 0xffff00),
    ] {
        assert_eq!(color(p), c, "pad {p}");
    }
    tap(&mut a, 88);
    assert_eq!(a.take_requested_app_switch(), None);
    assert_eq!(color(81), 0xdfdf6f);
    assert_eq!(color(88), 0x00ff5f);
    tap(&mut a, 96);
    assert_eq!(a.take_requested_app_switch(), None);
    for p in [11, 18, 21, 81] {
        assert_eq!(color(p), 0xdf1fff);
    }
    for p in 86..=88 {
        assert_eq!(color(p), 0);
        tap(&mut a, p as u8);
    }
    tap(&mut a, 85);
    assert_eq!(messages(), [[0x90, 127, 98], [0x80, 127, 0]]);
}

#[test]
fn layout_widths_are_independent_and_root_channel_are_shared() {
    let mut a = start();
    hold(&mut a);
    for p in [81, 88, 84, 42, 52, 18, 88] {
        tap(&mut a, p);
    }
    assert_eq!(color(81), 0xdfdf6f);
    tap(&mut a, 96);
    tap(&mut a, 21);
    assert_eq!(messages(), [[0x9f, 46, 98], [0x8f, 46, 0]]);
    hold(&mut a);
    tap(&mut a, 88);
    assert_eq!(color(84), 0xdfdf6f);
    tap(&mut a, 96);
    tap(&mut a, 21);
    assert_eq!(messages(), [[0x9f, 45, 98], [0x8f, 45, 0]]);
}

#[test]
fn selectors_follow_diagram_order() {
    let mut a = start();
    hold(&mut a);
    for (i, p) in (21..=28).chain(11..=18).enumerate() {
        tap(&mut a, p);
        assert_eq!(a.config.channel, i as u8);
    }
    for p in (41..=48).chain(31..=38) {
        tap(&mut a, p);
        assert_eq!(color(p as usize), 0xdfdf6f);
    }
    for p in [51, 62, 52, 63, 53, 54, 65, 55, 66, 56, 67, 57] {
        tap(&mut a, p);
        assert_eq!(color(p as usize), 0xff3fff);
    }
    assert!(messages().is_empty());
}

#[test]
fn live_note_page_routes_music_and_navigation_to_separate_ports() {
    let mut live = app::daw::DawApp::new();
    live.on_enter();
    assert_eq!(color(11), 0xdf1fff);
    tap(&mut live, 97);
    assert_eq!(color(11), 0);
    hold(&mut live);
    tap(&mut live, 88);
    tap(&mut live, 96);
    assert_eq!(
        DAW.take(),
        [
            [0xb0, 97, 127],
            [0xb0, 97, 0],
            [0xb0, 96, 127],
            [0xb0, 96, 0],
            [0xb0, 96, 127],
            [0xb0, 96, 0]
        ]
    );
    assert!(messages().is_empty());
    pad(&mut live, 12, true);
    live.on_aftertouch(AftertouchEvent {
        index: 12,
        value: 72,
    });
    tap(&mut live, 97);
    pad(&mut live, 12, false);
    assert_eq!(messages(), [[0x90, 38, 98], [0xa0, 38, 72], [0x80, 38, 0]]);
    tap(&mut live, 96);
    assert_eq!(color(18), 0xdf1fff);
    live.on_midi(MidiEvent {
        port: MidiPort::Midi,
        status: 0x90,
        data1: 38,
        data2: 90,
    });
    assert_eq!(color(12), 0x00ff00);
}

#[test]
fn host_layout_and_session_switch_release_notes() {
    let mut live = app::daw::DawApp::new();
    live.on_enter();
    let command = |app: &mut app::daw::DawApp, cmd, v| {
        assert_eq!(
            app.receive_sysex_for_app(
                MidiPort::Daw,
                &[0xf0, 0, 0x20, 0x29, 2, 12, cmd, v, 0xf7],
                AppId::Daw
            ),
            (true, Some(AppId::Daw))
        );
    };
    command(&mut live, 0x10, 1);
    tap(&mut live, 95);
    tap(&mut live, 11);
    assert!(messages().is_empty());
    assert_eq!(
        DAW.take(),
        [
            [0xb0, 95, 127],
            [0xb0, 95, 0],
            [0x90, 11, 98],
            [0x90, 11, 0]
        ]
    );
    command(&mut live, 0, 1);
    pad(&mut live, 11, true);
    command(&mut live, 0, 0);
    assert_eq!(messages(), [[0x90, 36, 98], [0x80, 36, 0]]);
    tap(&mut live, 96);
    pad(&mut live, 11, true);
    live.on_exit();
    assert_eq!(messages(), [[0x90, 36, 98], [0x80, 36, 0]]);
}

#[test]
fn arrows_track_transposition_and_restore_after_settings() {
    let mut a = start();
    let arrows = || [91, 92, 93, 94].map(color);
    assert_eq!(arrows(), [0x4fbfff, 0x4fbfff, 0xdf1fff, 0xdf1fff]);
    tap(&mut a, 91);
    tap(&mut a, 93);
    assert_eq!(arrows(), [0x4276fe, 0x4fbfff, 0xdf19e0, 0xdf1fff]);
    hold(&mut a);
    assert_eq!(arrows(), [0; 4]);
    tap(&mut a, 96);
    assert_eq!(arrows(), [0x4276fe, 0x4fbfff, 0xdf19e0, 0xdf1fff]);
    tap(&mut a, 92);
    tap(&mut a, 92);
    for _ in 0..13 {
        tap(&mut a, 94);
    }
    assert_eq!(arrows(), [0x4fbfff, 0x3746ee, 0xdf1fff, 0xfe0061]);
}

#[test]
fn live_fader_query_round_trips_all_eight_descriptors() {
    let mut live = app::daw::DawApp::new();
    let mut config = vec![0xf0, 0, 0x20, 0x29, 2, 12, 1, 0, 1];
    for i in 0..8 {
        config.extend([i, i % 2, 21 + i, 50 + i]);
    }
    config.push(0xf7);
    let query = [0xf0, 0, 0x20, 0x29, 2, 12, 1, 0xf7];
    for bytes in [&config[..], &query] {
        assert_eq!(
            live.receive_sysex_for_app(MidiPort::Daw, bytes, AppId::Daw),
            (true, None)
        );
    }
    assert_eq!(DAW.take(), [config]);
}

#[test]
fn live_page_change_retains_navigation_and_releases_grid() {
    let mut live = app::daw::DawApp::new();
    live.on_enter();
    for (cmd, value) in [(0x10, 1), (0, 0)] {
        live.receive_sysex_for_app(
            MidiPort::Daw,
            &[0xf0, 0, 0x20, 0x29, 2, 12, cmd, value, 0xf7],
            AppId::Daw,
        );
    }
    pad(&mut live, 98, true);
    pad(&mut live, 11, true);
    live.receive_sysex_for_app(
        MidiPort::Daw,
        &[0xf0, 0, 0x20, 0x29, 2, 12, 0, 4, 0xf7],
        AppId::Daw,
    );
    assert_eq!(DAW.take(), [[0xb0, 98, 127], [0x90, 11, 98], [0x90, 11, 0]]);
    live.on_exit();
    assert_eq!(DAW.take(), [[0xb0, 98, 0]]);
}
