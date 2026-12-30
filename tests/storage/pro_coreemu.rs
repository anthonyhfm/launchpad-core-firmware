// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use coreemu_runtime::machine::{Machine, Model};
use std::{fs, process::Command};

const START: usize = 0x1bc00;
const END: usize = 0x1fc00;
fn image(m: &Machine) -> &[u8] {
    &m.system().memory.flash
}

fn advance(m: &mut Machine, ms: u64) {
    m.run_until_us(m.time_us() + 1000 * ms).unwrap();
}

fn boot(bin: &[u8], flash: &[u8]) -> Machine {
    let mut m = Machine::from_storage(Model::Pro, bin, &[], false, Some(flash)).unwrap();
    advance(&mut m, 5000);
    assert!(m.configured());
    m.drain();
    assert_eq!(m.send(&[[4, 240, 126, 127], [7, 6, 1, 247]]), 2);
    advance(&mut m, 30);
    let response = m.drain();
    assert!(
        response.contains(&[4, 32, 41, 81]),
        "missing Pro identity: {response:?}"
    );
    m
}

fn palette(m: &mut Machine, slot: u8, value: Option<u8>) {
    let mut data = vec![240, 0x52, slot, value.is_some() as u8, 0];
    if let Some(v) = value {
        data.extend([v; 128]);
    }
    data.push(247);
    let packets: Vec<_> = data
        .chunks(3)
        .map(|p| {
            let mut b = [0x14, 0, 0, 0];
            b[1..=p.len()].copy_from_slice(p);
            if p.ends_with(&[247]) {
                b[0] += p.len() as u8;
            }
            b
        })
        .collect();
    m.drain();
    assert_eq!(m.send(&packets), packets.len());
}

fn verify_palette(m: &mut Machine, slot: u8, value: u8) {
    palette(m, slot, None);
    advance(m, 100);
    let response = m.drain();
    assert_eq!(response.len(), 45);
    let mut expected = vec![240, 0x52, slot, 1, 0];
    expected.extend([value; 128]);
    expected.push(247);
    let mut data = Vec::new();
    for (i, p) in response.iter().enumerate() {
        let last = i == 44;
        assert_eq!(p[0], if last { 0x16 } else { 0x14 });
        data.extend_from_slice(&p[1..if last { 3 } else { 4 }]);
    }
    assert_eq!(data, expected);
}

fn main() {
    let bin = fs::read("build/lpp/fw.bin").unwrap();
    assert!(0x6400 + bin.len() <= START);
    let mut flash = vec![0xff; 128 * 1024];
    flash[..0x6400].fill(0xa6);
    flash[END..].fill(0x5a);
    let mut m = boot(&bin, &flash);
    assert_eq!(&image(&m)[START..START + 4], b"ROOT");
    // A clean boot writes only the first catalog header.
    assert_eq!(&image(&m)[START + 16..END], &flash[START + 16..END]);
    let mut low = u32::MAX;
    let mut slowest = 0;
    // At least one turn through every block even with multiple palette
    // commits per block. Check both the initial fill and actual recycling.
    for i in 0..24u8 {
        m.take_program_change();
        palette(&mut m, i % 3, Some(i + 20));
        let start = m.time_us();
        let mut last = 0;
        for j in 0..8000 {
            if j % 400 == 200 {
                assert_eq!(m.send(&[[4, 240, 126, 127], [7, 6, 1, 247]]), 2);
            }
            m.run_until_us(m.time_us() + 25).unwrap();
            low = low.min(m.cpu.r[13]);
            if m.take_program_change() {
                last = m.time_us();
            }
        }
        assert!(last > start);
        slowest = slowest.max(last - start);
        assert!(m.drain().contains(&[4, 32, 41, 81]));
        if i == 14 {
            let used = image(&m)[START..END]
                .chunks_exact(2048)
                .filter(|b| &b[..4] == b"ROOT")
                .count();
            assert!(used < 8, "catalog updates failed to share blocks");
            println!("Pro 15 palette saves occupied {used} of 8 blocks");
        }
    }
    let saved = image(&m).to_vec();
    assert_eq!(&saved[..0x6400], &flash[..0x6400]);
    assert_eq!(&saved[0x6400..0x6400 + bin.len()], &bin);
    assert_eq!(
        &saved[0x6400 + bin.len()..START],
        &flash[0x6400 + bin.len()..START]
    );
    for block in saved[START..END].chunks_exact(2048) {
        assert_eq!(&block[..4], b"ROOT");
    }
    assert!(saved[END - 1024..END].iter().any(|&v| v != 0xff));
    assert_eq!(&saved[END..], &flash[END..]);
    let mut m = boot(&bin, &saved);
    assert_eq!(image(&m), saved);
    for slot in 0..3 {
        verify_palette(&mut m, slot, 41 + slot);
    }
    palette(&mut m, 2, Some(43));
    advance(&mut m, 300);
    assert_eq!(image(&m), saved);
    println!(
        "Pro 24 saves with USB traffic, lowest sampled SP {low:#x}, last write by {slowest} us, all palettes survived"
    );
    let nm = Command::new("arm-none-eabi-nm")
        .arg("target/thumbv7m-none-eabi/release/core")
        .output()
        .unwrap();
    let symbols = std::str::from_utf8(&nm.stdout).unwrap();
    let stack_end = symbols
        .lines()
        .find(|line| line.ends_with(" _stack_end"))
        .unwrap();
    let limit = u32::from_str_radix(stack_end.split_whitespace().next().unwrap(), 16).unwrap();
    assert!(low > limit, "stack crossed {limit:#x}");
    println!("Pro sampled stack margin {} bytes", low - limit);

    // Interrupt an identity request. Its tail must not complete the old
    // frame, and the next request must get through after a full RX burst.
    let start = [4, 240, 126, 127];
    let end = [7, 6, 1, 247];
    assert_eq!(m.send(&[start]), 1);
    advance(&mut m, 10);
    m.usb_reset();
    advance(&mut m, 1000);
    assert!(m.configured());
    m.drain();
    assert_eq!(m.send(&[end]), 1);
    advance(&mut m, 10);
    assert!(!m.drain().contains(&[4, 32, 41, 81]));
    let mut burst = vec![[0x19, 0x90, 36, 5]; 768];
    burst.extend([start, end]);
    assert_eq!(m.send(&burst), burst.len());
    advance(&mut m, 50);
    assert!(m.drain().contains(&[4, 32, 41, 81]));

    flash[END - 1] = 0x42;
    let mut m = boot(&bin, &flash);
    palette(&mut m, 0, Some(23));
    advance(&mut m, 300);
    assert_eq!(&image(&m)[START..], &flash[START..]);
    if let Some(path) = std::env::args().nth(1) {
        let stock = fs::read(path).unwrap();
        assert_eq!(stock.len() + 0x6400, 0x1bc80);
        flash[END - 1] = 0xff;
        flash[0x6400..0x1bc80].copy_from_slice(&stock);
        let m = boot(&bin, &flash);
        assert_eq!(&image(&m)[START..START + 4], b"ROOT");
        assert_eq!(&image(&m)[END..], &flash[END..]);
        let original = boot(&stock, &saved);
        let mixed = image(&original).to_vec();
        assert_eq!(&mixed[START..0x1bc80], &stock[START - 0x6400..]);
        assert_eq!(&mixed[0x1c000..END], &saved[0x1c000..END]);
        let mut m = boot(&bin, &mixed);
        palette(&mut m, 0, Some(23));
        advance(&mut m, 300);
        assert_eq!(&image(&m)[START..], &mixed[START..]);
        println!("Pro retained 182 tail and mixed-volume fallback passed");
    }
}
