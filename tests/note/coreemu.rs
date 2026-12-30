// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

mod onboarding;
use coreemu_runtime::machine::{M0Protocol, Machine, Model};

struct Pad {
    m: Machine,
    cable: u8,
    delay: u64,
}

impl Pad {
    fn new(model: Model, path: &str, stock: bool) -> Self {
        let mut m = Machine::load_for(model, &std::fs::read(path).unwrap()).unwrap();
        if model == Model::ProMk3 && !stock {
            onboarding::install(&mut m);
            m.set_m0_protocol(M0Protocol::Roadrunner).unwrap();
        }
        m.run_until_us(14_000_000).unwrap();
        assert!(m.configured());
        m.drain();
        match model {
            Model::S => check_ep2_input(&mut m, 0x20),
            Model::MiniMk1 => check_ep2_input(&mut m, 0x36),
            _ => {}
        }
        let mut pad = Self {
            m,
            cable: u8::from(!stock),
            delay: 180_000,
        };
        if !stock {
            let setup = match model {
                Model::ProMk3 | Model::Pro => 100,
                _ => 95,
            };
            pad.press(setup, true);
            if setup == 95 {
                pad.m.run_until_us(pad.m.time_us() + 2_400_000).unwrap();
            }
            pad.press(setup, false);
            pad.tap(match model {
                Model::ProMk3 => 12, // Live
                Model::X => 21,
                _ => 23,
            });
            pad.tap(setup);
        }
        if model == Model::ProMk3 {
            pad.delay = 45_000;
            pad.tap(95);
        }
        pad
    }

    fn press(&mut self, p: usize, down: bool) -> Vec<[u8; 3]> {
        self.m.button(p, if down { 1.0 } else { 0.0 });
        self.m.run_until_us(self.m.time_us() + self.delay).unwrap();
        self.m
            .drain()
            .into_iter()
            .filter(|p| matches!(p[0] & 15, 8 | 9))
            .map(|[header, status, n, v]| {
                assert_eq!(header >> 4, self.cable);
                [status, n, v]
            })
            .collect()
    }

    fn tap(&mut self, p: usize) -> Vec<[u8; 3]> {
        let mut notes = self.press(p, true);
        notes.extend(self.press(p, false));
        notes
    }

    fn shift_row(&self) -> [[u8; 3]; 7] {
        [90, 93, 94, 95, 96, 97, 98].map(|i| self.m.leds()[3 * i..3 * i + 3].try_into().unwrap())
    }

    fn scale(&mut self, p: usize) {
        self.press(90, true);
        self.tap(95);
        self.press(90, false);
        self.tap(p);
        self.tap(95);
    }
}

fn check_ep2_input(m: &mut Machine, family: u8) {
    let start = [4, 240, 126, 127];
    let end = [7, 6, 1, 247];
    let reply = [4, 32, 41, family];
    // A partial inquiry must not survive USB re-enumeration.
    assert_eq!(m.send(&[start]), 1);
    m.run_until_us(m.time_us() + 10_000).unwrap();
    m.usb_reset();
    m.run_until_us(m.time_us() + 1_000_000).unwrap();
    assert!(m.configured());
    m.drain();
    assert_eq!(m.send(&[end]), 1);
    m.run_until_us(m.time_us() + 10_000).unwrap();
    assert!(!m.drain().contains(&reply));

    // The endpoint must resume after a full ring, including the final SysEx.
    let mut burst = vec![[0x19, 0x90, 37, 5]; 768];
    burst.extend([start, end]);
    assert_eq!(m.send(&burst), burst.len());
    m.run_until_us(m.time_us() + 80_000).unwrap();
    assert!(m.drain().contains(&reply));

    // Both pad edges must get through while the host sends LED feedback.
    for (pressure, velocity) in [(1.0, 127), (0.0, 0)] {
        m.button(11, pressure);
        for i in 0..120 {
            let events = [[0x19, 0x90, 37, i]; 32];
            assert_eq!(m.send(&events), events.len());
            m.run_until_us(m.time_us() + 1000).unwrap();
        }
        let notes: Vec<_> = m.drain().into_iter().filter(|p| p[0] == 0x19).collect();
        assert_eq!(notes, [[0x19, 0x90, 36, velocity]]);
    }
}

fn compare(stock: &mut Pad, core: &mut Pad, events: &[i16]) {
    for &event in events {
        let p = event.unsigned_abs() as usize;
        assert_eq!(
            core.press(p, event > 0),
            stock.press(p, event > 0),
            "event {event} in {events:?}"
        );
    }
}

fn momentary_pages(pad: &mut Pad) {
    let chord = [[144, 48, 127], [128, 48, 0]];
    let note = [[144, 36, 127], [128, 36, 0]];
    for (key, shift_first) in [(94, true), (95, false)] {
        pad.press(90, true);
        pad.press(key, true);
        pad.m.run_until_us(pad.m.time_us() + 420_000).unwrap();
        pad.press(if shift_first { 90 } else { key }, false);
        if !shift_first {
            assert_eq!(pad.shift_row()[3], [255, 174, 45]);
        }
        pad.press(if shift_first { key } else { 90 }, false);
        assert_eq!(pad.tap(11), chord);
    }
    pad.press(94, true);
    pad.m.run_until_us(pad.m.time_us() + 420_000).unwrap();
    pad.press(94, false);
    assert_eq!(pad.tap(11), chord);
    pad.press(94, true);
    assert_eq!(pad.press(11, true), [note[0]]);
    assert_eq!(pad.press(94, false), [note[1]]);
    assert!(pad.press(11, false).is_empty());
    assert_eq!(pad.tap(11), chord);
    for (key, root, pitch) in [(94, 52, 50), (95, 51, 48)] {
        pad.press(90, true);
        pad.press(key, true);
        assert!(pad.tap(root).is_empty());
        pad.press(key, false);
        pad.press(90, false);
        assert_eq!(pad.tap(11), [[144, pitch, 127], [128, pitch, 0]]);
    }
    pad.tap(94);
    pad.press(95, true);
    pad.m.run_until_us(pad.m.time_us() + 420_000).unwrap();
    pad.press(95, false);
    assert_eq!(pad.tap(11), note);
    pad.tap(95);
}

fn sustain_burst(core: &mut Pad, model: Model) {
    let (up, down) = if model == Model::ProMk3 {
        (80, 70)
    } else {
        (91, 92)
    };
    for _ in 0..4 {
        core.tap(down);
    }
    core.press(17, true);
    let mut sounding = std::collections::BTreeSet::new();
    for octave in 0..=8 {
        for p in [11, 21, 31, 41, 51, 61, 71, 81, 62, 72, 82, 83, 85] {
            for [status, n, _] in core.tap(p) {
                match status {
                    144 => assert!(sounding.insert(n)),
                    128 => assert!(sounding.remove(&n)),
                    _ => unreachable!(),
                }
            }
        }
        if octave < 8 {
            core.tap(up);
        }
    }
    assert!(
        sounding.len() > 64,
        "{model:?}: only {} notes",
        sounding.len()
    );
    for [status, n, v] in core.press(17, false) {
        assert_eq!([status, v], [128, 0]);
        assert!(sounding.remove(&n));
    }
    assert!(sounding.is_empty(), "{model:?} stuck notes {sounding:?}");
    for _ in 0..4 {
        core.tap(down);
    }
}

fn main() {
    for (model, device) in [
        (Model::X, "lpx"),
        (Model::Pro, "lpp"),
        (Model::MiniMk3, "mini"),
        (Model::Mk2, "mk2"),
        (Model::MiniMk1, "minimk1"),
        (Model::S, "lps"),
        (Model::ProMk3, "lppmk3"),
    ] {
        let mut core = Pad::new(model, &format!("build/{device}/fw.bin"), false);
        assert_eq!(core.tap(11), [[144, 48, 127], [128, 48, 0]], "{device}");
        let third = if model == Model::Pro { 64 } else { 63 };
        let chord = [
            [144, 60, 127],
            [144, 67, 127],
            [144, third, 127],
            [128, 60, 0],
            [128, 67, 0],
            [128, third, 0],
        ];
        core.press(27, true);
        assert_eq!(core.tap(16), chord, "{device}");
        core.press(27, false);
        assert_eq!(core.tap(27), chord, "{device}");
        core.press(18, true);
        core.press(18, false);
        core.press(27, true);
        core.tap(11);
        core.press(27, false);
        assert_eq!(core.tap(27), chord, "{device} lock");
        core.tap(18);
        let clear = if model == Model::ProMk3 { 60 } else { 89 };
        core.press(clear, true);
        assert!(core.tap(27).is_empty(), "{device} clear");
        core.press(clear, false);
        assert!(core.tap(27).is_empty(), "{device} cleared bank");
        core.press(17, true);
        assert_eq!(core.tap(11), [[144, 48, 127]], "{device} sustain");
        assert_eq!(core.press(17, false), [[128, 48, 0]], "{device} release");
        sustain_burst(&mut core, model);
        if model != Model::ProMk3 {
            if model == Model::Pro {
                core.press(80, true);
                core.tap(96);
                core.press(80, false);
            } else {
                core.press(96, true);
                for _ in 0..24 {
                    if core.m.leds()[91 * 3..92 * 3] == [0; 3] {
                        break;
                    }
                    core.m.run_until_us(core.m.time_us() + 100_000).unwrap();
                }
                assert_eq!(
                    &core.m.leds()[91 * 3..92 * 3],
                    &[0; 3],
                    "{device} editor timeout"
                );
                core.press(96, false);
            }
            assert!(core.tap(52).is_empty(), "{device} editor");
            core.tap(96);
            assert_eq!(
                core.tap(11),
                [[144, 50, 127], [128, 50, 0]],
                "{device} edited root"
            );
            println!("{device} instrument, bank, sustain and editor passed");
            continue;
        }
        let mut stock = Pad::new(model, &std::env::args().nth(1).unwrap(), true);
        for pad in [&mut stock, &mut core] {
            pad.press(27, true);
            pad.tap(11);
            for p in [11, 27] {
                assert_eq!(
                    &pad.m.leds()[p * 3..p * 3 + 3],
                    &[255, 0, 0],
                    "editing pad {p}"
                );
            }
            pad.press(27, false);
            pad.press(60, true);
            pad.tap(27);
            pad.press(60, false);
        }
        compare(
            &mut stock,
            &mut core,
            &[16, 27, -27, -16, 27, -27, 60, 27, -27, -60],
        );
        compare(
            &mut stock,
            &mut core,
            &[27, 28, 11, -11, -28, 12, -12, -27, 27, -27, 28, -28],
        );
        compare(&mut stock, &mut core, &[60, 28, -60, 12, -12, -28, 28, -28]);
        compare(&mut stock, &mut core, &[17, 16, -16, 11, -11, 11, -11, -17]);
        compare(&mut stock, &mut core, &[16, 80, -80, -16, 70, -70]);
        println!(
            "Pro MK3 held notes, capture order, multi-slot edits, Clear and sustain matched 483"
        );
        momentary_pages(&mut stock);
        momentary_pages(&mut core);
        println!("Pro MK3 held pages, settings edits and quick returns matched 483");
        for button in [94, 95] {
            for pad in [&mut stock, &mut core] {
                pad.press(90, true);
                let orange = [255, 174, 45];
                let shifted = [orange, [0; 3], orange, orange, orange, orange, [0; 3]];
                assert_eq!(pad.shift_row(), shifted);
                pad.press(button, true);
                assert_eq!(pad.shift_row(), shifted);
                pad.press(90, false);
                pad.press(button, false);
                assert_ne!(pad.shift_row(), shifted);
                assert!(pad.tap(42).is_empty());
                pad.tap(95);
                assert_eq!(pad.tap(13), [[144, 64, 127], [128, 64, 0]]);
            }
        }
        println!("Shift LEDs and both shortcuts matched 483");
        for scale in (41..=48).chain(31..=38) {
            stock.scale(scale);
            core.scale(scale);
            for row in 1..=8 {
                for col in 1..=6 {
                    let p = row * 10 + col;
                    let reference = stock.tap(p);
                    assert_eq!(reference.len(), if col == 6 { 6 } else { 2 });
                    assert_eq!(core.tap(p), reference, "scale {scale}, pad {p}");
                }
            }
        }
        println!("Pro MK3 matched 483 on 16 scales × 48 pads");
        for (octave, arrow, steps) in [(8, 80, 4), (7, 70, 1), (0, 70, 7)] {
            for pad in [&mut stock, &mut core] {
                for _ in 0..steps {
                    pad.tap(arrow);
                }
            }
            for scale in [41, 48, 31, 32, 38] {
                for root in [51, 54, 57] {
                    for pad in [&mut stock, &mut core] {
                        pad.scale(scale);
                        pad.scale(root);
                    }
                    for row in 1..=8 {
                        for col in 1..=6 {
                            let p = row * 10 + col;
                            assert_eq!(
                                core.tap(p),
                                stock.tap(p),
                                "octave {octave}, scale {scale}, root {root}, pad {p}"
                            );
                        }
                    }
                }
            }
            println!("Pro MK3 matched 483 at octave {octave}");
        }
    }
}
