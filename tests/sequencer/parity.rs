// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

//! Run the same gestures on a freshly booted 483 and a CoreFW Pro MK3.
//! Compare intermediate releases, USB packets and LED values, not just
//! the notes left in the project at the end of the sequence.
use super::{Model, Pad};

type Note = [u8; 3];

struct Pair {
    reference: Pad,
    core: Pad,
}

impl Pair {
    fn new(path: &str) -> Self {
        Self {
            reference: Pad::new(Model::ProMk3, path, true),
            core: Pad::new(Model::ProMk3, "build/lppmk3/fw.bin", false),
        }
    }

    fn key(&mut self, pad: usize, down: bool) -> Vec<Note> {
        let expected = self.reference.press(pad, down);
        let got = self.core.press(pad, down);
        assert_eq!(got, expected, "pad {pad}, pressed={down}");
        got
    }

    fn tap(&mut self, pad: usize) -> Vec<Note> {
        let mut out = self.key(pad, true);
        out.extend(self.key(pad, false));
        out
    }

    fn chord(&mut self, held: usize, tap: usize) {
        self.key(held, true);
        self.tap(tap);
        self.key(held, false);
    }

    fn wait(&mut self, ms: u64) {
        assert_eq!(self.core.wait(ms), self.reference.wait(ms), "wait {ms} ms");
    }

    fn leds(&self, label: &str, pads: impl IntoIterator<Item = usize>) {
        for i in pads {
            let at = i * 3..i * 3 + 3;
            assert_eq!(
                self.core.m.leds()[at.clone()],
                self.reference.m.leds()[at],
                "{label}, pad {i}"
            );
        }
    }

    fn page(&self, label: &str, animated: &[usize]) {
        self.leds(label, (1..=108).filter(|i| !animated.contains(i)));
    }

    fn usb(&mut self, status: u8, a: u8, b: u8) -> Vec<Note> {
        let send = |p: &mut Pad| {
            let cin = if status >= 0xf8 { 15 } else { status >> 4 };
            let cable = if p.stock { 0 } else { 1 };
            assert_eq!(p.m.send(&[[(cable << 4) | cin, status, a, b]]), 1);
            p.wait(20)
        };
        let expected = send(&mut self.reference);
        let got = send(&mut self.core);
        assert_eq!(got, expected, "MIDI {status:02x} {a:02x} {b:02x}");
        got
    }

    fn clock(&mut self, count: usize) -> Vec<Note> {
        (0..count).flat_map(|_| self.usb(0xf8, 0, 0)).collect()
    }

    fn sequence(&mut self) {
        for i in 0..4 {
            self.chord(11 + i, 81 + i);
        }
        self.tap(69);
        self.tap(84);
        self.tap(79);
    }
}

fn gestures(path: &str) {
    let mut p = Pair::new(path);
    p.page("Steps", &[81]);
    p.key(90, true);
    p.page("Shift", &[81]);
    for blocked in [80, 89, 59, 103, 10, 2] {
        p.tap(blocked);
    }
    p.key(90, false);
    assert_eq!(p.tap(11), [[0x90, 36, 127], [0x80, 36, 0]]);
    p.key(11, true);
    p.key(59, true);
    p.tap(82);
    p.key(59, false);
    p.key(11, false);
    p.page("temporary Velocity", &[82]);
    assert_eq!(p.key(82, true), [[0x90, 36, 96]]);
    assert_eq!(p.tap(12), [[0x90, 37, 96]]);
    p.leds("assigned notes", [11, 12, 82]);
    assert_eq!(p.tap(12), [[0x80, 37, 0]]);
    p.tap(12);
    p.key(82, false);
    p.key(11, true);
    p.key(13, true);
    p.tap(82); // the whole chord is not present yet: add only the missing pitch
    p.wait(360);
    p.leds("held chord", [11, 13, 82]);
    p.tap(82); // now remove the entire held chord
    p.key(13, false);
    p.key(11, false);
    assert_eq!(p.tap(82), [[0x90, 37, 96], [0x80, 37, 0]]);
    p.key(50, true);
    p.tap(82);
    p.tap(83);
    p.tap(103);
    p.tap(84);
    p.key(50, false);
    assert_eq!(p.tap(84), [[0x91, 38, 96], [0x81, 38, 0]]);
    p.tap(101);
    p.tap(59);
    p.tap(98);
    p.tap(97);
    p.page("return to Velocity", &[83]);
    p.key(89, true);
    p.key(105, true);
    p.tap(11);
    p.key(105, false);
    p.key(89, false);
    p.page("nested momentary pages", &[83]);
    p.chord(90, 97);
    p.tap(107);
    for blocked in [20, 10, 89, 79, 69, 59, 2] {
        p.tap(blocked);
    }
    p.page("Settings", &[97]);
    p.tap(88);
    p.tap(52);
    p.tap(42);
    p.page("chromatic preview and channels", &[97]);
    p.tap(97);
    assert_eq!(p.tap(11), [[0x93, 38, 127], [0x83, 38, 0]]);
    p.tap(2);
    p.tap(101);
    p.leds("Mute", [2, 101, 103, 105, 107]);
    p.tap(2);
    p.leds("track selection", [2, 101, 103, 105, 107]);
}

fn parameters(path: &str) {
    let mut p = Pair::new(path);
    p.key(82, true);
    p.tap(11);
    p.tap(59);
    assert_eq!(p.tap(41), [[0x80, 36, 0], [0x90, 36, 8]]);
    p.tap(12);
    p.page("mixed velocities", &[82]);
    p.key(82, false);
    for pad in (41..=48).chain(31..=38) {
        p.tap(pad);
        p.leds("Velocity bar", (41..=48).chain(31..=38));
    }
    p.page("Velocity", &[82]);
    p.tap(49);
    p.page("Probability", &[82]);
    p.tap(43);
    p.page("reduced probability", &[82]);
    p.tap(39);
    p.tap(48);
    p.page("Mutation", &[82]);
    p.tap(29);
    p.page("Micro Steps", &[82]);
    p.chord(60, 82);
    p.key(11, true);
    for i in 41..=46 {
        p.tap(i);
    }
    p.key(11, false);
    p.page("all six microsteps", &[82]);
    p.key(82, true);
    p.wait(180);
    p.key(82, false);
    p.chord(82, 11);
    assert!(p.tap(82).is_empty());
    p.tap(79);
    p.chord(11, 82);
    p.key(82, true);
    p.wait(340);
    p.tap(85);
    for key in [82, 83, 84, 85] {
        for pad in [&p.core, &p.reference] {
            let [r, g, b] = pad.m.leds()[key * 3..key * 3 + 3].try_into().unwrap();
            assert!(r == 0 && b == 0 && g > 0, "gate pad {key}");
        }
    }
    p.key(82, false);
    p.tap(69);
    p.tap(84);
    p.chord(90, 86);
    p.page("wraparound loop", &[82]);
    for page in [7, 8] {
        p.chord(90, page);
        for i in 0..10 {
            p.page(&format!("page {page}, increment {i}"), &[page]);
            p.tap(80);
        }
    }
}

fn scales(path: &str) {
    let mut p = Pair::new(path);
    // Seed all 12 semitones in Drum, then reinterpret the unchanged events
    // on a Scale track. Compare the play area and the stored notes.
    for (step, keys) in [
        (82, &[11, 12, 13, 14, 21, 22, 23, 24][..]),
        (83, &[31, 32, 33, 34][..]),
    ] {
        p.key(step, true);
        for &key in keys {
            p.tap(key);
        }
        p.key(step, false);
    }
    for i in 0..16 {
        p.chord(90, 97);
        if i == 0 {
            p.tap(87);
        }
        p.tap(41 + i % 8 - 10 * (i / 8));
        p.tap(97);
        for key in 11..=18 {
            p.tap(key);
        }
        p.tap(82);
        p.tap(83);
    }
    p.chord(90, 97);
    p.tap(52);
    p.tap(88);
    p.tap(97);
    for key in [
        11, 12, 13, 14, 15, 16, 17, 18, 21, 22, 23, 24, 25, 26, 27, 28, 31, 82, 83,
    ] {
        p.tap(key);
    }
}

fn external(path: &str) {
    let mut p = Pair::new(path);
    p.sequence();
    assert!(p.usb(0xfa, 0, 0).is_empty());
    p.wait(300);
    assert_eq!(p.clock(1), [[0x90, 36, 96]]);
    assert!(p.clock(5).is_empty());
    assert_eq!(p.clock(1), [[0x80, 36, 0], [0x90, 37, 96]]);
    p.clock(5);
    p.usb(0xfc, 0, 0);
    p.usb(0xfb, 0, 0);
    assert_eq!(p.clock(1), [[0x90, 38, 96]]);
    p.usb(0xfc, 0, 0);
    // Stop before the very first external clock. Continue starts
    // the chord on F8 and the 483 resumes counting one pulse later.
    p.usb(0xfa, 0, 0);
    p.usb(0xfc, 0, 0);
    p.usb(0xfb, 0, 0);
    assert_eq!(p.clock(1), [[0x90, 36, 96]]);
    assert!(p.clock(6).is_empty());
    assert_eq!(p.clock(1), [[0x80, 36, 0], [0x90, 37, 96]]);
    p.usb(0xfc, 0, 0);
    p.tap(103);
    p.tap(10);
    p.usb(0xfa, 0, 0);
    p.clock(4);
    // A channel-5 E is heard and recorded on track 2 as E flat in C minor.
    assert_eq!(p.usb(0x94, 64, 87), [[0x91, 63, 87]]);
    p.clock(4);
    p.usb(0x84, 64, 0);
    p.usb(0xfc, 0, 0);
    p.leds("Record disarmed", [10, 20]);
    assert!(p.tap(81).is_empty());
    assert_eq!(p.tap(82), [[0x91, 63, 87], [0x81, 63, 0]]);
    p.chord(90, 40);
    p.tap(10);
    p.usb(0xfa, 0, 0);
    p.clock(3);
    p.usb(0x90, 60, 101);
    p.clock(4);
    p.usb(0x90, 60, 0);
    p.usb(0xfc, 0, 0);
    p.tap(29);
    // Let the entire 100 ms strum finish before lifting the pad.
    // The two surface scanners have different release latencies.
    p.key(81, true);
    p.wait(80);
    p.key(81, false);
    assert_eq!(p.tap(44), [[0x91, 60, 101], [0x81, 60, 0]]);
    assert!(p.tap(41).is_empty());
}

fn subdivisions_and_input(path: &str) {
    let mut p = Pair::new(path);
    p.chord(11, 81);
    p.chord(12, 82);
    p.tap(29);
    p.key(42, true);
    assert!(p.tap(82).is_empty());
    assert_eq!(p.tap(11), [[0x90, 36, 96]]);
    p.leds("subdivision follows step", [11, 12, 41, 42, 82]);
    assert_eq!(p.key(42, false), [[0x80, 36, 0]]);
    assert_eq!(p.tap(41), [[0x90, 37, 96], [0x80, 37, 0]]);
    assert_eq!(p.tap(42), [[0x90, 36, 96], [0x80, 36, 0]]);
    p.key(81, true);
    p.tap(43);
    // Releasing just the microstep leaves step 1 open for editing.
    assert_eq!(p.tap(13), [[0x90, 38, 96]]);
    assert_eq!(p.key(81, false), [[0x80, 38, 0]]);
    assert_eq!(
        p.tap(81),
        [[0x90, 36, 96], [0x90, 38, 96], [0x80, 36, 0], [0x80, 38, 0]]
    );

    p.tap(79);
    assert_eq!(p.usb(0x90, 36, 111), [[0x90, 36, 111]]);
    assert!(p.usb(0x90, 36, 31).is_empty());
    assert!(p.usb(0x86, 36, 0).is_empty());
    assert_eq!(p.key(11, true), [[0x80, 36, 0], [0x90, 36, 127]]);
    assert!(p.usb(0x80, 36, 0).is_empty());
    assert_eq!(p.key(11, false), [[0x80, 36, 0]]);
    p.key(11, true);
    assert_eq!(p.usb(0x92, 36, 97), [[0x80, 36, 0], [0x90, 36, 97]]);
    assert!(p.key(11, false).is_empty());
    p.usb(0x82, 36, 0);

    p.tap(103);
    assert_eq!(p.usb(0x90, 61, 100), [[0x91, 62, 100]]);
    assert_eq!(p.usb(0x90, 62, 80), [[0x81, 62, 0], [0x91, 62, 80]]);
    assert!(p.usb(0x90, 61, 120).is_empty());
    assert!(p.usb(0x80, 61, 0).is_empty());
    assert_eq!(p.usb(0x80, 62, 0), [[0x81, 62, 0]]);
    p.tap(101);
    for n in 60..72 {
        assert_eq!(p.usb(0x93, n, 86), [[0x90, n, 86]]);
    }
    p.tap(10);
    p.tap(2);
    p.tap(98);
    p.tap(82);
    p.tap(97);
    p.leds(
        "input, arm and mute layer across a project load",
        [2, 10, 101, 103],
    );
    for n in 60..72 {
        assert_eq!(p.usb(0x83, n, 0), [[0x80, n, 0]]);
    }
    p.tap(2);
    // A changed output channel must never strand a note on the old
    // channel. 483 itself omits this Note Off.
    p.usb(0x90, 72, 78);
    p.chord(90, 97);
    assert_eq!(p.core.tap(12), [[0x80, 72, 0]]);
    assert!(p.core.wait(30).is_empty());
}

fn gate_priority(path: &str) {
    let mut p = Pair::new(path);
    for (step, keys, end) in [
        (81, &[11, 12, 13, 14, 21][..], 88),
        (82, &[31, 32, 33][..], 84),
        (83, &[34, 14, 41][..], 87),
    ] {
        p.key(step, true);
        for &key in keys {
            p.tap(key);
        }
        p.key(step, false);
        p.key(step, true);
        p.wait(340);
        p.tap(end);
        p.key(step, false);
    }
    p.usb(0xfa, 0, 0);
    p.clock(12);
    assert_eq!(
        p.clock(1),
        [
            [0x80, 39, 0],
            [0x80, 44, 0],
            [0x80, 45, 0],
            [0x90, 47, 96],
            [0x90, 39, 96],
            [0x90, 48, 96],
        ]
    );
    p.usb(0xfc, 0, 0);
    // The first three microsteps of the 1/32T grid hit on the same
    // clock. The voice order within each chord must still be preserved.
    let mut p = Pair::new(path);
    p.tap(29);
    for k in 11..=13 {
        p.key(k, true);
        p.tap(41);
        p.tap(42);
        if k != 13 {
            p.tap(43);
        }
        p.key(k, false);
    }
    p.tap(69);
    p.tap(48);
    p.tap(79);
    p.usb(0xfa, 0, 0);
    assert_eq!(p.clock(1).len(), 13);
    p.clock(3);
    p.usb(0xfc, 0, 0);
}

/// A manual range is queued on all tracks, then latched when track 1
/// finishes. With coprime lengths the order is audible several bars later.
fn scenes(path: &str) {
    let mut p = Pair::new(path);
    for track in [105, 107] {
        p.tap(track);
        p.tap(69);
        p.tap(81);
        p.tap(79);
    }
    p.tap(101);
    for (track, pattern, len, first) in [
        (101, 81, 2, 11),
        (101, 82, 4, 41),
        (103, 83, 3, 11),
        (103, 84, 3, 21),
    ] {
        p.tap(89);
        p.tap(pattern);
        p.tap(track);
        for i in 0..len {
            p.chord(first + i, 81 + i);
        }
        p.tap(69);
        p.tap(80 + len);
        p.tap(79);
    }
    p.tap(101);
    p.tap(89);
    p.key(22, true);
    p.tap(82);
    p.tap(84);
    p.key(22, false);
    p.tap(21);
    p.usb(0xfa, 0, 0);
    p.clock(18);
    p.chord(21, 22);
    let stream = p.clock(90);
    let pitches = |status| {
        stream
            .iter()
            .filter(|n| n[0] == status)
            .map(|n| n[1])
            .collect::<Vec<_>>()
    };
    assert_eq!(
        pitches(0x90),
        [37, 36, 37, 36, 37, 36, 37, 48, 49, 50, 51, 36, 37, 36, 37]
    );
    assert_eq!(
        pitches(0x91),
        [36, 38, 39, 36, 38, 39, 48, 50, 51, 48, 50, 51, 36, 38, 39]
    );
    p.chord(90, 22);
    p.clock(42);
    p.usb(0xfc, 0, 0);
}

fn project_boundary(path: &str) {
    let mut p = Pair::new(path);
    for (slot, first) in [(81, 11), (82, 13)] {
        if slot == 82 {
            p.tap(slot);
            p.tap(97);
        }
        p.chord(first, 81);
        p.chord(first + 1, 82);
        p.tap(69);
        p.tap(82);
        p.tap(79);
        p.tap(98);
        p.chord(90, 98);
        p.tap(slot);
        p.wait(700);
    }
    p.tap(81);
    p.usb(0xfa, 0, 0);
    assert_eq!(p.clock(1), [[0x90, 36, 96]]);
    p.tap(82);
    assert_eq!(p.clock(6), [[0x80, 36, 0], [0x90, 37, 96]]);
    // The old gate ends at preload, five pulses ahead of the downbeat.
    assert_eq!(p.clock(1), [[0x80, 37, 0]]);
    assert!(p.clock(4).is_empty());
    assert_eq!(p.clock(1), [[0x90, 38, 96]]);
    p.clock(7);
    p.tap(81);
    // A request past the preload point waits another full cycle.
    assert_eq!(p.clock(5), [[0x80, 39, 0], [0x90, 38, 96]]);
    p.usb(0xfc, 0, 0);
    p.usb(0xfa, 0, 0);
    assert_eq!(p.clock(1), [[0x90, 38, 96]]);
    p.clock(12);
    p.leds("Stop cancels the queued project", [81, 82]);
    p.usb(0xfc, 0, 0);
}

fn preview_order(path: &str) {
    let mut p = Pair::new(path);
    p.tap(29);
    p.chord(46, 13);
    p.chord(41, 12);
    p.chord(42, 14);
    p.tap(59);
    assert_eq!(p.key(81, true), [[0x90, 37, 96], [0x90, 39, 96]]);
    p.wait(120);
    // Velocity and gate refresh immediately in voice order. A tap on
    // the same step still staggers its three attacks across 100 ms.
    for (pad, v) in [(42, 16), (84, 16)] {
        if pad == 84 {
            p.wait(300);
        }
        assert_eq!(
            p.key(pad, true),
            [
                [0x80, 38, 0],
                [0x80, 37, 0],
                [0x80, 39, 0],
                [0x90, 38, v],
                [0x90, 37, v],
                [0x90, 39, v]
            ]
        );
        p.key(pad, false);
    }
    assert_eq!(
        p.key(81, false),
        [[0x80, 38, 0], [0x80, 37, 0], [0x80, 39, 0]]
    );
    p.usb(0x93, 65, 84);
    p.usb(0x90, 70, 95);
    p.usb(0x91, 48, 65);
    p.key(11, true);
    assert_eq!(
        p.tap(103),
        [[0x80, 36, 0], [0x80, 70, 0], [0x80, 48, 0], [0x80, 65, 0]]
    );
    p.key(11, false);
}

fn overlap_recording(path: &str) {
    let mut p = Pair::new(path);
    p.tap(10);
    p.usb(0xfa, 0, 0);
    p.clock(1);
    p.key(11, true);
    p.clock(6);
    assert_eq!(p.usb(0x90, 36, 85), [[0x80, 36, 0], [0x90, 36, 85]]);
    p.clock(3);
    assert!(p.key(11, false).is_empty());
    p.clock(9);
    p.usb(0x80, 36, 0);
    p.usb(0xfc, 0, 0);
    // The second take lasts 13 clocks from its quantized onset. Letting
    // go of the pad partway through it must not truncate the keyboard.
    p.usb(0xfa, 0, 0);
    assert_eq!(p.clock(1), [[0x90, 36, 127]]);
    p.clock(5);
    assert_eq!(p.clock(1), [[0x80, 36, 0], [0x90, 36, 85]]);
    assert!(p.clock(12).is_empty());
    assert_eq!(p.clock(1), [[0x80, 36, 0]]);
    p.usb(0xfc, 0, 0);

    // In C minor C# becomes D. A second channel playing the same key
    // after a switch to Chromatic must not leave the old D sounding.
    p.tap(103);
    assert_eq!(p.usb(0x90, 61, 93), [[0x91, 62, 93]]);
    p.chord(90, 97);
    p.tap(88);
    let send = |pad: &mut Pad| {
        assert_eq!(
            pad.m
                .send(&[[if pad.stock { 9 } else { 25 }, 0x91, 61, 84]]),
            1
        );
        pad.wait(20)
    };
    assert_eq!(send(&mut p.reference), [[0x91, 61, 84]]);
    assert_eq!(send(&mut p.core), [[0x81, 62, 0], [0x91, 61, 84]]);
    assert_eq!(p.usb(0x80, 61, 0), [[0x81, 61, 0]]);
    assert!(p.usb(0x81, 61, 0).is_empty());
}

fn clock_lights(path: &str) {
    let mut p = Pair::new(path);
    p.tap(89);
    p.usb(0xfa, 0, 0);
    p.clock(1);
    p.tap(82);
    for beat in 0..4 {
        // Sample away from edges. A pause must leave the flash phase
        // unchanged and the current selection continues to pulse over
        // two straight beats independently of step length.
        p.clock(5);
        p.leds("pattern first half", [82]);
        p.wait(295);
        p.leds("paused pattern first half", [82]);
        p.clock(12);
        p.leds("pattern second half", [82]);
        let at = 81 * 3;
        let (a, b) = (p.reference.m.leds()[at], p.core.m.leds()[at]);
        assert!(a.abs_diff(b) <= 16, "beat {beat}: 483={a} CoreFW={b}");
        p.clock(7);
    }
    p.chord(22, 23);
    p.clock(3);
    for _ in 0..4 {
        p.clock(6);
        p.leds("queued scene range", [22, 23, 81, 83, 85, 87]);
    }
    p.tap(98);
    p.tap(82);
    for _ in 0..4 {
        p.clock(6);
        p.leds("queued project", [81, 82]);
    }
    p.usb(0xfc, 0, 0);
}

fn print_selection(path: &str) {
    let mut p = Pair::new(path);
    for pad in [&mut p.reference, &mut p.core] {
        print_enabled(pad, true);
    }
    p.chord(11, 81);
    p.tap(89);
    p.tap(82);
    p.tap(79);
    p.chord(12, 81);
    p.tap(89);
    p.chord(22, 82);
    p.tap(81);
    p.usb(0xfa, 0, 0);
    p.clock(1);
    p.tap(22);
    p.key(19, true);
    let expected = capture_print(&mut p.reference, 101);
    let got = capture_print(&mut p.core, 101);
    assert_eq!(expected, got);
    assert_eq!(got[1][25], 37, "Print queued scene");
    p.key(19, false);
    p.chord(90, 98);
    p.tap(98);
    p.wait(800);
    p.usb(0xfc, 0, 0);
    p.reference.reboot();
    p.core.reboot();
    assert_eq!(
        p.tap(81),
        [[0x90, 37, 96], [0x80, 37, 0]],
        "Save queued scene"
    );
}

/// With a quarter-note sync rate the return leg of an otherwise empty
/// ping-pong pattern can exceed the two MIDI data bytes for relative time.
fn print_sparse(path: &str) {
    let mut p = Pair::new(path);
    for pad in [&mut p.reference, &mut p.core] {
        print_enabled(pad, true);
    }
    p.chord(11, 81);
    p.key(81, true);
    p.wait(340);
    p.tap(58);
    p.key(81, false);
    p.tap(69);
    p.tap(41);
    p.tap(37);
    p.tap(89);
    p.key(50, true);
    for i in [81, 82, 71, 72, 61, 62, 51, 52] {
        p.tap(i);
    }
    p.key(50, false);
    p.chord(81, 52);
    p.key(19, true);
    let original = capture_print(&mut p.reference, 101);
    let core = capture_print(&mut p.core, 101);
    assert!(
        original[1][1..original[1].len() - 1]
            .iter()
            .any(|b| *b >= 128)
    );
    for f in &core {
        assert!(f[1..f.len() - 1].iter().all(|b| *b < 128));
    }
    assert_eq!(core.len(), 19);
    let read = |data: &[u8]| data.iter().fold(0u32, |v, b| (v << 7) + u32::from(*b));
    for (i, f) in core[1..17].iter().enumerate() {
        let start = read(&f[18..21]) + read(&f[21..23]);
        assert_eq!(start, (i as u32 / 2) * 32000 + (i as u32 % 2) * 31500);
        assert_eq!(read(&f[23..25]), 16000);
    }
    assert_eq!(read(&core[17][18..21]), 256000);
}

fn live_overlap(path: &str) {
    let mut p = Pair::new(path);
    for pad in [&mut p.reference, &mut p.core] {
        master_template(pad);
    }
    // Note, Chord, and a master-channel Custom pad use different pitches.
    for (source, page, key, n) in [(11, 94, 11, 36), (41, 95, 11, 48), (21, 96, 81, 40)] {
        p.chord(source, 81);
        p.tap(page);
        let on = [0x90, n, 127];
        let off = [0x80, n, 0];
        let step = [0x90, n, 96];
        // Pattern first. Releasing the pad does not truncate its gate.
        p.usb(0xfa, 0, 0);
        assert_eq!(p.clock(1), [step]);
        assert_eq!(p.tap(key), [off, on]);
        assert_eq!(p.clock(6), [off]);
        p.usb(0xfc, 0, 0);
        // Instrument first. Stopping transport must leave it held.
        assert_eq!(p.key(key, true), [on]);
        p.usb(0xfa, 0, 0);
        assert_eq!(p.clock(1), [off, step]);
        assert!(p.usb(0xfc, 0, 0).is_empty());
        assert_eq!(p.key(key, false), [off]);
        // Changing pages releases only the departing surface.
        p.usb(0xfa, 0, 0);
        p.clock(1);
        p.key(key, true);
        assert!(p.tap(97).is_empty());
        p.key(key, false);
        assert_eq!(p.usb(0xfc, 0, 0), [off]);
        p.chord(60, 81);
    }
    p.chord(11, 81);
    p.chord(90, 94);
    p.tap(22);
    p.tap(94);
    p.usb(0xfa, 0, 0);
    p.clock(1);
    assert_eq!(p.tap(11), [[0x91, 36, 127], [0x81, 36, 0]]);
    assert_eq!(p.usb(0xfc, 0, 0), [[0x80, 36, 0]]);
    p.tap(95);
    for pad in [13, 16, 26] {
        p.key(pad, true);
    }
    let releases = p.tap(97);
    assert_eq!(
        releases.iter().map(|n| n[1]).collect::<Vec<_>>(),
        [62, 68, 65, 60, 67, 63]
    );
}

fn record_preference(path: &str) {
    let mut p = Pair::new(path);
    for playing in [false, true] {
        if playing {
            p.tap(20);
        }
        p.chord(90, 40);
        if playing {
            p.tap(20);
        }
        p.reference.reboot();
        p.core.reboot();
        p.key(90, true);
        p.leds("persistent Record Quantize", [40]);
        let c = &p.core.m.leds()[120..123];
        assert_eq!(c, if playing { &[0, 255, 93] } else { &[61, 0, 0] });
        p.key(90, false);
    }
}

fn recording_chords(path: &str) {
    let mut p = Pair::new(path);
    p.tap(10);
    p.usb(0xfa, 0, 0);
    p.clock(1);
    // Ninth attack replaces the first. Reverse key-up order must not
    // reverse the recorded chord, even if it is longer than a step.
    for n in 60..69 {
        p.usb(0x90, n, n + 10);
    }
    p.clock(10);
    for n in (60..69).rev() {
        p.usb(0x80, n, 0);
    }
    p.usb(0xfc, 0, 0);
    p.usb(0xfa, 0, 0);
    let order = [68, 61, 62, 63, 64, 65, 66, 67];
    assert_eq!(p.clock(1), order.map(|n| [0x90, n, n + 10]));
    assert!(p.clock(10).is_empty());
    assert_eq!(p.clock(1), order.map(|n| [0x80, n, 0]));
    p.usb(0xfc, 0, 0);
    p.chord(60, 81);
    // Stop with a key still down at clock nine. Quantized Stop rounds
    // down to one whole step. A normal release would keep nine clocks.
    p.tap(10);
    p.usb(0xfa, 0, 0);
    p.usb(0x90, 48, 90);
    p.clock(9);
    p.usb(0xfc, 0, 0);
    p.usb(0x80, 48, 0);
    p.usb(0xfa, 0, 0);
    assert_eq!(p.clock(1), [[0x90, 48, 90]]);
    assert!(p.clock(5).is_empty());
    assert_eq!(p.clock(1), [[0x80, 48, 0]]);
    p.key(90, true);
    p.leds("no Continue while already playing", [20]);
    p.key(90, false);
    p.usb(0xfc, 0, 0);
}

fn repeated_tempo_view(path: &str) {
    let mut p = Pair::new(path);
    for (key, layout) in [(7, 15), (8, 16)] {
        p.chord(90, key);
        p.key(90, true);
        for pad in [&mut p.reference, &mut p.core] {
            let cable = if pad.stock { 0x20 } else { 0 };
            for down in [true, false] {
                pad.m.button(key, if down { 1.0 } else { 0.0 });
                pad.m.run_until_us(pad.m.time_us() + 440000).unwrap();
                let reply: Vec<_> = pad
                    .m
                    .drain()
                    .into_iter()
                    .filter(|e| e[0] & 0xf0 == cable)
                    .collect();
                assert_eq!(
                    reply,
                    [
                        [cable | 4, 240, 0, 32],
                        [cable | 4, 41, 2, 14],
                        [cable | 4, 0, layout, 0],
                        [cable | 6, 0, 247, 0]
                    ]
                );
            }
        }
        p.key(90, false);
    }
}

fn pattern_editor(path: &str) {
    let mut p = Pair::new(path);
    for (pattern, note) in [(81, 11), (82, 12), (71, 13)] {
        p.tap(89);
        p.tap(pattern);
        p.tap(79);
        p.chord(note, 81);
    }
    p.tap(89);
    p.tap(81);
    p.key(50, true);
    p.tap(82);
    p.tap(71);
    p.key(50, false);
    p.wait(160);
    p.leds("chain stays selected", [81, 82, 72]);
    p.tap(79);
    assert_eq!(p.tap(81)[0], [144, 37, 96]);
    p.chord(14, 82);
    p.usb(0xfa, 0, 0);
    assert_eq!(p.clock(1), [[144, 36, 96]]);
    p.usb(0xfc, 0, 0);
    assert!(p.tap(82).is_empty());
    p.tap(89);
    p.tap(71);
    p.tap(79);
    assert_eq!(p.tap(82)[0], [144, 39, 96]);
    p.tap(89);
    p.chord(60, 82);
    p.tap(79);
    assert!(p.tap(81).is_empty());
    p.usb(0xfb, 0, 0);
    p.usb(0xfc, 0, 0);
    assert_eq!(p.tap(81)[0], [144, 37, 96]);
}

fn multi_track_chains(path: &str) {
    let mut p = Pair::new(path);
    p.tap(89);
    p.key(82, true);
    p.key(84, true);
    for i in [72, 54, 71, 74, 21] {
        p.tap(i);
    }
    p.key(84, false);
    p.key(82, false);
    p.tap(22);
    p.key(21, true);
    p.wait(250);
    p.leds(
        "two pattern chains in one scene",
        [81, 82, 71, 72, 61, 83, 84, 73, 74, 63, 64, 53, 54, 21],
    );
    p.key(21, false);
    p.key(24, true);
    for i in [28, 23, 25] {
        p.tap(i);
    }
    p.key(24, false);
    p.leds(
        "both endpoints survive an interior tap",
        [21, 22, 24, 25, 26, 27, 28, 11],
    );
    p.tap(22);
    p.chord(11, 82);
    p.key(11, true);
    p.wait(220);
    p.chord(2, 103);
    p.key(11, false);
    p.leds("released scene after temporary Mute", [21, 22, 81]);
    p.key(11, true);
    p.wait(220);
    p.chord(98, 82);
    p.key(11, false);
    p.leds("release cannot launch across project change", [11, 22]);
}

fn pad_attacks(path: &str) {
    let mut p = Pair::new(path);
    let touch = |pad: &mut Pad, level: f32| {
        pad.m.button(11, level);
        let mut events = pad.wait(10);
        pad.m.button(11, 0.);
        events.extend(pad.wait(24));
        events
    };
    assert_eq!(touch(&mut p.core, 0.4), [[144, 36, 127], [128, 36, 0]]);
    assert_eq!(touch(&mut p.reference, 0.4), [[144, 36, 38], [128, 36, 0]]);
    // CoreFW defaults to fixed velocity. Enable the global setting,
    // then compare every reachable normalized attack on every curve.
    for (j, threshold) in [0x80u32, 0x260, 0x440, 0x620].into_iter().enumerate() {
        for curve in 0..3 {
            p.key(100, true);
            p.wait(540);
            p.tap(102);
            if j == 0 && curve == 0 {
                p.core.tap(31);
            }
            p.tap(21 + curve);
            p.tap(25 + j);
            p.key(100, false);
            p.wait(180);
            assert!(touch(&mut p.core, threshold as f32 / 3136.).is_empty());
            for bin in 0..256 {
                let raw = threshold + ((3155 - threshold) * (3 * bin + 1)).div_ceil(768);
                let value = (raw.min(3136) as f32) / 3136.;
                let expected = touch(&mut p.reference, value);
                assert_eq!(
                    expected.len(),
                    2,
                    "threshold {j}, curve {curve}, input {raw}"
                );
                assert_eq!(
                    touch(&mut p.core, value),
                    expected,
                    "threshold {j}, curve {curve}, input {raw}"
                );
            }
        }
    }
    p.key(100, true);
    p.wait(540);
    for k in [102, 22, 25] {
        p.tap(k);
    }
    p.key(100, false);
    p.wait(200);
    for pad in [&mut p.reference, &mut p.core] {
        // The peak, not the first or the last sample, decides the velocity.
        for value in [0.2, 0.5, 0.4] {
            pad.m.button(11, value);
            assert!(pad.wait(1).is_empty());
        }
        assert_eq!(pad.wait(8), [[144, 36, 51]]);
        pad.press(11, false);
        for key in [11, 21, 31, 42, 12] {
            pad.m.button(key, 1.);
        }
        let notes = [49, 44, 40, 36, 37];
        assert_eq!(pad.wait(7), notes.map(|n| [144, n, 127]));
        for key in [11, 21, 31, 42, 12] {
            pad.m.button(key, 0.);
        }
        assert_eq!(pad.wait(26), notes.map(|n| [128, n, 0]));
        for key in [11, 81] {
            pad.m.button(key, 1.);
        }
        assert_eq!(pad.wait(7), [[144, 36, 96]]);
        for key in [11, 81] {
            pad.m.button(key, 0.);
        }
        assert_eq!(pad.wait(26), [[128, 36, 0]]);
    }
    p.chord(60, 81);
    p.tap(10);
    p.usb(0xfa, 0, 0);
    p.clock(1);
    for pad in [&mut p.reference, &mut p.core] {
        pad.m.button(11, 0.4);
        assert_eq!(pad.wait(36), [[144, 36, 38]]);
    }
    p.clock(6);
    p.key(11, false);
    p.usb(0xfc, 0, 0);
    p.wait(200);
    p.chord(90, 98);
    p.tap(98);
    p.wait(1200);
    for pad in [&mut p.reference, &mut p.core] {
        pad.reboot();
        assert_eq!(pad.tap(81), [[144, 36, 38], [128, 36, 0]]);
        assert_eq!(touch(pad, 0.4), [[144, 36, 38], [128, 36, 0]]);
    }
    // The existing side tab and Track Select 2 control the same preference.
    p.core.press(100, true);
    p.core.wait(540);
    p.core.tap(69);
    p.core.tap(31);
    p.core.press(100, false);
    p.core.wait(200);
    assert_eq!(touch(&mut p.core, 0.4), [[144, 36, 127], [128, 36, 0]]);
    assert_eq!(p.core.tap(81), [[144, 36, 38], [128, 36, 0]]);
}

fn full_preview(path: &str) {
    let mut p = Pair::new(path);
    p.key(81, true);
    for n in [11, 12, 13, 14, 21, 22, 23, 24] {
        p.tap(n);
    }
    p.key(81, false);
    p.tap(59);
    assert_eq!(p.key(81, true).len(), 8);
    for pad in [42, 83] {
        if pad == 83 {
            p.wait(330);
        }
        let refresh = p.tap(pad);
        assert_eq!(refresh.len(), 12);
        assert!(refresh.iter().all(|note| note[1] <= 41));
    }
    assert_eq!(p.key(81, false).len(), 8);
    let all = p.tap(81);
    assert_eq!(all.len(), 16);
    assert!(all[..8].iter().all(|note| note[2] == 16));
}

fn stopped_selection(path: &str) {
    let mut p = Pair::new(path);
    p.sequence();
    p.tap(89);
    p.tap(82);
    p.tap(79);
    for k in 0..4 {
        p.chord(21 + k, 81 + k);
    }
    p.tap(69);
    p.tap(84);
    p.tap(89);
    p.chord(22, 82);
    p.tap(81);
    p.tap(79);
    p.usb(0xfa, 0, 0);
    p.clock(14);
    p.usb(0xfc, 0, 0);
    // A scene or pattern selection at rest aligns all cursors to
    // transport position, even on a track that wasn't directly edited.
    for pad in [82, 21, 83, 22] {
        p.tap(86);
        p.tap(89);
        if matches!(pad, 21 | 22) {
            for device in [&mut p.reference, &mut p.core] {
                device.scene(pad, 100);
            }
        } else {
            p.tap(pad);
        }
        p.tap(59);
        p.leds(
            "velocity follows the stopped playhead",
            [41, 43, 48, 31, 86],
        );
        p.tap(79);
    }
    p.usb(0xfb, 0, 0);
    assert!(p.clock(4).is_empty());
    assert_eq!(
        p.clock(1),
        [[144, 43, 96]],
        "Continue preserves a partial step"
    );
    p.usb(0xfc, 0, 0);
    // Loading a stopped slot arms its first attack. Saving in place
    // does not change the transport.
    p.tap(98);
    p.tap(82);
    p.wait(600);
    p.tap(79);
    p.chord(11, 81);
    p.usb(0xfb, 0, 0);
    assert_eq!(p.clock(1), [[144, 36, 96]]);
    p.usb(0xfc, 0, 0);
    for page in [79, 89, 98] {
        p.tap(page);
        p.chord(2, page);
        p.leds("reopening a page while holding Mute", [2, 101, 103]);
        p.tap(2);
        p.chord(2, 90);
        p.leds("Shift while holding Mute", [2, 101, 103]);
    }
}

fn contacts(path: &str) {
    // At 5 ms per scan the actual debounce edge depends on the scan
    // phase. Test both sides of that edge and of the 350 ms gesture.
    for button in [59, 103, 2, 10, 98] {
        let mut p = Pair::new(path);
        let contact = |p: &mut Pair, millis| {
            for device in [&mut p.reference, &mut p.core] {
                device.m.button(button, 1.);
                device.wait(millis);
                device.m.button(button, 0.);
                device.wait(130);
            }
            p.leds("contact release", [59, 79, 98, 101, 103, 2, 10, 21, 41]);
        };
        contact(&mut p, 10);
        contact(&mut p, 365);
        contact(&mut p, 340);
        match button {
            59 | 98 => {
                p.tap(79);
            }
            103 => {
                p.tap(101);
            }
            _ => {
                p.tap(button);
            }
        }
        contact(&mut p, 25);
    }
    // Only the two sequencer entry keys are filtered in other Live
    // modes. Check transitions in both directions and unfiltered taps.
    for (from, to, short, long) in [
        (94, 95, [2, 0, 0], [4, 0, 0]),
        (96, 103, [3, 2, 0], [3, 0, 0]),
        (94, 97, [7, 0, 0], [4, 0, 0]),
        (97, 94, [4, 0, 0], [7, 0, 0]),
    ] {
        let mut p = Pair::new(path);
        p.tap(from);
        for device in [&mut p.reference, &mut p.core] {
            for (ms, layout) in [(365, long), (340, short)] {
                device.m.button(to, 1.);
                device.wait(ms);
                device.m.button(to, 0.);
                device.wait(130);
                device.expect_layout(layout);
            }
        }
    }
    for [first, second] in [[90, 7], [90, 59], [90, 98], [2, 103], [59, 49], [103, 101]] {
        let mut p = Pair::new(path);
        for down in [1., 0.] {
            for device in [&mut p.reference, &mut p.core] {
                device.m.button(first, down);
                device.m.button(second, down);
                device.wait(90);
            }
            p.leds(
                "simultaneous edges",
                [2, 7, 10, 21, 41, 49, 59, 79, 98, 101, 103],
            );
        }
    }
}

fn manual_save_only(path: &str) {
    let mut p = Pair::new(path);
    p.chord(11, 81);
    p.tap(20);
    p.tap(20);
    p.wait(600);
    assert_eq!(p.tap(81), [[144, 36, 96], [128, 36, 0]]);
    p.core.enter_setup();
    p.core.tap(89);
    p.core.tap(11);
    p.core.leave_setup();
    p.reference.reboot();
    p.core.reboot();
    assert!(
        p.tap(81).is_empty(),
        "Pro MK3 keeps unsaved edits in RAM only"
    );
}
pub(super) fn check(path: &str) {
    project_clock(path);
    println!("483 clock continuity across full 8192-event save, reboot and immediate load passed");
    full_preview(path);
    stopped_selection(path);
    println!("483 eight-note preview, stopped cursor, Continue and Mute visits passed");
    contacts(path);
    manual_save_only(path);
    println!("483 short and held contacts, simultaneous edges and manual project save passed");
    pad_attacks(path);
    println!(
        "483 velocity sweeps, chord order, recorded dynamics and CoreFW fixed velocity passed"
    );
    pattern_editor(path);
    multi_track_chains(path);
    println!("483 stopped pattern editor, multi-track assignment and scene ranges passed");
    recording_chords(path);
    repeated_tempo_view(path);
    println!("483 overdub voice order, Stop gate and repeated tempo/swing messages passed");
    live_overlap(path);
    record_preference(path);
    println!("483 Live note ownership, page releases and Record Quantize recall passed");
    print_selection(path);
    print_sparse(path);
    println!("483 Print and Save queued scene, sparse long clip handling passed");
    preview_order(path);
    overlap_recording(path);
    println!("483 overlapping keyboard and pad recording passed");
    clock_lights(path);
    println!("483 clocked pattern, scene and project lights passed");
    scenes(path);
    println!("483 queued scenes across tracks with different lengths passed");
    project_boundary(path);
    println!("483 project preload, launch window and Stop passed");
    gate_priority(path);
    println!("483 eight simultaneous gates, retrigger priority and fast subdivisions passed");
    subdivisions_and_input(path);
    println!("483 independent step and microstep holds, channel and note ownership passed");
    gestures(path);
    println!("483 gestures, held pages and track controls passed");
    parameters(path);
    println!("483 parameter colours, gates, microsteps and displays passed");
    scales(path);
    println!("483 scale changes and chromatic transposition passed");
    external(path);
    println!("483 external transport, MIDI input and recording passed");
    sync(path);
    println!("483 clock acquisition, external swing and clock pauses passed");
    projects(path);
    println!("483 project colours, Live settings, slot recall and Custom master channels passed");
    running_bounds(path);
    running_edits(path);
    println!("483 edits while playing and background project changes passed");
    timing(path);
    println!("483 timed note attacks, gates and MIDI clock at all eight rates passed");
    print_clip(path);
    println!("483 Print to Clip, eight rates and 2048- and 4096-note chains passed");
}
fn print_enabled(p: &mut Pad, enabled: bool) {
    let c = if p.stock { 0x20 } else { 0 };
    assert_eq!(
        p.m.send(&[
            [c | 4, 240, 0, 32],
            [c | 4, 41, 2, 14],
            [c | 7, 0x18, enabled as u8, 247]
        ]),
        3
    );
    p.wait(55);
}

fn capture_print(p: &mut Pad, key: usize) -> Vec<Vec<u8>> {
    let mut frames = vec![];
    let mut frame = vec![];
    let cable = if p.stock { 2 } else { 0 };
    // Drain in small batches. A full chain exceeds CoreEMU's USB FIFO.
    // Hold Track Select through the feedback period. The 483 ignores its
    // release during that period, losing the next press of the same key.
    let release = if key == 19 { 3 } else { 18 };
    for i in 0..33 {
        if i == 0 || i == release {
            p.m.button(key, if i == 0 { 1. } else { 0. });
        }
        p.m.run_until_us(p.m.time_us() + 20_000).unwrap();
        for packet in p.m.drain() {
            let cin = packet[0] & 15;
            if !(4..=7).contains(&cin) {
                continue;
            }
            assert_eq!(packet[0] >> 4, cable);
            frame.extend_from_slice(&packet[1..if cin == 4 { 4 } else { cin as usize - 3 }]);
            if cin != 4 {
                assert!(frame.starts_with(&[240, 0, 32, 41, 2, 14, 3]));
                assert_eq!(frame.last(), Some(&247));
                frames.push(std::mem::take(&mut frame));
            }
        }
    }
    assert!(frame.is_empty(), "truncated clip");
    frames
}

fn full_pattern(p: &mut Pair) {
    p.key(81, true);
    for i in [11, 12, 13, 14, 21, 22, 23, 24] {
        p.tap(i);
    }
    p.key(81, false);
    p.key(50, true);
    for i in 0..32 {
        p.tap(81 - i / 8 * 10 + i % 8);
    }
    p.key(50, false);
}

fn project_clock(path: &str) {
    let mut p = Pair::new(path);
    full_pattern(&mut p);
    p.tap(89);
    p.key(50, true);
    for i in 0..32 {
        p.tap(81 - i / 8 * 10 + i % 8);
    }
    p.key(50, false);
    p.tap(79);
    for d in [&mut p.reference, &mut p.core] {
        // Hold the button through the reference's feedback animation.
        // Look for both a stalled player and a burst of catch-up clocks.
        let measure = |d: &mut Pad, button, label: &str| {
            let mut clocks = Vec::new();
            let mut channels = 0u16;
            let mut packets = [[0; 4]; 256];
            let mut times = [0; 256];
            d.m.button(button, 1.);
            for _ in 0..60 {
                d.m.run_until_us(d.m.time_us() + 20000).unwrap();
                let n = d.m.receive_timed(&mut packets, Some(&mut times));
                for (&[cin, status, _, velocity], &t) in packets[..n].iter().zip(&times) {
                    if status == 0xf8 {
                        clocks.push(t);
                    } else if cin & 15 == 9 && velocity != 0 {
                        channels |= 1 << (status & 15);
                    }
                }
            }
            assert_eq!(channels, 15, "{label} must keep all four tracks playing");
            assert!((56..=59).contains(&clocks.len()), "{label} {clocks:?}");
            let mut range = (u64::MAX, 0);
            for pair in clocks.windows(2) {
                let delta = pair[1] - pair[0];
                range = (range.0.min(delta), range.1.max(delta));
                assert!(
                    (16000..=25500).contains(&delta),
                    "{label} gap {delta} µs, stock={}",
                    d.stock
                );
            }
            println!(
                "{} {label}, {} clocks, intervals {}–{} µs",
                if d.stock { "483" } else { "CoreFW" },
                clocks.len(),
                range.0,
                range.1
            );
            d.press(button, false);
        };
        d.tap(20);
        d.wait(350);
        let fresh = d.m.storage().generation;
        d.chord(90, 98);
        measure(d, 98, "full save");
        let saved = d.m.storage().generation;
        if !d.stock {
            assert!(saved > fresh);
            d.chord(90, 98);
            measure(d, 98, "unchanged save");
            assert_eq!(
                d.m.storage().generation,
                saved,
                "unchanged project rewrote NOR"
            );
        }
        d.tap(20);
        d.reboot();
        d.tap(107);
        d.tap(89);
        d.tap(58);
        d.tap(79);
        let last = d.tap(58);
        assert_eq!(
            last.iter().filter(|n| n[0] == 0x93).count(),
            8,
            "last chord after reboot {last:?}"
        );
        // Selecting pattern 8 on track 4 changed the chain in the first
        // sector. A new edit after Save belongs to the next snapshot.
        d.tap(20);
        let before = d.m.storage().generation;
        d.chord(90, 98);
        d.tap(98);
        d.wait(290);
        d.m.button(20, 1.);
        d.m.run_until_us(d.m.time_us() + 55_000).unwrap();
        assert!(
            d.m.drain().iter().any(|e| e[1] == 0xfc),
            "Stop 400 ms after Save, stock={}",
            d.stock
        );
        d.press(20, false);
        d.chord(60, 58);
        d.wait(800);
        if !d.stock {
            let writes = d.m.storage().generation - before;
            assert!(
                writes > 0 && writes < (saved - fresh) / 2,
                "chain edit {writes}"
            );
        }
        assert!(d.tap(58).is_empty(), "edit after Save, stock={}", d.stock);
        d.reboot();
        d.tap(107);
        d.tap(89);
        d.tap(58);
        d.tap(79);
        assert_eq!(d.tap(58), last, "Save captured the original chord");
        d.tap(98);
        d.tap(82);
        d.wait(500);
        d.tap(20);
        d.wait(350);
        d.press(90, true);
        measure(d, 81, "immediate load");
        d.press(90, false);
        d.tap(20);
        late_project(d, 45, 6, 20, 12);
        late_project(d, 48, 2, 21, 4);
    }
    // CoreFW's Setup can be latched while the flash is busy. Switch off
    // Receive Clock, choose Performance and leave Live before Save As ends.
    let d = &mut p.core;
    d.tap(98);
    d.chord(90, 98);
    d.tap(18);
    d.wait(30);
    for k in [100, 104, 31, 89, 11, 100] {
        d.tap(k);
    }
    d.wait(1500);
    d.reboot();
    d.tap(98);
    assert_eq!(&d.m.leds()[54..57], &[255; 3], "last slot after Save As");
    d.tap(100);
    d.tap(104);
    assert_eq!(&d.m.leds()[93..96], &[0x3d, 0, 0], "Receive Clock");
}

// Request a full file just before the preload clock, at 1/16 and 1/32T.
// The next clocks arrive while CoreFW is still reading the target.
fn late_project(d: &mut Pad, rate: usize, pulses: usize, period: u64, ahead: u64) {
    d.tap(98);
    d.tap(82);
    d.wait(500);
    d.tap(101);
    d.press(44, true);
    d.tap(81);
    d.tap(82);
    d.press(44, false);
    d.tap(69);
    d.tap(82);
    d.tap(rate);
    d.tap(79);
    d.tap(98);
    d.message(0xfa, 0, 0);
    let clock = |d: &mut Pad, ms| {
        let cin = if d.stock { 0x0f } else { 0x1f };
        assert_eq!(d.m.send(&[[cin, 0xf8, 0, 0]]), 1);
        d.wait(ms)
    };
    assert_eq!(clock(d, period), [[0x90, 51, 96]]);
    for _ in 1..pulses {
        assert!(clock(d, period).is_empty());
    }
    assert_eq!(clock(d, period - ahead), [[0x80, 51, 0], [0x90, 51, 96]]);
    d.m.button(81, 1.);
    assert!(d.wait(ahead).is_empty());
    assert!(clock(d, 10).is_empty(), "old gate should still be held");
    assert_eq!(d.wait(period - 10), [[0x80, 51, 0]], "old gate at preload");
    for _ in 2..pulses {
        assert!(clock(d, period).is_empty());
    }
    let chord = clock(d, period);
    for track in 0..4 {
        assert_eq!(chord.iter().filter(|n| n[0] == 0x90 + track).count(), 8);
    }
    d.press(81, false);
    d.message(0xfc, 0, 0);
}

fn print_clip(path: &str) {
    let mut p = Pair::new(path);
    let print = |p: &mut Pair, key| {
        let expected = capture_print(&mut p.reference, key);
        let got = capture_print(&mut p.core, key);
        assert_eq!(got.len(), expected.len());
        for (i, (a, b)) in got.iter().zip(&expected).enumerate() {
            assert_eq!(a, b, "Print packet {i}");
        }
        got.len()
    };
    assert_eq!(print(&mut p, 19), 0);
    for pad in [&mut p.reference, &mut p.core] {
        print_enabled(pad, true);
    }
    p.leds("Print enabled", [19]);
    assert_eq!(print(&mut p, 19), 3);
    p.tap(29);
    for (i, k) in [11, 12, 13, 14, 21, 22].into_iter().enumerate() {
        p.chord(k, 41 + i);
    }
    p.chord(90, 8);
    for _ in 0..15 {
        p.tap(80);
    }
    p.tap(69);
    p.tap(84);
    for rate in 41..=48 {
        p.tap(rate);
        assert_eq!(print(&mut p, 19), 4);
    }
    p.tap(37);
    assert_eq!(print(&mut p, 19), 4);
    p.tap(89);
    p.leds("Print in Patterns", [19]);
    p.key(19, true);
    assert_eq!(print(&mut p, 103), 3);
    p.key(19, false);
    p.chord(60, 81);
    p.tap(79);
    full_pattern(&mut p);
    p.tap(89);
    p.key(50, true);
    for i in [81, 82, 71, 72, 61, 62, 51, 52] {
        p.tap(i);
    }
    p.key(50, false);
    p.chord(81, 52);
    p.key(19, true);
    assert_eq!(print(&mut p, 101), 59); // 8 × 32 × 8 notes
    p.key(19, false);
    p.tap(69);
    p.tap(41);
    p.tap(37);
    p.tap(89);
    p.key(50, true);
    for i in [81, 82, 71, 72, 61, 62, 51, 52] {
        p.tap(i);
    }
    p.key(50, false);
    p.chord(81, 52);
    p.key(19, true);
    assert_eq!(print(&mut p, 101), 107); // 4096 attacks in ping-pong
    p.key(19, false);
    p.tap(79);
    for pad in [&mut p.reference, &mut p.core] {
        print_enabled(pad, false);
    }
    p.leds("Print disabled", [19]);
    assert_eq!(print(&mut p, 19), 0);
}

fn master_template(p: &mut Pad) {
    // The first key follows the slot master (127), the second is fixed
    // to channel 3. Upload only into the two virtual devices.
    let msg = [
        240, 0, 32, 41, 2, 14, 5, 1, 4, b'T', 0, 0, 127, 0, 0, 21, 81, 127, 1, 40, 0, 0, 0, 5, 82,
        2, 1, 53, 0, 0, 0, 5, 247,
    ];
    let mut packets = vec![];
    for chunk in msg.chunks(3) {
        let mut packet = [0; 4];
        packet[0] = if p.stock { 4 } else { 20 };
        if chunk.last() == Some(&247) {
            packet[0] += chunk.len() as u8;
        }
        packet[1..=chunk.len()].copy_from_slice(chunk);
        packets.push(packet);
    }
    assert_eq!(p.m.send(&packets), packets.len());
    p.wait(600);
}

fn projects(path: &str) {
    let mut p = Pair::new(path);
    for pad in [&mut p.reference, &mut p.core] {
        master_template(pad);
    }
    p.chord(90, 94);
    for key in [88, 83, 11, 52, 42, 94] {
        p.tap(key);
    }
    let note = [[0x98, 43, 127], [0x88, 43, 0]];
    assert_eq!(p.tap(21), note);
    p.chord(90, 96);
    p.tap(13);
    p.chord(108, 15);
    p.page("momentary Custom master", &[96]);
    p.tap(108);
    p.page("other Custom channel in use", &[96]);
    p.tap(101);
    p.tap(96);
    let custom = [[0x9a, 40, 127], [0x8a, 40, 0]];
    let fixed = [[0x92, 53, 127], [0x82, 53, 0]];
    assert_eq!(p.tap(81), custom);
    assert_eq!(p.tap(82), fixed);
    p.chord(105, 11);
    assert_eq!(p.tap(81), custom);
    p.tap(97);
    p.tap(103);
    assert_eq!(p.tap(11), [[0x91, 38, 127], [0x81, 38, 0]]);
    p.chord(11, 81);
    p.tap(98);
    p.chord(90, 98);
    p.tap(108);
    p.tap(82);
    p.wait(700);
    p.page("Save As", &[]);
    p.tap(83);
    p.leds("empty slot and saved colour", [81, 82, 83]);
    p.chord(60, 82); // Clear only acts on the active slot
    p.leds("inactive slot protected", [82, 83]);
    p.tap(94);
    assert_eq!(p.tap(21), [[0x90, 41, 127], [0x80, 41, 0]]);
    p.tap(96);
    assert_eq!(p.tap(81), [[0x90, 40, 127], [0x80, 40, 0]]);
    assert_eq!(p.tap(82), fixed);
    p.tap(98);
    p.tap(82);
    p.wait(600);
    p.tap(94);
    assert_eq!(p.tap(21), note);
    p.tap(96);
    assert_eq!(p.tap(81), custom);
    p.reference.reboot();
    p.core.reboot();
    p.tap(98);
    p.leds("last selected project after power cycle", [81, 82, 83]);
    p.tap(103);
    assert_eq!(p.tap(81), [[0x91, 38, 96], [0x81, 38, 0]]);
    p.tap(94);
    assert_eq!(p.tap(21), note);
    p.tap(96);
    assert_eq!(p.tap(81), custom);
    p.tap(97);
    p.tap(101);
    p.tap(69);
    p.tap(84);
    p.tap(79);
    p.tap(98);
    p.usb(0xfa, 0, 0);
    p.clock(1);
    p.tap(83);
    p.tap(94);
    assert_eq!(p.tap(21), note);
    // The project reaches track 1's boundary with another page visible.
    p.clock(24);
    p.usb(0xfc, 0, 0);
    assert_eq!(p.tap(21), [[0x90, 41, 127], [0x80, 41, 0]]);
    p.tap(96);
    assert_eq!(p.tap(81), [[0x90, 40, 127], [0x80, 40, 0]]);
}

fn running_bounds(path: &str) {
    let mut p = Pair::new(path);
    p.sequence();
    p.tap(69);
    // Reduce a reverse loop while its playhead is outside the new range.
    p.tap(36);
    p.usb(0xfa, 0, 0);
    p.clock(8);
    p.tap(82);
    assert_eq!(p.clock(5), [[0x80, 38, 0], [0x90, 37, 96]]);
    p.clock(18);
    p.usb(0xfc, 0, 0);
    // Move the start under the current step. The new start and end form a
    // single-step loop even though the previous playhead was on step 2.
    p.tap(35);
    p.tap(84);
    p.usb(0xfa, 0, 0);
    p.clock(8);
    p.chord(90, 84);
    assert_eq!(p.clock(5), [[0x80, 37, 0], [0x90, 39, 96]]);
    p.clock(12);
    p.usb(0xfc, 0, 0);
    // Ping-pong repeats the high endpoint, then applies the new rate.
    p.chord(90, 81);
    p.tap(37);
    p.usb(0xfa, 0, 0);
    p.clock(8);
    p.tap(48);
    p.clock(16);
    assert_eq!(p.clock(1), [[0x80, 39, 0], [0x90, 39, 96]]);
    assert_eq!(p.clock(2), [[0x80, 39, 0], [0x90, 38, 96]]);
    p.usb(0xfc, 0, 0);
    // A queued pattern wins over the second leg of a ping-pong loop.
    p.tap(45);
    p.tap(89);
    p.tap(82);
    p.tap(79);
    p.chord(21, 81);
    p.tap(89);
    p.tap(81);
    p.usb(0xfa, 0, 0);
    p.clock(8);
    p.tap(82);
    p.clock(16);
    assert_eq!(p.clock(1), [[0x80, 39, 0], [0x90, 40, 96]]);
    p.usb(0xfc, 0, 0);
}

fn running_edits(path: &str) {
    let mut p = Pair::new(path);
    p.sequence();
    p.tap(59);
    p.usb(0xfa, 0, 0);
    p.clock(8);
    for (page, key) in [(59, 41), (49, 43), (39, 45)] {
        if page != 59 {
            p.tap(page);
        }
        p.tap(83);
        p.tap(key);
        p.page("running display without held step", &[]);
        p.chord(83, key);
    }
    p.tap(29);
    p.chord(44, 11);
    p.usb(0xfc, 0, 0);
    p.tap(79);
    assert_eq!(p.tap(83), [[0x90, 38, 8], [0x80, 38, 0]]);
    p.tap(49);
    p.page("edited probability", &[83]);
    p.tap(39);
    p.page("edited mutation", &[83]);
    p.tap(29);
    p.key(82, true);
    p.wait(120);
    p.key(82, false);
    assert_eq!(p.tap(44), [[0x90, 36, 96], [0x80, 36, 0]]);
    assert_eq!(p.tap(41), [[0x90, 37, 96], [0x80, 37, 0]]);
}

/// Capture three complete beats. Remove the difference in pad scan latency
/// using the first outgoing Clock after Start, not the host key-down time.
fn beats(p: &mut Pad) -> (Vec<u64>, Vec<(u64, Note)>) {
    p.m.button(20, 1.);
    p.m.run_until_us(p.m.time_us() + 55_000).unwrap();
    p.m.button(20, 0.);
    p.m.run_until_us(p.m.time_us() + 1_560_000).unwrap();
    let mut packets = [[0; 4]; 1024];
    let mut times = [0u64; 1024];
    let count = p.m.receive_timed(&mut packets, Some(&mut times));
    let mut started = false;
    let mut clocks = vec![];
    let mut notes = vec![];
    for (&[cin, status, n, v], &at) in packets[..count].iter().zip(&times) {
        if status == 0xfa {
            assert!(!started);
            started = true;
        }
        if !started {
            continue;
        }
        assert_eq!(cin >> 4, u8::from(!p.stock));
        if status == 0xf8 {
            clocks.push(at);
        }
        if matches!(cin & 15, 8 | 9) {
            notes.push((at, [status, n, v]));
        }
    }
    assert!(started && clocks.len() >= 73);
    let origin = clocks[0];
    for c in &mut clocks {
        *c -= origin;
    }
    for (t, _) in &mut notes {
        *t = t.saturating_sub(origin);
    }
    // Leave half the shortest possible microstep before the next downbeat.
    notes.retain(|(t, _)| *t + 3500 < clocks[72]);
    clocks.truncate(73);
    assert!(!notes.is_empty());
    p.tap(20);
    (clocks, notes)
}

fn timing(path: &str) {
    let mut p = Pair::new(path);
    p.tap(29);
    for (i, key) in [11, 12, 13, 14, 21, 22].into_iter().enumerate() {
        p.chord(key, 41 + i);
    }
    p.tap(79);
    for i in 1..4 {
        p.chord(21 + i, 81 + i);
    }
    for swing in [50, 65] {
        if swing != 50 {
            p.chord(90, 8);
            for _ in 50..swing {
                p.tap(80);
            }
        }
        p.tap(69);
        if swing == 50 {
            p.tap(84);
        }
        for rate in 41..=48 {
            p.tap(rate);
            let (clocks, expected) = beats(&mut p.reference);
            let (actual, got) = beats(&mut p.core);
            for (i, (&a, &b)) in clocks.iter().zip(&actual).enumerate() {
                assert!(
                    a.abs_diff(b) <= 6000,
                    "rate {rate} swing {swing} clock {i} {a} vs {b}"
                );
                if i > 0 {
                    assert!(
                        (19_000..=22_500).contains(&(b - actual[i - 1])),
                        "irregular outgoing F8"
                    );
                }
            }
            assert_eq!(got.len(), expected.len(), "rate {rate} swing {swing}");
            for ((a, m), (b, n)) in expected.into_iter().zip(got) {
                assert_eq!(n, m, "rate {rate} swing {swing} at {a} us");
                assert!(
                    a.abs_diff(b) <= 6000,
                    "rate {rate} swing {swing} note {n:?} {a} vs {b}"
                );
            }
        }
    }
}
fn sync(path: &str) {
    let mut p = Pair::new(path);
    p.sequence();
    p.chord(90, 8);
    for _ in 0..15 {
        p.tap(80);
    }
    p.chord(90, 7);
    p.clock(45);
    p.page("tempo before sync", &[7]);
    p.clock(6);
    p.page("two quarters of incoming Clock", &[7]);
    p.tap(80);
    p.wait(200);
    p.page("clock released while stopped", &[7]);
    p.usb(0xfa, 0, 0);
    p.wait(200);
    p.page("Syn with external Start", &[7]);
    let first = [[0x90, 36, 96]];
    let second = [[0x80, 36, 0], [0x90, 37, 96]];
    assert_eq!(p.clock(1), first);
    assert!(p.clock(6).is_empty());
    // The swung second step is at 7.8 clocks, before the ninth F8.
    assert_eq!(p.clock(1), second);
    p.wait(500);
    p.page("Syn while waiting for clock", &[7]);
    assert!(p.clock(4).is_empty());
    assert_eq!(p.clock(1), [[0x80, 37, 0], [0x90, 38, 96]]);
    p.usb(0xfc, 0, 0);
    p.wait(55);
    p.page("project tempo after external Stop", &[7]);
    // Acquire sync before pressing Play. Leaving the DAW sequencer page
    // must not disconnect the regular MIDI clock in a Custom Mode.
    p.clock(52);
    p.tap(20);
    assert_eq!(p.clock(1), first);
    p.tap(96);
    assert_eq!(p.clock(7), second);
    p.usb(0xfc, 0, 0);
    p.tap(97);
    p.wait(300);
    p.chord(90, 7);
    p.page("tempo restored after running in background", &[7]);
}
