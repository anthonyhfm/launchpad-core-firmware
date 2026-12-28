// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use std::{env, fs, path::Path};

#[allow(dead_code)]
#[path = "../src/utils/layout.rs"]
mod layout;

pub fn generate(out: &Path) {
    let model = ["mini-mk3", "mk2", "pro", "pro-mk3"]
        .into_iter()
        .find(|name| {
            let feature = name.to_ascii_uppercase().replace('-', "_");
            env::var_os(format!("CARGO_FEATURE_LAUNCHPAD_{feature}")).is_some()
        })
        .unwrap_or("x");
    let path = format!("animations/launchpad-{model}.bin");
    println!("cargo:rerun-if-changed={path}");
    println!("cargo:rerun-if-changed=src/utils/layout.rs");
    let bytes = fs::read(path).unwrap();
    let mut input = bytes.as_slice();
    let end = word(&mut input);
    let mut commands = Vec::new();
    let mut groups = Vec::<Vec<u8>>::new();

    for _ in 0..word(&mut input) {
        let tick = word(&mut input);
        assert!(tick < 0x8000 && tick <= end);
        commands.push(0x8000 | tick);
        for _ in 0..byte(&mut input) {
            let velocity = byte(&mut input);
            assert!(velocity < 128);
            let count = byte(&mut input);
            let list = input.split_off(..usize::from(count & 127)).unwrap();
            let pads: Vec<_> = if count < 128 {
                list.iter().copied().map(layout::dr_to_xy).collect()
            } else {
                (0..list.len() * 8)
                    .filter(|i| list[i / 8] & (1 << (i % 8)) != 0)
                    .map(|i| layout::dr_to_xy(i as u8))
                    .collect()
            };
            let index = groups.iter().position(|g| *g == pads).unwrap_or_else(|| {
                groups.push(pads);
                groups.len() - 1
            });
            commands.push(u16::from_be_bytes([
                velocity,
                u8::try_from(index).expect("too many pad groups"),
            ]));
        }
    }
    assert!(input.is_empty());
    let mut offsets = vec![0u16];
    let mut pads = Vec::new();
    for group in groups {
        pads.extend(group);
        offsets.push(u16::try_from(pads.len()).unwrap());
    }
    fs::write(
        out.join("boot.rs"),
        format!(
            "const END_TICK: u16 = {end};
         static COMMANDS: &[u16] = &{commands:?};
         static OFFSETS: &[u16] = &{offsets:?};
         static PADS: &[u8] = &{pads:?};"
        ),
    )
    .unwrap();
}

fn byte(input: &mut &[u8]) -> u8 {
    *input.split_off_first().expect("truncated boot animation")
}

fn word(input: &mut &[u8]) -> u16 {
    u16::from_le_bytes([byte(input), byte(input)])
}
