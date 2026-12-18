// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

use super::*;
use app::daw::DawApp;

fn live() -> DawApp {
    let mut a = DawApp::new();
    a.on_enter();
    a
}

fn command(a: &mut DawApp, payload: &[u8]) {
    let mut bytes = vec![0xf0, 0, 0x20, 0x29, 2, 0x0e];
    bytes.extend_from_slice(payload);
    bytes.push(0xf7);
    assert_eq!(
        a.receive_sysex_for_app(MidiPort::Daw, &bytes, AppId::Daw),
        (true, Some(AppId::Daw))
    );
}

#[test]
fn live_arrows_and_page_buttons_are_independent() {
    let mut a = live();
    command(&mut a, &[0x10, 1]);
    tap(&mut a, 93);
    tap(&mut a, 11);
    assert!(messages().is_empty());
    assert!(DAW.take().contains(&vec![0x90, 11, 98]));
    tap(&mut a, 94);
    assert!(DAW.take().contains(&vec![0xb0, 94, 127]));
    for (arrow, pitch) in [(80, 48), (70, 36), (91, 35), (92, 36)] {
        tap(&mut a, arrow);
        tap(&mut a, 11);
        assert_eq!(messages(), [[0x90, pitch, 98], [0x80, pitch, 0]]);
    }
    assert!(DAW.take().is_empty());
    pad(&mut a, 11, true);
    a.on_aftertouch(AftertouchEvent {
        index: 11,
        value: 72,
    });
    tap(&mut a, 96);
    pad(&mut a, 11, false);
    assert_eq!(messages(), [[0x90, 36, 98], [0xa0, 36, 72], [0x80, 36, 0]]);
    assert_eq!(color(11), 0);
    tap(&mut a, 94);
    a.on_midi(MidiEvent {
        port: MidiPort::Midi,
        status: 0x90,
        data1: 36,
        data2: 90,
    });
    assert_eq!(color(11), 0x00ff00);
    pad(&mut a, 11, true);
    tap(&mut a, 93);
    assert_eq!(messages(), [[0x90, 36, 98], [0x80, 36, 0]]);
}

#[test]
fn shift_note_and_shift_chord_share_settings() {
    let mut a = live();
    for button in [94, 95] {
        pad(&mut a, 90, true);
        tap(&mut a, button);
        pad(&mut a, 90, false);
        assert_eq!(color(94), color(95));
        assert_ne!(color(94), 0);
        assert_eq!([80, 70, 91, 92].map(color), [0; 4]);
        assert_eq!(color(41), 0xffffff);
        assert!(
            DAW.take()
                .iter()
                .any(|m| m.ends_with(&[0x0e, 0, 5, 0, 0, 0xf7]))
        );
        tap(&mut a, 94);
    }
    command(&mut a, &[0, 5, 0, 0]);
    tap(&mut a, 88); // Scale
    tap(&mut a, 52); // D
    tap(&mut a, 18); // Channel 16
    tap(&mut a, 83); // Three scale degrees per row
    command(&mut a, &[0, 4, 0, 0]);
    assert!(messages().is_empty());
    tap(&mut a, 13);
    tap(&mut a, 21);
    assert_eq!(
        messages(),
        [[0x9f, 41, 98], [0x8f, 41, 0], [0x9f, 43, 98], [0x8f, 43, 0]]
    );
}
