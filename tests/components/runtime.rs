// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

// Run the firmware codec, pad engine and real coreFS transactions in the
// existing NOR test harness. Only the device I/O is recorded here.
use crate::{
    END, Error, NOR, Result, START, image, interrupt, ops, protected, reboot, reset, settings,
    storage,
};
use std::cell::RefCell;
#[path = "../../src/app/apptrait.rs"]
mod apptrait;
#[path = "../../src/app/components/mod.rs"]
pub mod components;
#[path = "../../src/app/events.rs"]
mod events;
#[path = "../../src/app/daw/fader.rs"]
pub mod fader;
#[cfg(feature = "launchpad-pro-mk3")]
#[path = "../../src/app/live_midi.rs"]
mod live_midi;
mod daw {
    pub use super::fader;
}
mod performance {
    pub fn apply_velocity_curve(_: u8, value: u8) -> u8 {
        value
    }
}
use crate::sys::midi::MidiPort;
use apptrait::App;
use components::ComponentsApp;
use events::{AftertouchEvent, MidiEvent, SurfaceEvent};
enum AppId {}
const ID: u8 = crate::device::Model::current().product().unwrap();
include!("fixtures.rs");

thread_local! {
    static TX:RefCell<Vec<Vec<u8>>> = RefCell::default();
    static KEYS:RefCell<Vec<(u8,u8,u8)>> = RefCell::default();
}
pub fn send_midi(port: MidiPort, data: &[u8]) {
    #[cfg(feature = "launchpad-pro-mk3")]
    if port == MidiPort::Din {
        assert!(data[0] < 0xf0);
        return;
    }
    assert_eq!(port, MidiPort::Midi);
    TX.with_borrow_mut(|out| out.push(data.to_vec()));
}
pub fn release_keyboard() {
    KEYS.with_borrow_mut(Vec::clear);
}
pub fn keyboard_pad(pad: u8, usage: u8, modifiers: u8, down: bool) {
    KEYS.with_borrow_mut(|held| {
        if down {
            held.push((pad, usage, modifiers));
        } else {
            held.retain(|k| k.0 != pad);
        }
    });
}
pub mod led {
    thread_local! {
        pub static PAD_11: std::cell::Cell<[u8; 3]> = const { std::cell::Cell::new([0; 3]) };
        pub static PAD_61: std::cell::Cell<[u8; 3]> = const { std::cell::Cell::new([0; 3]) };
    }
    pub fn clear() {}
    pub fn set_raw(_: u8, _: u32) {}
    pub fn novation(_: u8, _: u8) {}
    pub fn novation_rgb(v: u8) -> [u8; 3] {
        [v; 3]
    }
    pub fn flash_rgb_raw(_: u8, _: u8, _: u8, _: u8) {}
    pub fn daw_raw(pad: u8, rgb: [u8; 3], _: Option<[u8; 3]>, _: bool) {
        if pad == 11 {
            PAD_11.set(rgb);
        } else if pad == 61 {
            PAD_61.set(rgb);
        }
    }
}
fn drain() -> Vec<Vec<u8>> {
    TX.take()
}
fn press(app: &mut ComponentsApp, index: u8, pressed: bool) {
    app.on_surface(SurfaceEvent {
        index,
        pressed,
        value: 127,
    });
}
fn boot() -> ComponentsApp {
    reset();
    settings::load();
    let mut app = ComponentsApp::new();
    app.on_enter();
    app
}
#[test]
fn all_slots_survive_reboot_and_palette_save() {
    let mut app = boot();
    for slot in 4..12 {
        assert!(app.receive(&template(ID, slot), true));
    }
    settings::update(|s| s.custom_palette = [[[19; 128]; 3]; 3]);
    settings::save();
    reboot();
    settings::load();
    assert_eq!(settings::get().custom_palette, [[[19; 128]; 3]; 3]);
    let mut app = ComponentsApp::new();
    app.on_enter();
    drain();
    for slot in 4..12 {
        press(&mut app, slot_button(ID, slot - 4), true);
        press(&mut app, 81, true);
        press(&mut app, 81, false);
        assert_eq!(
            drain(),
            [
                [144, slot + 36, 127],
                [if ID == 14 { 128 } else { 144 }, slot + 36, 0]
            ]
        );
    }
}
#[test]
fn selecting_the_upload_in_progress_uses_the_committed_mapping_without_rereading() {
    let mut app = boot();
    let frame = template(ID, 5);
    let transfer = components::transfer(app.slot, &frame, &mut || {
        if !app.writing {
            app.writing = true;
            press(&mut app, slot_button(ID, 1), true);
        }
    })
    .unwrap();
    assert_eq!(app.slot, 1);
    // The upload is already committed and decoded. No extra flash access is needed.
    NOR.with_borrow_mut(|n| n.failed = true);
    app.complete(transfer, true);
    NOR.with_borrow_mut(|n| n.failed = false);
    drain();
    press(&mut app, 81, true);
    assert_eq!(drain(), [[144, 41, 127]]);
}

#[test]
fn malformed_upload_never_replaces_a_playing_slot() {
    let mut app = boot();
    let msg = template(ID, 4);
    assert!(app.receive(&msg, true));
    drain();
    press(&mut app, 81, true);
    assert_eq!(drain(), [[144, 40, 127]]);
    let writes = ops();
    for end in 1..msg.len() - 1 {
        let mut bad = msg[..end].to_vec();
        bad.push(247);
        // A whole number of Pro controls is a valid, shorter template.
        if ID == 14 && end >= 16 && (end - 16) % 8 == 0 {
            continue;
        }
        app.receive(&bad, true);
        assert_eq!(ops(), writes, "prefix {end}");
    }
    assert!(drain().is_empty());
    assert_eq!(components::files::Pair::new().read(0).unwrap(), msg);
    app.on_exit();
    assert_eq!(drain(), [[if ID == 14 { 128 } else { 144 }, 40, 0]]);
}
#[cfg(components_keyboard)]
#[test]
fn only_physical_key_presses_can_activate_shortcuts() {
    let mut app = boot();
    let keys = shortcuts(ID);
    assert!(app.receive(&keys, true));
    drain();
    for status in 0x80..=0xef {
        app.on_midi(MidiEvent {
            port: MidiPort::Midi,
            status,
            data1: 6,
            data2: 127,
        });
    }
    assert!(KEYS.take().is_empty());
    press(&mut app, 81, true);
    press(&mut app, 82, true);
    KEYS.with_borrow(|held| assert_eq!(held, &[(0, 6, 3), (1, 7, 8)]));
    assert!(drain().is_empty());
    press(&mut app, slot_button(ID, 1), true);
    assert!(KEYS.take().is_empty());
    press(&mut app, slot_button(ID, 0), true);
    press(&mut app, 81, true);
    app.receive(&template(ID, 4), true);
    assert!(KEYS.take().is_empty());
    app.receive(&keys, true);
    press(&mut app, 82, true);
    app.on_exit();
    assert!(KEYS.take().is_empty());
}

#[test]
fn components_pair_survives_each_interrupted_replacement() -> Result<()> {
    use components::files::Pair;
    reset();
    storage::mount()?;
    let mut slot = Pair::new();
    assert_eq!(slot.read(7)?, [0xf7]);
    assert!(!storage::exists("/novation-components")?);
    let frame = |value| {
        let mut data = [value; 960];
        data[0] = 0xf0;
        data[959] = 0xf7;
        data
    };
    let (a, b, c) = (frame(1), frame(2), frame(3));
    Pair::write(7, &b)?;
    Pair::write(6, &a)?;
    let start = ops();
    Pair::write(7, &b)?;
    assert_eq!(ops(), start);
    let before = image();
    Pair::write(6, &c)?;
    let mut data = [0; 1920];
    assert_eq!(
        storage::read("/novation-components/7-8.syx", &mut data)?,
        data.len()
    );
    assert_eq!(data[..960], c);
    assert_eq!(data[960..], b);
    for cut in 1..=ops() - start {
        interrupt(&before, cut);
        storage::mount()?;
        assert!(Pair::write(6, &c).is_err());
        reboot();
        storage::mount()?;
        assert_eq!(slot.read(7)?, b);
        let left = slot.read(6)?;
        assert!(left == a || left == c);
        protected(&before);
    }
    Ok(())
}

#[test]
fn components_reads_inline_data_and_rejects_bad_crc() -> Result<()> {
    use components::files::Pair;
    reset();
    storage::mount()?;
    storage::mkdir("/novation-components")?;
    storage::write_atomic("/novation-components/1-2.syx", &[0xf0, 1, 0xf7, 0xf7])?;
    let mut slot = Pair::new();
    assert_eq!(slot.read(0)?, [0xf0, 1, 0xf7]);
    Pair::write(1, &[0xf0, 2, 0xf7])?;
    assert_eq!(slot.read(0)?, [0xf0, 1, 0xf7]);
    NOR.with_borrow_mut(|n| {
        let block = n.mem[START..END]
            .chunks_exact_mut(4096)
            .find(|b| &b[16..20] == b"DATA")
            .unwrap();
        block[33] ^= 1;
    });
    let count = ops();
    assert_eq!(slot.read(0), Err(Error::Corrupt));
    assert_eq!(Pair::write(1, &[0xf0, 3, 0xf7]), Err(Error::Corrupt));
    assert_eq!(ops(), count);
    Ok(())
}

#[test]
fn corrupt_pair_boundaries_cannot_replace_the_neighbor() -> Result<()> {
    use components::files::Pair;
    reset();
    storage::mount()?;
    let mut slot = Pair::new();
    assert_eq!(slot.read(8), Err(Error::Bounds));
    storage::mkdir("/novation-components")?;
    for data in [
        &[0xf7][..],
        &[0xf7, 1, 0xf7],
        &[0xf7, 0xf0, 0xf7, 0xf7],
        &[0xf0, 1, 0xf7, 0xf0, 2],
        &[0, 0xf7, 0xf7],
    ] {
        storage::write_atomic("/novation-components/1-2.syx", data)?;
        let before = ops();
        assert_eq!(slot.read(1), Err(Error::Corrupt));
        assert_eq!(Pair::write(0, &template(ID, 4)), Err(Error::Corrupt));
        assert_eq!(ops(), before);
    }
    Ok(())
}

#[test]
fn failed_write_keeps_active_template_and_does_not_acknowledge() {
    let mut app = boot();
    let msg = template(ID, 4);
    app.receive(&msg, true);
    drain();
    press(&mut app, 81, true);
    assert_eq!(drain(), [[144, 40, 127]]);
    NOR.with_borrow_mut(|n| n.ignore_program = true);
    let mut replace = template(ID, 5);
    replace[if ID == 14 { 8 } else { 10 }] = 4;
    app.receive(&replace, true);
    assert!(drain().is_empty());
    press(&mut app, 81, false);
    assert_eq!(drain(), [[if ID == 14 { 128 } else { 144 }, 40, 0]]);
    reboot();
    settings::load();
    assert_eq!(components::files::Pair::new().read(0).unwrap(), msg);
}

#[test]
fn aftertouch_only_while_sounding_and_only_on_pressure_models() {
    let mut app = boot();
    settings::update(|s| s.aftertouch_mode = 1);
    app.receive(&template(ID, 4), true);
    drain();
    let at = AftertouchEvent {
        index: 81,
        value: 47,
    };
    app.on_aftertouch(at);
    assert!(drain().is_empty());
    press(&mut app, 81, true);
    drain();
    app.on_aftertouch(at);
    if cfg!(feature = "pressure-sensitive") {
        assert_eq!(drain(), [[160, 40, 47]]);
    } else {
        assert!(drain().is_empty());
    }
    settings::update(|s| s.aftertouch_mode = 2);
    app.on_aftertouch(at);
    if cfg!(feature = "pressure-sensitive") {
        assert_eq!(drain(), [[208, 47]]);
    } else {
        assert!(drain().is_empty());
    }
    press(&mut app, 81, false);
    drain();
    app.on_aftertouch(at);
    assert!(drain().is_empty());
}

#[cfg(feature = "launchpad-pro-mk3")]
#[test]
fn master_fader_uses_the_project_channel_without_modifying_the_template() {
    let mut app = boot();
    let mut template = fader(ID);
    template[16] = 127;
    app.masters[7] = 13;
    app.receive(&template, true);
    for channel in [13, 4] {
        app.masters[7] = channel;
        press(&mut app, slot_button(ID, 7), true);
        drain();
        press(&mut app, 81, true);
        for _ in 0..30 {
            app.on_tick();
        }
        let packets = drain();
        assert_eq!(packets.last().unwrap(), &[0xb0 | channel, 16, 127]);
        assert!(packets.iter().all(|p| p[0] == 0xb0 | channel));
        press(&mut app, 81, false);
        press(&mut app, slot_button(ID, 0), true);
    }
}

fn fader_app() -> ComponentsApp {
    let mut app = boot();
    app.receive(&fader(ID), true);
    press(&mut app, slot_button(ID, 7), true);
    drain();
    app
}

fn fader_feedback(value: u8) -> MidiEvent {
    MidiEvent {
        port: MidiPort::Midi,
        status: 0xb3,
        data1: 16,
        data2: value,
    }
}

#[test]
fn echoed_fader_keeps_moving_but_a_different_host_value_takes_over() {
    let mut app = fader_app();
    press(&mut app, 81, true);
    let mut last = 0;
    let mut delayed = [None; 36];
    for tick in 0..30 {
        if let Some(value) = delayed[tick] {
            app.on_midi(fader_feedback(value));
        }
        app.on_tick();
        for packet in drain() {
            assert_eq!(packet[..2], [0xb3, 16]);
            assert!(packet[2] > last);
            last = packet[2];
            app.on_midi(fader_feedback(last));
            delayed[tick + 6] = Some(last);
        }
    }
    assert_eq!(last, 127);
    press(&mut app, 81, false);
    press(&mut app, 11, true);
    app.on_tick();
    app.on_tick();
    assert!(!drain().is_empty());
    app.on_midi(fader_feedback(72));
    for _ in 0..25 {
        app.on_tick();
    }
    assert!(drain().is_empty());
}

#[test]
fn fader_retap_between_cc_ticks_finishes_at_the_pressed_position() {
    let mut app = fader_app();
    app.on_midi(fader_feedback(32));
    press(&mut app, 71, true);
    for _ in 0..15 {
        app.on_tick();
    }
    // The sweep has reached 89, but the last transmitted value was 85.
    assert_eq!(drain().last().unwrap(), &[0xb3, 16, 85]);
    press(&mut app, 61, true);
    assert!(drain().is_empty());
    app.on_tick();
    app.on_tick();
    assert_eq!(drain(), [[0xb3, 16, 89]]);
    assert_eq!(led::PAD_61.get(), [5; 3]);
}

#[test]
fn odd_duration_fader_ignores_delayed_echoes_on_either_tick_parity() {
    for offset in 0..=1 {
        let mut app = fader_app();
        for _ in 0..offset {
            app.on_tick();
        }
        app.on_surface(SurfaceEvent {
            index: 81,
            pressed: true,
            value: 126, // 35 ms before rounding to a two-tick boundary.
        });
        for _ in 0..35 {
            app.on_tick();
        }
        let previous = drain().last().unwrap()[2];
        app.on_tick();
        assert_eq!(drain(), [[0xb3, 16, 127]]);
        for _ in 0..6 {
            app.on_tick();
        }
        app.on_midi(fader_feedback(previous));
        app.on_midi(fader_feedback(127));
        press(&mut app, 81, false);
        press(&mut app, 81, true);
        assert_eq!(drain(), [[0xb3, 16, 127]]);
    }
}

#[test]
fn same_position_fader_echo_is_ignored_then_expires() {
    let mut app = fader_app();
    press(&mut app, 11, true);
    press(&mut app, 11, false);
    assert_eq!(drain(), [[0xb3, 16, 0]]);
    app.on_tick();
    press(&mut app, 81, true);
    for _ in 0..6 {
        app.on_tick();
    }
    app.on_midi(fader_feedback(0));
    for _ in 6..20 {
        app.on_tick();
    }
    assert_eq!(drain().last().unwrap(), &[0xb3, 16, 127]);
    app.on_midi(fader_feedback(0));
    press(&mut app, 11, true);
    assert_eq!(drain(), [[0xb3, 16, 0]]);
}

#[test]
fn slow_fader_redraws_zero_after_the_last_cc() {
    let mut app = fader_app();
    app.on_midi(fader_feedback(127));
    assert_ne!(led::PAD_11.get(), [0; 3]);
    app.on_surface(SurfaceEvent {
        index: 11,
        pressed: true,
        value: 1,
    });
    for _ in 0..1999 {
        app.on_tick();
    }
    assert_eq!(drain().last().unwrap(), &[0xb3, 16, 0]);
    app.on_tick();
    assert!(drain().is_empty());
    assert_eq!(led::PAD_11.get(), [0; 3]);
}

#[test]
fn external_toggle_changes_next_tap_without_sending_on_exit() {
    let mut app = boot();
    app.receive(&template(ID, 4), true);
    drain();
    let on = MidiEvent {
        port: MidiPort::Midi,
        status: 0xb1,
        data1: 7,
        data2: 100,
    };
    app.on_midi(on);
    press(&mut app, 82, true);
    press(&mut app, 82, false);
    assert_eq!(drain(), [[0xb1, 7, 10]]);
    app.on_midi(on);
    app.on_exit();
    assert!(drain().is_empty());
}

#[cfg(feature = "pressure-sensitive")]
fn pressure_pair(second_channel: u8) -> ComponentsApp {
    let mut app = boot();
    settings::update(|s| s.aftertouch_mode = 2);
    let mut msg = template(ID, 4);
    // Pad 86 plays a different note. Preserve the Pro MK3 release
    // velocity and the X fixed attack velocity across pressure updates.
    if ID == 14 {
        let pad = 16 + 5 * 8;
        msg[pad + 1] = second_channel;
        msg[pad + 3] = 44;
        msg[pad + 6] = 37;
    } else {
        let pad = 17 + 10 + 3 * 11 + 10;
        msg[pad + 5] = 16 | second_channel;
        msg[pad + 6] = 4;
        msg[pad + 8] = 80;
        msg[pad + 9] = 44;
    }
    app.receive(&msg, true);
    drain();
    press(&mut app, 81, true);
    press(&mut app, 86, true);
    let velocity = if ID == 14 { 127 } else { 80 };
    assert_eq!(
        drain(),
        [[0x90, 40, 127], [0x90 | second_channel, 44, velocity]]
    );
    app
}

#[cfg(feature = "pressure-sensitive")]
fn pressure(app: &mut ComponentsApp, index: u8, value: u8) {
    app.on_aftertouch(AftertouchEvent { index, value });
}

#[cfg(feature = "pressure-sensitive")]
#[test]
fn channel_pressure_follows_the_strongest_pad_before_and_during_release() {
    let mut app = pressure_pair(0);
    let off = if ID == 14 { 128 } else { 144 };
    pressure(&mut app, 81, 100);
    pressure(&mut app, 86, 95);
    assert_eq!(drain(), [[0xd0, 100]]);
    // X can report zero before the physical release.
    pressure(&mut app, 81, 0);
    assert_eq!(drain(), [[0xd0, 95]]);
    press(&mut app, 81, false);
    assert_eq!(drain(), [[off, 40, 0]]);
    press(&mut app, 81, true);
    pressure(&mut app, 81, 110);
    assert_eq!(drain(), [vec![0x90, 40, 127], vec![0xd0, 110]]);
    press(&mut app, 81, false);
    assert_eq!(drain(), [vec![0xd0, 95], vec![off, 40, 0]]);
    press(&mut app, 86, false);
    let velocity = if ID == 14 { 37 } else { 0 };
    assert_eq!(drain(), [vec![0xd0, 0], vec![off, 44, velocity]]);
}

#[cfg(feature = "pressure-sensitive")]
#[test]
fn channel_pressure_resets_on_retrigger_without_changing_velocity() {
    let mut app = pressure_pair(0);
    pressure(&mut app, 86, 95);
    assert_eq!(drain(), [[0xd0, 95]]);
    // Pad 81 is still down but has no pressure.
    press(&mut app, 86, true);
    let (off, release, attack) = if ID == 14 {
        (128, 37, 127)
    } else {
        (144, 0, 80)
    };
    assert_eq!(
        drain(),
        [
            vec![0xd0, 0],
            vec![off, 44, release],
            vec![0x90, 44, attack]
        ]
    );
    app.on_exit();
    assert_eq!(drain(), [[off, 40, 0], [off, 44, release]]);
}

#[cfg(feature = "pressure-sensitive")]
#[test]
fn channel_pressure_ends_on_lift_while_toggle_note_stays_on() {
    let mut app = boot();
    settings::update(|s| s.aftertouch_mode = 2);
    let mut msg = template(ID, 4);
    if ID == 14 {
        msg[16 + 4] = 1; // Toggle note.
    } else {
        msg[17 + 5] = 0x30; // Toggle note with pressure.
        msg[17 + 10 + 5] |= 0x10; // Ignore pressure on the adjacent CC toggle.
    }
    app.receive(&msg, true);
    drain();
    press(&mut app, 81, true);
    assert_eq!(drain(), [[0x90, 40, 127]]);
    // The X sensor filters out a final change smaller than three.
    pressure(&mut app, 81, 60);
    pressure(&mut app, 81, 2);
    press(&mut app, 81, false);
    assert_eq!(drain(), [[0xd0, 60], [0xd0, 2], [0xd0, 0]]);
    press(&mut app, 81, true);
    press(&mut app, 81, false);
    assert_eq!(drain(), [[if ID == 14 { 0x80 } else { 0x90 }, 40, 0]]);
    press(&mut app, 82, true);
    pressure(&mut app, 82, 60);
    press(&mut app, 82, false);
    press(&mut app, 82, true);
    assert_eq!(drain(), [[0xb1, 7, 100], [0xb1, 7, 10]]);
}

#[cfg(feature = "pressure-sensitive")]
#[test]
fn channel_pressure_clears_independent_channels_on_slot_change() {
    let mut app = pressure_pair(15);
    pressure(&mut app, 81, 100);
    pressure(&mut app, 86, 95);
    assert_eq!(drain(), [[0xd0, 100], [0xdf, 95]]);
    press(&mut app, slot_button(ID, 1), true);
    let (off, velocity) = if ID == 14 { (128, 37) } else { (144, 0) };
    assert_eq!(
        drain(),
        [
            vec![0xd0, 0],
            vec![off, 40, 0],
            vec![0xdf, 0],
            vec![off | 15, 44, velocity]
        ]
    );
    press(&mut app, 81, false);
    press(&mut app, 86, false);
    assert!(drain().is_empty());
}

#[test]
fn uncertain_commit_keeps_live_mapping_until_reboot() -> Result<()> {
    let mut app = boot();
    let old = template(ID, 4);
    let mut new = template(ID, 5);
    new[if ID == 14 { 8 } else { 10 }] = 4;
    app.receive(&old, true);
    drain();
    NOR.with_borrow_mut(|n| n.lose_commit_ack = true);
    app.receive(&new, true);
    assert!(drain().is_empty());
    press(&mut app, 81, true);
    assert_eq!(drain(), [[144, 40, 127]]);
    assert_eq!(
        components::files::Pair::new().read(0),
        Err(Error::NotMounted)
    );
    reboot();
    settings::load();
    assert_eq!(components::files::Pair::new().read(0)?, new);
    Ok(())
}
