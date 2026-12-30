// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

//! Optional whole-surface comparison. Each key gets a fresh project so
//! transport, held modifiers and destructive edits cannot leak into the
//! next comparison. Run with SEQUENCER_SWEEP=1.
use super::{Model, Pad};

#[derive(Debug, Default, PartialEq, Eq)]
struct Trace {
    notes: Vec<[u8; 3]>,
    daw: Vec<[u8; 4]>,
    transport: Vec<u8>,
    lights: u128,
}

impl Trace {
    fn advance(&mut self, pad: &mut Pad, ms: u64) {
        pad.m.run_until_us(pad.m.time_us() + ms * 1000).unwrap();
        for [port, status, a, b] in pad.m.drain() {
            let cin = port & 15;
            match cin {
                8 | 9 => {
                    assert_eq!(port >> 4, u8::from(!pad.stock));
                    self.notes.push([status, a, b]);
                }
                4..=7 | 11 => {
                    assert_eq!(port >> 4, if pad.stock { 2 } else { 0 });
                    self.daw.push([cin, status, a, b]);
                }
                15 if matches!(status, 0xfa..=0xfc) => self.transport.push(status),
                _ => {}
            }
        }
    }

    fn lights(&mut self, pad: &Pad) {
        for (i, color) in pad.m.leds().chunks_exact(3).enumerate().take(109) {
            if i != 0 && color != [0, 0, 0] {
                self.lights |= 1 << i;
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Case {
    page: u8,
    key: usize,
    shift: bool,
    live: bool,
}

fn exercise(image: &[u8], stock: bool, case: Case) -> Trace {
    // At 6.5 s both fresh Pro MK3s have finished booting. No
    // persistent project or other model is involved in this sweep.
    let mut pad = Pad::from_image(Model::ProMk3, image.to_vec(), stock, 6500);
    let c = if stock { 0x20 } else { 0 };
    if case.live {
        for cmd in [0x10, 0x18] {
            assert_eq!(
                pad.m.send(&[
                    [c | 4, 240, 0, 32],
                    [c | 4, 41, 2, 14],
                    [c | 7, cmd, 1, 247]
                ]),
                3
            );
            pad.wait(55);
        }
        pad.tap(97);
    }
    pad.chord(11, 81);
    pad.chord(12, 82);
    pad.tap(103);
    pad.chord(11, 83);
    pad.tap(101);
    match case.page {
        6 => pad.chord(90, 97),
        15 | 16 => pad.chord(90, usize::from(case.page - 8)),
        id => {
            pad.tap([79, 59, 69, 49, 39, 29, 98, 89][usize::from(id - 7)]);
        }
    }
    let mut trace = Trace::default();
    let query = [[c | 4, 240, 0, 32], [c | 4, 41, 2, 14], [c | 6, 0, 247, 0]];
    assert_eq!(pad.m.send(&query), 3);
    trace.advance(&mut pad, 55);
    assert!(
        trace.daw.ends_with(&[[4, 0, case.page, 0], [6, 0, 247, 0]]),
        "{case:?} {:?}",
        trace.daw
    );
    if case.shift {
        pad.m.button(90, 1.);
        trace.advance(&mut pad, 55);
    }
    for value in [1., 0.] {
        pad.m.button(case.key, value);
        trace.advance(&mut pad, 55);
    }
    if case.shift {
        pad.m.button(90, 0.);
        trace.advance(&mut pad, 55);
    }
    assert_eq!(pad.m.send(&query), 3);
    trace.advance(&mut pad, 55);
    // Compare whether a key lights, allowing for the blink phase.
    // The four top mode keys can leave the sequencer entirely.
    if !matches!(case.key, 93..=96) {
        trace.lights(&pad);
        trace.advance(&mut pad, 40);
        trace.lights(&pad);
    }
    trace
}

pub(super) fn check(path: &str) {
    let mut cases = Vec::new();
    for page in 6..=16 {
        for live in [false, true] {
            for shift in [false, true] {
                for key in 1..=108 {
                    let grid = (11..=88).contains(&key) && (1..=8).contains(&(key % 10));
                    // Standalone covers all 64 pads. Also repeat each
                    // edge button with Live and Print to Clip enabled.
                    if matches!(key, 9 | 99 | 100) || (key == 90 && shift) || (grid && live) {
                        continue;
                    }
                    cases.push(Case {
                        page,
                        key,
                        shift,
                        live,
                    });
                }
            }
        }
    }
    // Keep both builds fixed for the full run, even if a developer
    // rebuilds the firmware while the sweep is in progress.
    let images = [
        std::fs::read(path).unwrap(),
        std::fs::read("build/lppmk3/fw.bin").unwrap(),
    ];
    // The machines share a native-code cache on Apple Silicon.
    // More than four simultaneous boots can exhaust its page pool.
    let jobs = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
    std::thread::scope(|scope| {
        for lane in 0..jobs {
            let cases = &cases;
            let [stock, fw] = &images;
            scope.spawn(move || {
                for (i, &case) in cases.iter().enumerate().skip(lane).step_by(jobs) {
                    let reference = exercise(stock, true, case);
                    let core = exercise(fw, false, case);
                    assert_eq!(
                        core,
                        reference,
                        "{case:?} LED difference {:x}",
                        core.lights ^ reference.lights
                    );
                    if i % 290 == 0 {
                        println!("Checking sequencer layout {}", case.page);
                    }
                }
            });
        }
    });
    println!("{} surface gestures across 11 layouts passed", cases.len());
}
