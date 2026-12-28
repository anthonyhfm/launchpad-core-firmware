// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use coreemu_runtime::machine::{Machine, Model};
use std::{fs, process::Command};

fn main() {
    let d = "target/storage-tests/emu";
    for (model, name, fixture, id) in [
        (Model::X, "lpx", "x", 12),
        (Model::MiniMk3, "mini", "mini-mk3", 13),
        (Model::ProMk3, "lppmk3", "pro-mk3", 14),
    ] {
        let nm = Command::new("arm-none-eabi-nm")
            .args(["-C", &format!("{d}/{name}.elf")])
            .output()
            .unwrap();
        let nm = std::str::from_utf8(&nm.stdout).unwrap();
        let pc = u32::from_str_radix(
            nm.lines()
                .find(|l| l.ends_with("::route_midi_event"))
                .unwrap()
                .split_whitespace()
                .next()
                .unwrap(),
            16,
        )
        .unwrap();
        let mut m =
            Machine::load_for(model, &fs::read(format!("build/{name}/fw.bin")).unwrap()).unwrap();
        let image = format!("target/storage-tests/{fixture}-empty.nor");
        m.storage().load(&fs::read(image).unwrap()).unwrap();
        m.run_until_us(12500000).unwrap();
        assert!(m.configured());
        for daw in [false, true] {
            if daw {
                let p = [[4, 240, 0, 32], [4, 41, 2, id], [7, 16, 1, 247]];
                assert_eq!(m.send(&p), 3);
                m.run_until_us(m.time_us() + 100000).unwrap();
                assert_eq!(
                    m.send(&[[4, 240, 0, 32], [4, 41, 2, id], [7, 14, 0, 247]]),
                    3
                );
                m.run_until_us(m.time_us() + 200000).unwrap();
            }
            let packet = |i: usize, v| {
                [
                    if daw { 9 } else { 25 },
                    144,
                    if daw {
                        11 + (i % 8) as u8 + 10 * ((i / 8) % 8) as u8
                    } else {
                        36 + (i % 64) as u8
                    },
                    v,
                ]
            };
            for v in [0, 5] {
                for _ in 0..15 {
                    m.send(&[packet(0, v)]);
                    m.run_until_us(m.time_us() + 20000).unwrap();
                    if m.leds()[33..36].iter().any(|&v| v > 0) == (v != 0) {
                        break;
                    }
                }
                assert_eq!(
                    m.leds()[33..36].iter().any(|&v| v > 0),
                    v != 0,
                    "{name}/{daw} {v}"
                );
            }
            for rate in [16, 24, 32, 48] {
                let p: Vec<_> = (0..192).map(|i| packet(i, [5, 21, 45][i / 64])).collect();
                m.counters();
                let t = m.time_us();
                let mut sent = 0;
                for i in 0..100 {
                    let off = i * rate % 192;
                    sent += m.send(&p[off..off + rate]);
                    m.interpret_until_us(t + (i as u64 + 1) * 1000).unwrap();
                }
                let elapsed = m.counters().pc.get(&pc).copied().unwrap_or(0);
                let mut count = elapsed;
                for _ in 0..100 {
                    m.interpret_until_us(m.time_us() + 1000).unwrap();
                    count += m.counters().pc.get(&pc).copied().unwrap_or(0);
                    if count >= sent as u64 {
                        break;
                    }
                }
                assert_eq!(sent, rate * 100);
                if rate <= 32 || model != Model::MiniMk3 {
                    assert_eq!(count, sent as u64);
                }
                println!(
                    "{name} daw={daw} {rate}k accepted {sent} routed {elapsed} total {count} time {}us",
                    m.time_us() - t
                );
                m.run_until_us(m.time_us() + 100000).unwrap();
            }
        }
    }
}
