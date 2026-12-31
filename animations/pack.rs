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
    let mut ticks = Vec::new();
    let mut runs: Vec<(usize, u8, Vec<u8>)> = Vec::new();
    let mut last = [None::<usize>; 128];

    for frame in 0..usize::from(word(&mut input)) {
        let tick = word(&mut input);
        assert!(tick < 0x8000 && tick <= end);
        ticks.push(tick);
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
            // Several pads follow the same colour sequence with different
            // start times. Split at gaps to leave untouched pads alone.
            for pad in pads {
                let previous = &mut last[pad as usize];
                if let Some(i) = *previous {
                    let (start, _, colors) = &mut runs[i];
                    if *start + colors.len() == frame {
                        colors.push(velocity);
                        continue;
                    }
                }
                *previous = Some(runs.len());
                runs.push((frame, pad, vec![velocity]));
            }
        }
    }
    assert!(input.is_empty());
    let mut palette = Vec::new();
    let mut commands = Vec::new();
    for (start, pad, colors) in runs {
        let offset = palette
            .windows(colors.len())
            .position(|v| v == colors)
            .unwrap_or_else(|| {
                let at = palette.len();
                palette.extend_from_slice(&colors);
                at
            });
        commands.push((start, offset, colors.len(), pad));
    }
    // Stock animations fit in byte-sized fields. Keep larger custom
    // animations working without increasing the stock image size.
    let index = if ticks.len() <= 255 && palette.len() <= 255 {
        "u8"
    } else {
        "usize"
    };
    fs::write(
        out.join("boot.rs"),
        format!(
            "const END_TICK: u16 = {end};
         static TICKS: &[u16] = &{ticks:?};
         static RUNS: &[({index}, {index}, {index}, u8)] = &{commands:?};
         static COLORS: &[u8] = &{palette:?};"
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
