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

#[test]
fn chord_layout_routes_midi_and_releases_shared_voices() {
    let mut a = live();
    command(&mut a, &[0x10, 1]);
    tap(&mut a, 95);
    assert!(
        DAW.take()
            .contains(&vec![0xf0, 0, 0x20, 0x29, 2, 14, 0, 2, 0, 0, 0xf7])
    );
    pad(&mut a, 16, true);
    assert_eq!(messages(), [[144, 60, 98], [144, 67, 98], [144, 63, 98]]);
    assert_eq!(color(13), 0xffffff);
    a.on_aftertouch(AftertouchEvent {
        index: 16,
        value: 75,
    });
    assert_eq!(messages(), [[160, 60, 75], [160, 67, 75], [160, 63, 75]]);
    pad(&mut a, 13, true);
    pad(&mut a, 16, false);
    assert_eq!(
        messages(),
        [[128, 63, 0], [144, 63, 98], [128, 60, 0], [128, 67, 0]]
    );
    tap(&mut a, 80);
    assert!(messages().is_empty());
    pad(&mut a, 13, false);
    assert_eq!(messages(), [[128, 63, 0]]);
    pad(&mut a, 17, true);
    tap(&mut a, 11);
    tap(&mut a, 11);
    assert_eq!(messages(), [[144, 60, 98], [128, 60, 0], [144, 60, 98]]);
    tap(&mut a, 94);
    assert_eq!(messages(), [[128, 60, 0]]);
    tap(&mut a, 11);
    assert_eq!(messages(), [[144, 36, 98], [128, 36, 0]]);
}

#[test]
fn bank_edits_both_orders_lock_clear_and_limit() {
    let mut a = live();
    command(&mut a, &[0, 2, 0, 0]);
    let dim = color(88);
    pad(&mut a, 11, true);
    tap(&mut a, 88);
    pad(&mut a, 11, false);
    assert_eq!(color(88), 0xffffff);
    pad(&mut a, 88, true);
    tap(&mut a, 12);
    pad(&mut a, 88, false);
    tap(&mut a, 18);
    pad(&mut a, 88, true);
    tap(&mut a, 13);
    pad(&mut a, 88, false);
    messages();
    tap(&mut a, 88);
    assert_eq!(
        messages(),
        [[144, 48, 98], [144, 55, 98], [128, 48, 0], [128, 55, 0]]
    );
    pad(&mut a, 60, true);
    tap(&mut a, 88);
    pad(&mut a, 60, false);
    assert_eq!(color(88), dim);
    assert!(messages().is_empty());
    tap(&mut a, 18);
    pad(&mut a, 27, true);
    for p in [11, 12, 13, 14, 15, 21, 22, 23, 24] {
        tap(&mut a, p);
    }
    pad(&mut a, 27, false);
    messages();
    tap(&mut a, 27);
    let notes = messages();
    assert_eq!(notes.len(), 16);
    for (i, n) in [48, 55, 63, 58, 67, 50, 56, 65].into_iter().enumerate() {
        assert_eq!(notes[i], [144, n, 98]);
        assert_eq!(notes[8 + i], [128, n, 0]);
    }
}

#[test]
fn chord_settings_and_midi_boundaries() {
    let mut a = live();
    command(&mut a, &[0, 5, 0, 0]);
    tap(&mut a, 52);
    tap(&mut a, 42);
    tap(&mut a, 18);
    tap(&mut a, 95);
    tap(&mut a, 16);
    assert_eq!(
        messages(),
        [
            [159, 62, 98],
            [159, 69, 98],
            [159, 66, 98],
            [143, 62, 0],
            [143, 69, 0],
            [143, 66, 0]
        ]
    );
    for _ in 0..5 {
        tap(&mut a, 80);
    }
    for scale in (31..=38).chain(41..=48) {
        command(&mut a, &[0, 5, 0, 0]);
        tap(&mut a, scale);
        tap(&mut a, 57);
        tap(&mut a, 95);
        for row in 1..=8 {
            for col in 1..=6 {
                tap(&mut a, row * 10 + col);
            }
        }
        assert!(messages().iter().all(|m| m[1] < 128 && m[2] < 128));
    }
}

#[test]
fn shift_overlay_survives_page_changes_and_restores_feedback() {
    let mut a = live();
    command(&mut a, &[0x10, 1]);
    let row = || [90, 93, 94, 95, 96, 97, 98].map(color);
    let orange = 0xffac2c;
    let shifted = [orange, 0, orange, orange, orange, orange, 0];
    for page in 93..=98 {
        tap(&mut a, page);
        let normal = row();
        pad(&mut a, 90, true);
        assert_eq!(row(), shifted);
        tap(&mut a, 93);
        tap(&mut a, 98);
        pad(&mut a, 90, false);
        assert_eq!(row(), normal);
    }
    for button in [94, 95] {
        tap(&mut a, 95);
        pad(&mut a, 90, true);
        pad(&mut a, button, true);
        assert_eq!(row(), shifted);
        tap(&mut a, 42);
        assert_eq!(row(), shifted);
        pad(&mut a, 90, false);
        assert_eq!(color(94), color(95));
        assert_eq!(color(42), 0xffffff);
        pad(&mut a, button, false);
        assert_eq!(color(95), 0x80ff80);
        tap(&mut a, 13);
        assert_eq!(messages(), [[144, 64, 98], [128, 64, 0]]);
    }
    pad(&mut a, 90, true);
    a.on_midi(MidiEvent {
        port: MidiPort::Daw,
        status: 0xb0,
        data1: 90,
        data2: 22,
    });
    assert_eq!(row(), shifted);
    pad(&mut a, 90, false);
    assert_eq!(color(90), 22);
}

#[test]
fn held_bank_releases_only_the_voices_it_started() {
    let mut a = live();
    tap(&mut a, 95);
    pad(&mut a, 27, true);
    for p in [11, 12, 13] {
        tap(&mut a, p);
    }
    pad(&mut a, 27, false);
    messages();
    pad(&mut a, 27, true);
    assert_eq!(messages(), [[144, 48, 98], [144, 55, 98], [144, 63, 98]]);
    tap(&mut a, 11);
    tap(&mut a, 14);
    assert_eq!(messages(), [[128, 48, 0], [144, 58, 98], [128, 58, 0]]);
    a.on_aftertouch(AftertouchEvent {
        index: 27,
        value: 64,
    });
    assert_eq!(messages(), [[160, 55, 64], [160, 63, 64]]);
    pad(&mut a, 27, false);
    assert_eq!(messages(), [[128, 55, 0], [128, 63, 0]]);
    tap(&mut a, 27);
    assert_eq!(
        messages(),
        [
            [144, 55, 98],
            [144, 63, 98],
            [144, 58, 98],
            [128, 55, 0],
            [128, 63, 0],
            [128, 58, 0]
        ]
    );
}

#[test]
fn octave_change_preserves_held_triad_and_empty_pads_ignore_pressure() {
    let mut a = live();
    tap(&mut a, 95);
    pad(&mut a, 16, true);
    messages();
    tap(&mut a, 80);
    a.on_aftertouch(AftertouchEvent {
        index: 16,
        value: 60,
    });
    pad(&mut a, 16, false);
    assert_eq!(
        messages(),
        [
            [160, 60, 60],
            [160, 67, 60],
            [160, 63, 60],
            [128, 60, 0],
            [128, 67, 0],
            [128, 63, 0]
        ]
    );
    tap(&mut a, 94);
    for _ in 0..8 {
        tap(&mut a, 80);
    }
    pad(&mut a, 88, true);
    a.on_aftertouch(AftertouchEvent {
        index: 88,
        value: 77,
    });
    pad(&mut a, 88, false);
    assert!(messages().is_empty());
}

#[test]
fn notes_first_captures_the_lowest_eight_distinct_pitches() {
    let mut a = live();
    tap(&mut a, 95);
    let keys = [16, 11, 12, 13, 14, 15, 21, 22, 23, 24];
    for key in keys {
        pad(&mut a, key, true);
    }
    tap(&mut a, 27);
    for key in keys {
        pad(&mut a, key, false);
    }
    messages();
    pad(&mut a, 27, true);
    let notes = [48, 50, 55, 56, 58, 60, 63, 65];
    assert_eq!(messages(), notes.map(|n| [144, n, 98]));
    pad(&mut a, 27, false);
    assert_eq!(messages(), notes.map(|n| [128, n, 0]));
}

#[test]
fn only_the_last_pressed_slot_is_edited_until_released() {
    let mut a = live();
    tap(&mut a, 95);
    for (first, last) in [(27, 28), (38, 37)] {
        pad(&mut a, first, true);
        pad(&mut a, last, true);
        tap(&mut a, 11);
        pad(&mut a, last, false);
        tap(&mut a, 12);
        pad(&mut a, first, false);
        messages();
        tap(&mut a, first);
        assert!(messages().is_empty());
        tap(&mut a, last);
        assert_eq!(messages(), [[144, 48, 98], [128, 48, 0]]);
    }
}

#[test]
fn clearing_or_locking_does_not_arm_a_slot_for_recording() {
    let mut a = live();
    tap(&mut a, 95);
    pad(&mut a, 60, true);
    pad(&mut a, 27, true);
    pad(&mut a, 60, false);
    tap(&mut a, 11);
    pad(&mut a, 27, false);
    pad(&mut a, 28, true);
    tap(&mut a, 18);
    tap(&mut a, 18);
    tap(&mut a, 12);
    pad(&mut a, 28, false);
    messages();
    tap(&mut a, 27);
    tap(&mut a, 28);
    assert!(messages().is_empty());
}

#[test]
fn bank_leds_distinguish_edit_play_and_clear() {
    let mut a = live();
    tap(&mut a, 95);
    let idle = color(11);
    pad(&mut a, 27, true);
    assert_eq!(color(27), 0xff0000);
    tap(&mut a, 11);
    assert_eq!(color(11), 0xff0000);
    pad(&mut a, 27, false);
    assert_eq!(color(11), idle);
    assert_eq!(color(27), 0xffffff);
    tap(&mut a, 18);
    pad(&mut a, 27, true);
    assert_eq!(color(27), 0x00ff00);
    assert_eq!(color(11), 0xffffff);
    pad(&mut a, 27, false);
    pad(&mut a, 60, true);
    pad(&mut a, 27, true);
    pad(&mut a, 60, false);
    assert_eq!(color(27), 0xff0000);
    pad(&mut a, 27, false);
    assert_eq!(color(27), 0x505050);
}

#[test]
fn daw_feedback_respects_chord_controls_and_invalid_layouts() {
    let mut a = live();
    command(&mut a, &[0x10, 1]);
    tap(&mut a, 95);
    let clear = color(60);
    for cc in [10, 50, 60, 101, 108] {
        a.on_midi(MidiEvent {
            port: MidiPort::Daw,
            status: 0xb0,
            data1: cc,
            data2: 22,
        });
        assert_eq!(color(cc as usize), if cc == 60 { clear } else { 22 });
    }
    pad(&mut a, 16, true);
    let invalid = [240, 0, 32, 41, 2, 14, 0, 2, 1, 0, 247];
    assert_eq!(
        a.receive_sysex_for_app(MidiPort::Daw, &invalid, AppId::Daw),
        (false, None)
    );
    assert_eq!(color(16), 0xffffff);
    command(&mut a, &[0, 5, 0, 0]);
    pad(&mut a, 16, false);
    assert_eq!(
        messages(),
        [
            [144, 60, 98],
            [144, 67, 98],
            [144, 63, 98],
            [128, 60, 0],
            [128, 63, 0],
            [128, 67, 0]
        ]
    );
}

fn wait_ms(a: &mut DawApp, ms: usize) {
    for _ in 0..ms {
        a.on_tick();
    }
}

fn last_layout() -> [u8; 2] {
    DAW.take()
        .iter()
        .rev()
        .find_map(|msg| {
            if let [0xf0, 0, 32, 41, 2, 14, 0, layout, subpage, 0, 0xf7] = msg.as_slice() {
                Some([*layout, *subpage])
            } else {
                None
            }
        })
        .expect("expected layout notification")
}

#[test]
fn page_taps_latch_and_holds_restore_the_previous_view() {
    let mut a = live();
    command(&mut a, &[0x10, 1]);
    pad(&mut a, 95, true);
    wait_ms(&mut a, 349);
    pad(&mut a, 95, false);
    assert_eq!(color(95), 0x80ff80);
    for button in [93, 94, 96, 97, 98] {
        pad(&mut a, button, true);
        assert_eq!(color(button as usize), 0x80ff80);
        wait_ms(&mut a, 350);
        pad(&mut a, button, false);
        assert_eq!(last_layout(), [2, 0]);
        assert_eq!(color(95), 0x80ff80);
    }
    command(&mut a, &[0, 1, 2, 0]);
    pad(&mut a, 95, true);
    wait_ms(&mut a, 500);
    pad(&mut a, 95, false);
    assert_eq!(last_layout(), [1, 2]);
}

#[test]
fn held_settings_shortcut_restores_instrument_in_either_release_order() {
    for key in [94, 95] {
        for shift_first in [false, true] {
            let mut a = live();
            tap(&mut a, 95);
            pad(&mut a, 90, true);
            pad(&mut a, key, true);
            wait_ms(&mut a, 400);
            if shift_first {
                pad(&mut a, 90, false);
                assert_eq!(color(94), color(95));
            }
            pad(&mut a, key, false);
            if !shift_first {
                assert_eq!(color(95), 0xffac2c);
                pad(&mut a, 90, false);
            }
            assert_eq!(last_layout(), [2, 0]);
            tap(&mut a, 11);
            assert_eq!(messages(), [[144, 48, 98], [128, 48, 0]]);
        }
    }
}

#[test]
fn quick_page_use_releases_voices_and_keeps_settings_changes() {
    let mut a = live();
    pad(&mut a, 95, true);
    pad(&mut a, 11, true);
    pad(&mut a, 95, false);
    pad(&mut a, 11, false);
    assert_eq!(last_layout(), [4, 0]);
    assert_eq!(messages(), [[144, 48, 98], [128, 48, 0]]);
    pad(&mut a, 90, true);
    pad(&mut a, 95, true);
    tap(&mut a, 52);
    pad(&mut a, 95, false);
    pad(&mut a, 90, false);
    assert_eq!(last_layout(), [4, 0]);
    tap(&mut a, 11);
    assert_eq!(messages(), [[144, 38, 98], [128, 38, 0]]);
}

#[test]
fn overlapping_page_holds_return_in_order_and_host_changes_win() {
    let mut a = live();
    for outer_first in [false, true] {
        tap(&mut a, 96);
        pad(&mut a, 94, true);
        pad(&mut a, 95, true);
        wait_ms(&mut a, 400);
        if outer_first {
            pad(&mut a, 94, false);
            assert_eq!(color(95), 0x80ff80);
            pad(&mut a, 95, false);
        } else {
            pad(&mut a, 95, false);
            assert_eq!(last_layout(), [4, 0]);
            pad(&mut a, 94, false);
        }
        assert_eq!(last_layout(), [3, 0]);
    }
    pad(&mut a, 94, true);
    wait_ms(&mut a, 400);
    tap(&mut a, 95);
    pad(&mut a, 94, false);
    assert_eq!(color(95), 0x80ff80);
    pad(&mut a, 94, true);
    wait_ms(&mut a, 400);
    command(&mut a, &[0, 3, 0, 0]);
    pad(&mut a, 94, false);
    assert_eq!(last_layout(), [3, 0]);
}
