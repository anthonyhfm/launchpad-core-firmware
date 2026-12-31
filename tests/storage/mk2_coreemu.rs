// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister
use coreemu_runtime::machine::{Machine, Model};
use std::fs;

fn advance(m: &mut Machine, ms: u64) {
    m.run_until_us(m.time_us() + ms * 1000).unwrap();
}

fn send(m: &mut Machine, cable: u8, bytes: &[u8]) {
    let packets: Vec<_> = bytes
        .chunks(3)
        .map(|p| {
            let mut b = [(cable << 4) | 4, 0, 0, 0];
            b[1..=p.len()].copy_from_slice(p);
            if p.ends_with(&[247]) {
                b[0] += p.len() as u8;
            }
            b
        })
        .collect();
    let count = m.send(&packets);
    assert_eq!(
        count,
        packets.len(),
        "PC {:x} time {} msg {:x?} usb {}",
        m.cpu.r[15],
        m.time_us(),
        bytes,
        m.configured()
    );
}

fn reply(m: &mut Machine, cable: u8, request: &[u8]) -> Vec<u8> {
    m.drain();
    send(m, cable, request);
    advance(m, 100);
    let mut result = Vec::new();
    for packet in m.drain() {
        if packet[0] >> 4 != cable {
            continue;
        }
        let n = match packet[0] & 15 {
            4 | 7 => 3,
            5 => 1,
            6 => 2,
            _ => continue,
        };
        result.extend_from_slice(&packet[1..=n]);
    }
    result
}

fn update(m: &mut Machine, name: &str) {
    let syx = fs::read(name).unwrap();
    for msg in syx.split_inclusive(|&b| b == 247) {
        send(m, 0, msg);
        advance(m, 5);
    }
    advance(m, 8500);
    assert!(m.configured());
    let version = reply(m, 0, &[240, 0, 32, 41, 0, 112, 247]);
    assert_eq!(&version[13..17], &[9, 9, 9, 13]);
}

fn check_usb_rx(m: &mut Machine) {
    // Drop a partial identity inquiry across re-enumeration.
    let start = [4, 240, 126, 127];
    let end = [7, 6, 1, 247];
    assert_eq!(m.send(&[start]), 1);
    advance(m, 10);
    m.usb_reset();
    advance(m, 1000);
    assert!(m.configured());
    m.drain();
    assert_eq!(m.send(&[end]), 1);
    advance(m, 10);
    assert!(!m.drain().contains(&[4, 32, 41, 105]));

    // Force backpressure, then keep sending feedback while pressing and
    // releasing pad 11. Both edges must reach the host during the stream.
    let mut burst = vec![[0x19, 0x90, 37, 5]; 768];
    burst.extend([start, end]);
    assert_eq!(m.send(&burst), burst.len());
    advance(m, 50);
    assert!(m.drain().contains(&[4, 32, 41, 105]));
    for (pressure, velocity) in [(1.0, 127), (0.0, 0)] {
        m.button(11, pressure);
        for i in 0..100 {
            let events = [[0x19, 0x90, 37, i]; 48];
            assert_eq!(m.send(&events), events.len());
            advance(m, 1);
        }
        let notes: Vec<_> = m.drain().into_iter().filter(|p| p[0] == 0x19).collect();
        assert_eq!(notes, [[0x19, 0x90, 36, velocity]]);
    }
    println!("USB reset, burst recovery and pad input during MIDI traffic passed");
}

fn main() {
    let boot = fs::read("build/mk2-bootloader.bin").unwrap();
    let initial = vec![0xff; 128 * 1024];
    let mut m = Machine::from_storage(Model::Mk2, &[], &boot, true, Some(&initial)).unwrap();
    advance(&mut m, 3000);
    update(&mut m, "build/mk2/fw.syx");
    let flash = &m.system().memory.flash;
    let low = fs::read("build/mk2/fw.bin").unwrap();
    assert!(&flash[..0x3400] == boot);
    assert!(&flash[0x3400..0x3400 + low.len()] == low);
    assert_eq!(&flash[0x1c000..0x1c004], b"ROOT");
    println!("Single SysEx installed through factory loader");
    let before = flash.to_vec();
    let mut palette = vec![240, 0x52, 1, 1, 0];
    palette.extend([42; 128]);
    palette.push(247);
    // Force catalog recycling and a page erase on a nonempty volume.
    for value in 30..=42 {
        palette[5..133].fill(value);
        send(&mut m, 1, &palette);
        advance(&mut m, 350);
    }
    let saved = m.system().memory.flash.to_vec();
    assert!(saved[..0x10000] == before[..0x10000]);
    assert!(saved[0x10000..] != before[0x10000..]);
    let mut cold = Machine::from_storage(Model::Mk2, &low, &boot, false, Some(&saved)).unwrap();
    advance(&mut cold, 5000);
    assert_eq!(reply(&mut cold, 1, &[240, 0x52, 1, 0, 0, 247]), palette);
    println!("Palette survived a cold start, code and boot settings unchanged");
    advance(&mut cold, 9000);
    check_usb_rx(&mut cold);
    let mut unknown = saved.clone();
    unknown[0x10000..].fill(0xff);
    unknown[0x1e000] = 0x42;
    let mut cold = Machine::from_storage(Model::Mk2, &low, &boot, false, Some(&unknown)).unwrap();
    advance(&mut cold, 5000);
    assert!(cold.configured() && cold.system().memory.flash[..] == unknown);
    println!("Unknown presets preserved");
}
