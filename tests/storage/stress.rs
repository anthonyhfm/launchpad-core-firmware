// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

//! Keep an independent copy of the last successful version of each file.
//! Use the same sequence of edits on all five simulated flash controllers.
use super::*;

const FILES: [&str; 5] = ["/data/a", "/data/b", "/data/c", "/data/d", "/apps/a.capp"];
const PAYLOAD: usize = BLOCK - 16;
type Files = [Option<Vec<u8>>; FILES.len()];

fn check(files: &Files) -> Result<()> {
    for (name, expected) in FILES.iter().zip(files) {
        match expected {
            Some(data) => check_file(name, data)?,
            None => assert!(!storage::exists(name)?, "{name}"),
        }
    }
    Ok(())
}

fn write(path: &str, data: &[u8], method: usize, chunk: usize) -> Result<()> {
    match method {
        0 => storage::write_atomic(path, data),
        1 => storage::write_stream(path, |w| {
            data.chunks(chunk).try_for_each(|part| w.write(part))
        }),
        2 => storage::write_parts_with(path, &data.chunks(chunk).collect::<Vec<_>>(), &mut || {}),
        _ => {
            let mut tx = storage::Upload::begin(path, data.len() as u32)?;
            for part in data.chunks((chunk / 4).clamp(1, 112) * 4) {
                tx.push(part)?;
            }
            tx.commit(storage::crc32(data), |_, r| {
                let mut out = vec![0; data.len()];
                r.exact(&mut out)?;
                assert_eq!(out.as_slice(), data);
                Ok(())
            })
        }
    }
}

#[test]
fn mixed_operations() -> Result<()> {
    reset();
    run()
}

pub(super) fn run() -> Result<()> {
    // Reproduce a long run by setting COREFS_STRESS_STEPS=50000.
    let steps = std::env::var("COREFS_STRESS_STEPS")
        .map(|s| s.parse::<usize>().unwrap())
        .unwrap_or(1000);
    let mut seed = 47u64;
    let mut next = |n: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 32) as usize % n
    };
    // Exercise page, inline, linked block and raw extent boundaries.
    let sizes = [
        0,
        1,
        2,
        7,
        16,
        24,
        31,
        96,
        124,
        224,
        225,
        230,
        239,
        240,
        241,
        247,
        251,
        255,
        256,
        257,
        511,
        512,
        513,
        804,
        901,
        1008,
        1009,
        1023,
        1024,
        1414,
        PAYLOAD - 1,
        PAYLOAD,
        PAYLOAD + 1,
        PAYLOAD + 17,
        PAYLOAD * 2,
        PAYLOAD * 2 + 1,
    ];
    let chunks = [1, 3, 7, 16, 17, 127, 254, 448, 512, 1025, 2048, 8192];
    let mut files = Files::default();
    let (mut interrupted, mut unchanged, mut full) = (0, 0, 0);
    settings::load();
    storage::mkdir("/data")?;
    for i in 0..steps {
        let k = next(FILES.len());
        let path = FILES[k];
        // Remove, repeat, edit in place, append, shrink and replace.
        let op = next(14);
        let mut data = files[k].clone().unwrap_or_default();
        let app = path.starts_with("/apps/");
        let method = if app { 3 } else { next(4) };
        if op > 4 || files[k].is_none() {
            let n = sizes[next(sizes.len())];
            let fill = next(256) as u8;
            data.resize(if app { n.clamp(1, 3700) } else { n }, fill);
            if op == 5 {
                data.fill(0xff);
            } else if op.is_multiple_of(2) {
                data.fill(fill);
            }
        }
        if op > 1 && op != 5 && !data.is_empty() {
            for _ in 0..=next(4) {
                let j = next(data.len());
                data[j] = next(256) as u8;
            }
        }
        let same = files[k].as_ref() == Some(&data);
        let chunk = chunks[next(chunks.len())];
        let cut = next(13) == 0;
        if cut {
            // The F103 programs a halfword at a time. Include cuts deep
            // inside a data block as well as near the catalog marker.
            let window = match (BLOCK, op) {
                (2048, 0..10) => 50,
                (2048, _) => 500,
                _ => 10,
            };
            cut_after(1 + next(window));
        }
        let mut generation = storage::usage()?.generation;
        let before = ops();
        let result = if op == 0 {
            storage::remove(path)
        } else {
            write(path, &data, method, chunk)
        };
        if op != 0 && same {
            assert_eq!(before, ops(), "rewrote {path} at step {i}");
        }
        match result {
            Ok(()) if op != 0 && same => unchanged += 1,
            Ok(()) => {
                generation += 1;
                files[k] = (op != 0).then_some(data);
            }
            Err(Error::NoSpace | Error::Fragmented) => full += 1,
            Err(Error::NotFound) if op == 0 && files[k].is_none() => (),
            Err(Error::Io) if cut => interrupted += 1,
            Err(e) => panic!("step {i}, {path}, method {method}, chunk {chunk}, {e:?}"),
        }
        if cut || i % 41 == 0 {
            cut_after(usize::MAX);
            reboot();
            storage::mount()?;
        }
        assert_eq!(storage::usage()?.generation, generation, "step {i}");
        if cut || i % 17 == 0 {
            check(&files)?;
        }
        if i % 103 == 0 {
            let level = next(8) as u8;
            settings::update(|s| {
                s.brightness = level;
                s.custom_palette[2][1][i % 128] = next(63) as u8;
            });
            settings::save();
            #[cfg(any(feature = "launchpad-pro", feature = "launchpad-mk2"))]
            settings::flush_requested();
            let saved = settings::get().custom_palette;
            reboot();
            settings::load();
            assert_eq!(settings::get().brightness, level);
            assert_eq!(settings::get().custom_palette, saved);
            check(&files)?;
        }
    }
    println!(
        "{steps} operations, {interrupted} interrupted, {unchanged} unchanged, {full} full or fragmented"
    );
    reboot();
    storage::mount()?;
    check(&files)
}
