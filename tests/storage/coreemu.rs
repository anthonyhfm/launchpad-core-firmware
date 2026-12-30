// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use coreemu_runtime::machine::{Machine, Model};
use std::{fs, process::Command};
mod onboarding;

const INQUIRY: [[u8; 4]; 2] = [[4, 240, 126, 127], [7, 6, 1, 247]];
fn advance(m: &mut Machine, ms: u64) {
    m.run_until_us(m.time_us() + ms * 1000).unwrap();
}
fn inquiry(m: &mut Machine, model: Model, stock: Option<&[u8]>) -> u64 {
    let (id, version) = match model {
        Model::X => (3, [4, 2, 2]),
        Model::MiniMk3 => (19, [4, 6, 7]),
        Model::ProMk3 => (35, [4, 8, 3]),
        _ => unreachable!(),
    };
    let v = match stock {
        None => [9; 3],
        Some(bin) if model == Model::ProMk3 => match &bin[bin.len() - 8..bin.len() - 4] {
            b"0465" => [4, 6, 5],
            b"0483" => version,
            _ => panic!("unsupported Pro MK3 rollback firmware"),
        },
        Some(_) => version,
    };
    let expected = [
        [4, 240, 126, 0],
        [4, 6, 2, 0],
        [4, 32, 41, id],
        [4, 1, 0, 0],
        [4, 0, v[0], v[1]],
        [6, v[2], 247, 0],
    ];
    m.drain();
    assert!(m.configured());
    assert_eq!(m.send(&INQUIRY), 2);
    let mut reply = vec![];
    for elapsed in 1..=1000 {
        advance(m, 1);
        reply.extend(m.drain().into_iter().filter(|p| p[1] != 0xf8));
        if reply.windows(6).any(|p| p == expected) {
            return elapsed;
        }
    }
    panic!("missing MIDI identity {expected:?}, received {reply:?}");
}
fn boot(model: Model, bin: &[u8], nor: Option<&[u8]>, stock: bool) -> Machine {
    let mut m = Machine::load_for(model, bin).unwrap();
    if let Some(data) = nor {
        m.storage().load(data).unwrap();
    } else if model == Model::ProMk3 {
        onboarding::install(&mut m);
    }
    if stock && model == Model::ProMk3 {
        let mut led = None;
        let mut usb = None;
        for t in 1..=3500 {
            advance(&mut m, 1);
            if led.is_none() && m.leds().iter().any(|&v| v != 0) {
                led = Some(t);
            }
            if usb.is_none() && m.configured() {
                usb = Some(t);
            }
        }
        println!(
            "Pro MK3 boot, first LED {} ms, configured {} ms",
            led.unwrap(),
            usb.unwrap()
        );
    } else {
        advance(&mut m, 3500);
    }
    if model == Model::MiniMk3 {
        let clocks = m.system().rcc.clocks();
        assert_eq!(clocks.hclk, 84_000_000);
        assert_eq!(clocks.usb, 48_000_000);
    }
    inquiry(&mut m, model, stock.then_some(bin));
    m
}
fn save(m: &mut Machine, pro: bool) {
    let controls: &[(i32, u64)] = if pro {
        &[
            (98, 120),
            (-98, 120),
            (90, 120),
            (98, 120),
            (-98, 120),
            (-90, 120),
            (11, 150),
            (-11, 2000),
        ]
    } else {
        &[
            (95, 1100),
            (-95, 150),
            (11, 100),
            (-11, 100),
            (12, 100),
            (-12, 100),
            (95, 100),
            (-95, 6000),
        ]
    };
    for &(k, t) in controls {
        m.button(k.unsigned_abs() as usize, if k > 0 { 1. } else { 0. });
        advance(m, t);
    }
}
fn saved(bytes: &[u8], pro: bool) -> bool {
    if !pro {
        return bytes[0x17000..0x20000].chunks_exact(256).any(|p| {
            p[..4] == [0xa5, 0x5a, 0x6d, 0xcf] && p[4..8] != [0; 4] && p[8..10] == [0; 2]
        });
    }
    bytes[8..4096].chunks_exact(8).any(|e| {
        if !matches!(e[1] >> 6, 1 | 2) || e[2..5] != [0xf0, 0xbf, 0] || e[7] != 1 {
            return false;
        }
        let mut word = u16::from_le_bytes([e[0], e[1]]);
        let mut visited = vec![];
        for i in 0..13 {
            let b = (word & 0x3fff) as usize;
            if !(1..=4093).contains(&b) || visited.contains(&b) {
                return false;
            }
            visited.push(b);
            let block = &bytes[b * 4096..][..4096];
            if i == 0 && &block[2..6] != b"USER" {
                return false;
            }
            word = u16::from_le_bytes([block[0], block[1]]);
        }
        word == 0x7fff
    })
}
// Novation firmware also saves system state alongside a project. Follow its actual
// allocation and check every non-project byte owned by a live file.
fn retained(stock: &[u8], core: &[u8]) -> std::collections::BTreeSet<usize> {
    let mut sectors = std::collections::BTreeSet::new();
    assert_eq!(stock[..8], core[..8]);
    assert!(stock[0xffe000..] == core[0xffe000..]);
    for off in (8..4096).step_by(8) {
        let e = &stock[off..off + 8];
        if e[7] == 1 && e[2..5] == [0xf0, 0xbf, 0] {
            assert_eq!(core[off..off + 8], [0; 8]);
            continue;
        }
        assert_eq!(e, &core[off..off + 8]);
        if e == [255; 8] || e == [0; 8] {
            continue;
        }
        let mut link = u16::from_le_bytes([e[0], e[1]]);
        while link != 0x7fff {
            let n = usize::from(link & 0x3fff);
            assert!((1..=4093).contains(&n) && sectors.insert(n));
            let addr = n * 4096;
            assert!(stock[addr..addr + 4096] == core[addr..addr + 4096]);
            link = u16::from_le_bytes([stock[addr], stock[addr + 1]]);
        }
    }
    sectors
}

fn marked(nor: &[u8], pro: bool) -> usize {
    let data = if pro {
        &nor[4096..0xffe000]
    } else {
        &nor[0x17000..0x20000]
    };
    data.chunks_exact(4096)
        .filter(|b| &b[8..16] == b"coreFS01")
        .count()
}

fn write_palette(m: &mut Machine, value: u8) {
    let mut msg = vec![0xf0, 0x52, 0, 1, 0];
    msg.extend([value; 128]);
    msg.push(0xf7);
    let packets: Vec<_> = msg
        .chunks(3)
        .map(|p| {
            if p.len() == 3 {
                [0x14, p[0], p[1], p[2]]
            } else {
                [0x16, p[0], p[1], 0]
            }
        })
        .collect();
    assert_eq!(m.send(&packets), packets.len());
}

fn verify_reboot(model: Model, core: &[u8], image: &[u8], value: u8) {
    let mut m = boot(model, core, Some(image), false);
    advance(&mut m, 4000);
    m.drain();
    assert_eq!(m.send(&[[0x14, 240, 0x52, 0], [0x17, 0, 0, 247]]), 2);
    advance(&mut m, 300);
    let mut expected = vec![240, 0x52, 0, 1, 0];
    expected.extend([value; 128]);
    expected.push(247);
    let mut reply = Vec::new();
    for packet in m.drain() {
        match packet[0] {
            0x14 => reply.extend_from_slice(&packet[1..]),
            0x16 => reply.extend_from_slice(&packet[1..3]),
            _ => (),
        }
    }
    assert_eq!(reply, expected, "{model:?} palette after reboot");
    assert!(m.storage().bytes() == image);
}

fn measure(model: Model, core: &[u8], image: &[u8]) {
    let mut m = boot(model, core, Some(image), false);
    advance(&mut m, 4000);
    for _ in 0..40 {
        assert_eq!(m.send(&[[0x19, 0x90, 36, 5]]), 1);
        advance(&mut m, 250);
        if m.leds()[33..36].iter().any(|&v| v > 0) {
            break;
        }
    }
    assert!(
        m.leds()[33..36].iter().any(|&v| v > 0),
        "{model:?} pad 11 unlit"
    );
    let idle = inquiry(&mut m, model, None);
    for value in [23, 24] {
        let start = m.storage().generation;
        write_palette(&mut m, value);
        advance(&mut m, 5);
        let mut dark = 0;
        let mut scan_samples = 0;
        let mut low = m.cpu.r[13];
        let before = m.time_us();
        m.drain();
        assert_eq!(m.send(&INQUIRY), 2);
        let mut reply = vec![];
        while m.time_us() - before < 1_000_000 {
            let end = m.time_us() + 1000;
            while m.time_us() < end {
                m.run_until_us((m.time_us() + 25).min(end)).unwrap();
                low = low.min(m.cpu.r[13]);
                if m.exception == 16 + 25 {
                    scan_samples += 1;
                }
            }
            if m.leds()[33..36].iter().all(|&b| b == 0) {
                dark += 1;
            }
            reply.extend(m.drain().into_iter().filter(|p| p[1] != 0xf8));
            if reply.len() >= 6 {
                break;
            }
        }
        assert_eq!(reply.len(), 6);
        assert_eq!(reply[5], [6, 9, 247, 0]);
        let ms = (m.time_us() - before) / 1000;
        advance(&mut m, 300);
        let writes = m.storage().generation - start;
        assert!(writes > 0);
        assert_eq!(dark, 0);
        if model != Model::ProMk3 {
            assert!(scan_samples > 0, "missing TIM1 scan interrupt");
        }
        println!(
            "{model:?} palette {value}: idle {idle} ms, inquiry during save {ms} ms, {writes} mutations, {dark} dark samples, {scan_samples} TIM1 samples, sampled low SP {low:#x}"
        );
    }
    if model != Model::ProMk3 {
        let start = m.time_us();
        let mut active = 0;
        let mut entries = 0;
        let mut scanning = false;
        for t in 1..=250_000 {
            m.run_until_us(start + t).unwrap();
            let now = m.exception == 41;
            if now {
                active += 1;
                if !scanning {
                    entries += 1;
                }
            }
            scanning = now;
            if t % 1000 == 0 {
                assert!(m.leds()[33..36].iter().any(|&v| v > 0));
            }
        }
        assert!(entries > 0);
        println!("{model:?} TIM1 scan: {entries} entries, {active} active samples in 250000");
    }
    verify_reboot(model, core, m.storage().bytes(), 24);
}
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let model = match args[1].as_str() {
        "x" => Model::X,
        "mini-mk3" => Model::MiniMk3,
        "pro-mk3" => Model::ProMk3,
        _ => panic!(),
    };
    let pro = model == Model::ProMk3;
    println!("Testing {}", args[2]);
    let stock = fs::read(&args[2]).unwrap();
    let core = fs::read(&args[3]).unwrap();
    let mut m = boot(model, &stock, None, true);
    save(&mut m, pro);
    let initial = m.storage().bytes().to_vec();
    assert!(saved(&initial, pro));
    let mut m = boot(model, &core, Some(&initial), false);
    let base = m.storage().bytes().to_vec();
    assert_eq!(marked(&base, pro), 1);
    fs::write(format!("target/storage-tests/{}-empty.nor", args[1]), &base).unwrap();
    if pro {
        retained(&initial, &base);
        onboarding::verify(&initial, &base);
        assert!(!saved(&base, true));
    } else {
        assert!(initial[..0x17000] == base[..0x17000] && initial[0x20000..] == base[0x20000..]);
    }
    measure(model, &core, &base);
    for level in ["empty", "partial", "full"] {
        let mut image = base.clone();
        if level != "empty" {
            let file = format!("target/storage-tests/{}.nor", args[1]);
            fs::write(&file, &image).unwrap();
            assert!(
                Command::new(format!("target/storage-tests/{}", args[1]))
                    .env("NOR_IMAGE", &file)
                    .env("FILL", level)
                    .args(["--ignored", "--exact", "fill_fixture"])
                    .status()
                    .unwrap()
                    .success()
            );
            image = fs::read(file).unwrap();
        }
        let n = marked(&image, pro);
        let reserved = if pro {
            retained(&initial, &image)
        } else {
            Default::default()
        };
        let all = if pro { 4093 - reserved.len() } else { 9 };
        assert!(match level {
            "empty" => n == 1,
            "partial" => n >= all / 3 && n < all * 2 / 3,
            _ => n == all,
        });
        if level == "full" {
            measure(model, &core, &image);
        }
        let mut m = boot(model, &stock, Some(&image), true);
        let mut cleanup = 0;
        if pro {
            while m.storage().bytes()[4096..0xffe000]
                .chunks_exact(4096)
                .enumerate()
                .any(|(i, s)| s[..2] != [255; 2] && !reserved.contains(&(i + 1)))
                && cleanup < 250
            {
                advance(&mut m, 1000);
                cleanup += 1;
            }
            let cleaned = m.storage().bytes();
            onboarding::verify(&initial, cleaned);
            for (i, block) in cleaned[4096..0xffe000].chunks_exact(4096).enumerate() {
                if !reserved.contains(&(i + 1)) {
                    assert!(block.iter().all(|&b| b == 255), "not erased {}", i + 1);
                }
            }
            inquiry(&mut m, model, Some(&stock));
        }
        save(&mut m, pro);
        inquiry(&mut m, model, Some(&stock));
        let result = m.storage().bytes().to_vec();
        assert!(
            saved(&result, pro),
            "{model:?} {level}: no OFW data after save"
        );
        let mut back = boot(model, &core, Some(&result), false);
        let after = back.storage().bytes();
        if pro {
            onboarding::verify(&initial, &result);
            onboarding::verify(&initial, after);
            assert_eq!(marked(after, true), 1);
            retained(&result, after);
        } else {
            assert!(result[..0x17000] == after[..0x17000] && result[0x20000..] == after[0x20000..]);
        }
        advance(&mut back, 4000);
        write_palette(&mut back, 31);
        advance(&mut back, 300);
        verify_reboot(model, &core, back.storage().bytes(), 31);
        println!(
            "{model:?} {level}: {} marked sectors, cleanup wait {cleanup}s, USB, MIDI and OFW save passed",
            marked(&image, pro)
        );
    }
}
