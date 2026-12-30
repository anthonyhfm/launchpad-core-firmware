// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister
// Line-oriented USB-MIDI bridge for the Python management client.
mod onboarding;
use coreemu_runtime::machine::{M0Protocol, Machine, Model};
use std::io::{self, BufRead};

fn main() {
    let name = std::env::args().nth(1).unwrap();
    let model = match name.as_str() {
        "lpp" => Model::Pro,
        "mk2" => Model::Mk2,
        "lpx" => Model::X,
        "mini" => Model::MiniMk3,
        "lppmk3" => Model::ProMk3,
        _ => panic!(),
    };
    let image = std::fs::read(format!("build/{name}/fw.bin")).unwrap();
    let mut m = Machine::load_for(model, &image).unwrap();
    let record = std::env::args().nth(2);
    if model == Model::ProMk3 {
        if record.is_some() {
            onboarding::install(&mut m);
        } else {
            // No two writable sectors are adjacent, even for the largest app.
            let mut nor = m.storage().bytes().to_vec();
            onboarding::seed_at(&mut nor, &(1..=4093).step_by(2).collect::<Vec<_>>());
            m.storage().load(&nor).unwrap();
        }
    }
    if let Some(record) = record {
        let wire: Vec<_> = (0..record.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&record[i..i + 2], 16).unwrap())
            .collect();
        if model.is_f1() {
            let mut flash = vec![0xff; model.flash_bytes()];
            flash[0x1e000..0x1e000 + wire.len()].copy_from_slice(&wire);
            m.power_on(&image, &[], false, Some(&flash)).unwrap();
        } else {
            let addr = if model == Model::ProMk3 {
                0xffe100
            } else {
                0xfe000
            };
            let mut nor = m.storage().bytes().to_vec();
            nor[addr..addr + wire.len()].copy_from_slice(&wire);
            m.storage().load(&nor).unwrap();
        }
    }
    if model == Model::ProMk3 {
        m.set_m0_protocol(M0Protocol::Roadrunner).unwrap();
    }
    m.run_until_us(14_000_000).unwrap();
    assert!(m.configured());
    m.drain();
    let mut low = u32::MAX;
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let mut args = line.split_whitespace();
        let op = args.next().unwrap();
        let mut advance = 0;
        let mut result = Vec::new();
        match op {
            "sysex" | "daw" => {
                let cable = if op == "daw" { 0 } else { 16 };
                let data: Vec<u8> = args.map(|s| s.parse().unwrap()).collect();
                let packets: Vec<_> = data
                    .chunks(3)
                    .map(|p| {
                        let mut b = [cable | 4, 0, 0, 0];
                        b[1..=p.len()].copy_from_slice(p);
                        if p.ends_with(&[247]) {
                            b[0] += p.len() as u8;
                        }
                        b
                    })
                    .collect();
                assert_eq!(m.send(&packets), packets.len());
                advance = 300;
            }
            "reboot" => {
                let flash = m.system().memory.flash.clone();
                m.power_on(
                    &image,
                    &[],
                    false,
                    matches!(model, Model::Pro | Model::Mk2).then_some(&flash),
                )
                .unwrap();
                advance = 14000;
            }
            "reset" => {
                m.usb_reset();
                advance = 1200;
            }
            "button" => {
                m.button(
                    args.next().unwrap().parse().unwrap(),
                    args.next().unwrap().parse().unwrap(),
                );
                advance = args.next().unwrap().parse::<u64>().unwrap();
            }
            "midi" => {
                assert_eq!(m.send(&[[0x1b, 0xb0, 54, 93]]), 1);
                advance = 50;
            }
            "led" => {
                let i = args.next().unwrap().parse::<usize>().unwrap() * 3;
                result.extend_from_slice(&m.leds()[i..i + 3]);
                advance = args.next().map_or(0, |ms| ms.parse().unwrap());
            }
            "stack" => result.extend_from_slice(&low.to_le_bytes()),
            _ => panic!(),
        }
        let until = m.time_us() + advance * 1000;
        while m.time_us() < until {
            m.run_until_us((m.time_us() + if op == "reboot" { 10000 } else { 50 }).min(until))
                .unwrap_or_else(|e| panic!("{name} {op} PC {:x?}: {e}", m.cpu.r));
            low = low.min(m.cpu.r[13]);
            if op == "sysex" && m.usb().midi.iter().any(|(_, p)| p.contains(&247)) {
                break;
            }
        }
        for p in m.drain() {
            if p[0] >> 4 != 1 {
                continue;
            }
            let n = match p[0] & 15 {
                4 | 7 => 3,
                5 => 1,
                6 => 2,
                8..=14 if op != "sysex" => 3,
                _ => continue,
            };
            result.extend_from_slice(&p[1..=n]);
        }
        println!(
            "{}",
            result
                .iter()
                .map(|b| b.to_string())
                .collect::<Vec<_>>()
                .join(" ")
        );
    }
}
