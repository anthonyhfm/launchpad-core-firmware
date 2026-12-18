// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

use super::*;
use app::daw::DawApp;

fn start_live() -> DawApp {
    let mut a = DawApp::new();
    a.on_enter();
    a
}
fn sysex(a: &mut DawApp, body: &[u8]) -> (bool, Option<AppId>) {
    let mut data = vec![240, 0, 32, 41, 2, 24];
    data.extend_from_slice(body);
    data.push(247);
    a.receive_sysex_for_app(MidiPort::Daw, &data, AppId::Daw)
}
fn midi(a: &mut DawApp, status: u8, data1: u8, data2: u8) {
    a.on_midi(MidiEvent {
        port: MidiPort::Daw,
        status,
        data1,
        data2,
    });
}
#[test]
fn no_handshake_required_and_held_pads_release_on_old_channel() {
    let mut a = start_live();
    pad(&mut a, 11, true);
    assert_eq!(sysex(&mut a, &[34, 1]), (true, Some(AppId::Daw)));
    pad(&mut a, 11, false);
    for p in [11, 19, 89, 91] {
        tap(&mut a, p);
    }
    assert_eq!(
        DAW.take(),
        [
            [0x90, 11, 127],
            [0x90, 11, 0],
            [0x95, 36, 127],
            [0x95, 36, 0],
            [0x95, 107, 127],
            [0x95, 107, 0],
            [0x95, 100, 127],
            [0x95, 100, 0],
            [0xb5, 104, 127],
            [0xb5, 104, 0]
        ]
    );
    midi(&mut a, 0x90, 36, 5);
    assert_eq!(color(11), 0);
    midi(&mut a, 0x95, 36, 5);
    assert_eq!(color(11), 5);
    sysex(&mut a, &[34, 2]);
    assert_eq!(color(11), 0);
    tap(&mut a, 81);
    tap(&mut a, 98);
    assert_eq!(
        DAW.take(),
        [
            [0x9d, 81, 127],
            [0x9d, 81, 0],
            [0xbd, 111, 127],
            [0xbd, 111, 0]
        ]
    );
    midi(&mut a, 0xbd, 111, 13);
    assert_eq!(color(98), 13);
    assert!(messages().is_empty());
}
#[test]
fn led_batches_cover_edges_and_validate_before_writing() {
    let mut a = start_live();
    assert!(sysex(&mut a, &[12, 0, 5, 8, 7]).0);
    for i in [11, 21, 81, 91] {
        assert_eq!(color(i), 5);
    }
    for i in [19, 89] {
        assert_eq!(color(i), 7);
    }
    assert!(sysex(&mut a, &[13, 8, 13, 0, 9]).0);
    for i in 91..=98 {
        assert_eq!(color(i), 13);
    }
    for i in 11..=19 {
        assert_eq!(color(i), 9);
    }
    assert!(sysex(&mut a, &[11, 104, 63, 0, 0]).0);
    assert_eq!(color(91), 63);
    for body in [
        &[34, 8][..],
        &[10, 11, 1, 20, 5],
        &[11, 11, 64, 0, 0],
        &[10, 91, 5],
        &[12, 9, 5],
        &[13, 0, 1, 1],
        &[35, 11, 5],
        &[40, 1, 11, 5],
        &[20, 5, 2, 65],
        &[43, 8, 1, 0, 0],
    ] {
        assert!(!sysex(&mut a, body).0, "{body:?}");
    }
    assert_eq!(color(11), 9);
    for (cmd, entry, count) in [
        (10, &[11, 5][..], 80),
        (11, &[89, 63, 2, 3], 80),
        (35, &[0, 104, 5], 80),
        (40, &[0, 111, 21], 80),
        (12, &[1, 5], 9),
    ] {
        let mut b = vec![cmd];
        b.extend(entry.repeat(count));
        assert!(sysex(&mut a, &b).0);
        b.extend(entry);
        assert!(!sysex(&mut a, &b).0);
    }
}
#[test]
fn volume_and_pan_match_171() {
    let mut a = start_live();
    sysex(&mut a, &[34, 4]);
    sysex(&mut a, &[43, 0, 0, 5, 0]);
    midi(&mut a, 0xb0, 21, 16);
    assert_eq!([color(11), color(21)], [5, 0]);
    midi(&mut a, 0xb0, 21, 17);
    assert_eq!(color(21), 5);
    midi(&mut a, 0xb0, 21, 0);
    tap(&mut a, 81);
    for _ in 0..30 {
        a.on_tick();
    }
    let expected: Vec<Vec<u8>> = [12, 24, 36, 48, 60, 72, 84, 96, 108, 120, 127]
        .map(|v| vec![176, 21, v])
        .into();
    assert_eq!(DAW.take(), expected);
    sysex(&mut a, &[34, 5]);
    sysex(&mut a, &[43, 7, 1, 13, 64]);
    assert_eq!([color(38), color(48), color(58), color(68)], [0, 13, 13, 0]);
    tap(&mut a, 18);
    for _ in 0..30 {
        a.on_tick();
    }
    assert_eq!(DAW.take().last().unwrap(), &[176, 28, 0]);
}
#[test]
fn scrolling_loops_stops_and_restores_latest_feedback() {
    let mut a = start_live();
    sysex(&mut a, &[20, 5, 1, 7, 65]);
    midi(&mut a, 0x90, 11, 45);
    assert_ne!(color(11), 45);
    for _ in 0..1008 {
        a.on_tick();
    }
    assert_eq!(DAW.take(), [[240, 0, 32, 41, 2, 24, 21, 247]; 2]);
    sysex(&mut a, &[20]);
    assert_eq!(color(11), 45);
    sysex(&mut a, &[20, 5, 0, 7, 65]);
    for _ in 0..504 {
        a.on_tick();
    }
    assert_eq!(DAW.take(), [[240, 0, 32, 41, 2, 24, 21, 247]]);
    assert_eq!(color(11), 45);
}
#[cfg(feature = "mk2-live-config")]
#[test]
fn mixer_config_is_live_only() {
    let mut s = app::setup::SetupApp::new();
    s.on_enter();
    assert_eq!(color(98), 0);
    tap(&mut s, 12);
    assert_ne!(color(98), 0);
    let mixer = |s: &mut app::setup::SetupApp, pressed| {
        s.on_surface_raw(SurfaceEvent {
            index: 98,
            pressed,
            value: 127,
        })
    };
    mixer(&mut s, true);
    for column in 1..=8 {
        assert_eq!(color(40 + column), 0);
        assert_eq!(color(30 + column), 0);
        assert_ne!(color(20 + column), 0);
        assert_ne!(color(10 + column), 0);
    }
    for p in [48, 37] {
        tap(&mut s, p);
    }
    assert_eq!(settings::get().user_channels, [0, 0]);
    for p in [28, 17, 21, 15] {
        tap(&mut s, p);
    }
    assert_eq!(settings::get().user_channels, [7, 14]);
    assert_eq!(color(28), 0x0057ff);
    assert_eq!(color(17), 0x0057ff);
    mixer(&mut s, false);
    assert_eq!(s.finish_setup(), Some(AppId::Daw));
    let mut a = start_live();
    for layout in [1, 2] {
        sysex(&mut a, &[34, layout]);
        tap(&mut a, 11);
    }
    assert_eq!(
        DAW.take(),
        [
            [0x97, 36, 127],
            [0x97, 36, 0],
            [0x9e, 11, 127],
            [0x9e, 11, 0]
        ]
    );
}

#[test]
fn live_handshake_and_quit_restore_session() {
    let mut a = start_live();
    assert_eq!(sysex(&mut a, &[0x40, 1, 2, 3, 4]), (true, None));
    assert_eq!(DAW.take(), [[240, 0, 32, 41, 2, 24, 64, 47, 27, 247]]);
    sysex(&mut a, &[34, 1]);
    pad(&mut a, 11, true);
    assert_eq!(sysex(&mut a, &[64]), (true, Some(AppId::Daw)));
    tap(&mut a, 11);
    assert_eq!(
        DAW.take(),
        [
            [0x95, 36, 127],
            [0x95, 36, 0],
            [0x90, 11, 127],
            [0x90, 11, 0]
        ]
    );
    let msg = [240, 0, 32, 41, 2, 24, 10, 11, 5, 247];
    assert_eq!(
        a.receive_sysex_for_app(MidiPort::Midi, &msg, AppId::Daw),
        (false, None)
    );
    assert_eq!(
        a.receive_sysex_for_app(MidiPort::Daw, &msg[..9], AppId::Daw),
        (false, None)
    );
}
