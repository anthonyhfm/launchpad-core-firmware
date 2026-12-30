// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

// Exercise the real project codec against both coreFS flash simulators.
#[path = "../../src/app/sequencer/player.rs"]
mod player;
#[path = "../../src/app/sequencer/project.rs"]
mod project;
#[path = "../../src/app/sequencer/record.rs"]
mod record;
use crate::storage::{self, Error, Result};
use player::Player;
#[cfg(feature = "launchpad-pro-mk3")]
use project::DEFAULT_PATTERN;
use project::{CAPACITY, NONE, Project};
use std::cell::RefCell;

thread_local! {static OUTPUT: RefCell<Vec<[u8;3]>>=RefCell::default();}
fn send(ch: u8, n: u8, v: u8) {
    OUTPUT.with_borrow_mut(|out| out.push([ch, n, v]));
}
fn realtime(s: u8) {
    send(s, 0, 0);
}
fn drain() -> Vec<[u8; 3]> {
    OUTPUT.take()
}
fn empty() -> Project {
    let mut p = Project::ZERO;
    p.init();
    p
}
fn mount() -> Result<()> {
    #[cfg(feature = "components")]
    crate::reset();
    #[cfg(not(feature = "components"))]
    crate::Flash::new().install(usize::MAX);
    storage::mount()
}

#[cfg(feature = "launchpad-pro-mk3")]
#[test]
fn all_projects_can_coexist_at_maximum_size() -> Result<()> {
    mount()?;
    let mut p = empty();
    for pattern in 0..32 {
        for step in 0..32 {
            for pitch in [36, 38, 39, 41, 43, 44, 46, 48] {
                assert!(p.assign(pattern, step, pitch, 96, 0, false));
            }
        }
    }
    // Distinguish files at both ends of each thirteen-sector chain.
    for slot in 0..64 {
        p.color = slot % 8;
        p.bpm = 80 + slot;
        p.edit(31, 31)[7][3] = 127 - slot;
        p.save(slot)?;
    }
    project::remember(63)?;
    let before = (crate::ops(), storage::usage()?.generation);
    let mut polls = 0;
    p.save_with(63, &mut || polls += 1)?;
    project::remember(63)?;
    assert!(polls >= 192, "MIDI must keep running during a comparison");
    assert_eq!((crate::ops(), storage::usage()?.generation), before);
    // Replacing a full slot must not touch the startup marker or its neighbours.
    p.bpm = 220;
    p.color = 1;
    p.edit(31, 31)[7][3] = 32;
    p.save(32)?;
    crate::reboot();
    storage::mount()?;
    let mut colors = [NONE; 64];
    assert_eq!(project::catalog(&mut colors), 63);
    for slot in 0..64u8 {
        assert!(p.load(slot)?);
        assert_eq!(p.color, if slot == 32 { 1 } else { slot % 8 });
        assert_eq!(colors[slot as usize], p.color);
        assert_eq!(p.bpm, if slot == 32 { 220 } else { 80 + slot });
        let last = if slot == 32 { 32 } else { 127 - slot };
        assert_eq!(p.notes(31, 31)[7][3], last);
        for pat in 0..32 {
            for step in 0..32 {
                assert_eq!(p.notes(pat, step).len(), 8);
            }
        }
    }
    Ok(())
}

#[cfg(feature = "launchpad-pro-mk3")]
#[test]
fn project_io_polls_between_pages_and_survives_each_interrupted_write() -> Result<()> {
    mount()?;
    let mut p = empty();
    assert!(p.assign(0, 0, 60, 127, 0, false));
    p.save(9)?;
    let before = crate::image();
    let mut desired = empty();
    desired.bpm = 215;
    for pattern in 0..32 {
        for step in 0..32 {
            for pitch in [36, 38, 39, 41, 43, 44, 46, 48] {
                assert!(desired.assign(pattern, step, pitch, 100, 4, false));
            }
        }
    }
    crate::interrupt(&before, usize::MAX);
    storage::mount()?;
    let mut polls = 0;
    desired.save_with(9, &mut || {
        assert_eq!(storage::used(), Err(Error::Busy));
        polls += 1;
    })?;
    let count = crate::ops();
    assert!(
        polls >= 192,
        "expected callbacks across all thirteen sectors"
    );
    let mut copy = Project::ZERO;
    let mut reads = 0;
    assert!(copy.stage(9, &mut || reads += 1)?);
    assert!(reads >= 96);
    assert_eq!(copy.notes(31, 31), desired.notes(31, 31));
    // The test NOR cuts each erase or program halfway through. A reset
    // must find the original file, never a partial new sector chain.
    for cut in 1..=count {
        crate::interrupt(&before, cut);
        storage::mount()?;
        assert!(
            desired.save_with(9, &mut || {}).is_err(),
            "write {cut}/{count}"
        );
        crate::reboot();
        storage::mount()?;
        assert!(copy.load(9)?);
        assert_eq!(copy.bpm, p.bpm);
        assert_eq!(copy.notes(0, 0), p.notes(0, 0));
        assert!(copy.notes(31, 31).is_empty());
    }
    crate::interrupt(&before, usize::MAX);
    storage::mount()?;
    project::remember_with(9, &mut || {})?;
    project::remove_with(9, &mut || {})?;
    assert_eq!(project::catalog(&mut [NONE; 64]), 9);
    assert!(!project::exists(9)?);
    Ok(())
}

#[test]
fn full_project_and_failed_overwrite() -> Result<()> {
    mount()?;
    let mut p = empty();
    // Fill with distinct in-scale notes even where the track maps pitches.
    p.color = 6;
    p.live = [12, 1, 1, 3, 0, 15, 2, 3, 5, 6, 8, 11];
    p.bpm = 240;
    p.swing = 20;
    p.tracks[3] = [15, 2, 96];
    p.chains[0] = 0x27;
    p.scenes[15][2] = 0x17;
    p.arrangement = [7, 4, 12, 0b0101];
    p.patterns[27] = [3, 30, 7, 3];
    for i in (0..CAPACITY).rev() {
        assert!(p.assign(
            (i / 256) as u8,
            ((i / 8) % 32) as u8,
            [0, 2, 3, 5, 7, 8, 10, 12][i % 8],
            100,
            5,
            false
        ));
    }
    assert!(!p.assign(31, 31, 127, 99, 1, true));
    let mut loaded = empty();
    #[cfg(feature = "launchpad-pro-mk3")]
    {
        p.save(63)?;
        let mut colors = [NONE; 64];
        project::catalog(&mut colors);
        assert_eq!(colors[63], 6);
        loaded.load(63)?;
    }
    #[cfg(not(feature = "launchpad-pro-mk3"))]
    let mut snapshot = {
        let mut snapshot = project::Autosave::NEW;
        snapshot.open(&mut empty())?;
        assert!(snapshot.commit(&p)?);
        first(&mut loaded)?;
        snapshot
    };
    assert_eq!(loaded.patterns, p.patterns);
    assert_eq!(loaded.live, p.live);
    assert_eq!(loaded.tracks, p.tracks);
    assert_eq!(loaded.scenes, p.scenes);
    assert_eq!(loaded.arrangement, p.arrangement);
    assert_eq!(loaded.chains, p.chains);
    for a in 0..32 {
        for b in 0..32 {
            assert_eq!(loaded.notes(a, b), p.notes(a, b));
        }
    }
    #[cfg(not(feature = "launchpad-pro-mk3"))]
    {
        let mut added = 0;
        for i in 0..64 {
            let path = format!("/f{i:02}");
            if let Err(err) = storage::write_atomic(&path, &vec![0xdb; 233 + CAPACITY * 6]) {
                assert_eq!(err, Error::NoSpace);
                break;
            }
            added += 1;
        }
        #[cfg(any(feature = "launchpad-pro", feature = "launchpad-mk2"))]
        {
            // The second 1 KiB page is still empty. A complete new
            // version fits there even without a free data block.
            assert_eq!(storage::available()?, 0);
            p.bpm = 239;
            assert!(snapshot.commit(&p)?);
            first(&mut loaded)?;
            assert_eq!(loaded.bpm, 239);
            assert_eq!(storage::available()?, 0);
        }
        // The X and Mini still have room to replace the first block
        // alone. Force a new link through the last block as well.
        p.color = 1;
        let last = (CAPACITY / 256).saturating_sub(1) as u8;
        let step = ((CAPACITY - 1) / 8 % 32) as u8;
        p.edit(last, step)[0][3] = 77;
        assert_eq!(snapshot.commit(&p), Err(Error::NoSpace));
        first(&mut loaded)?;
        assert_eq!(loaded.color, 6);
        assert!(added > 0);
        storage::remove(&format!("/f{:02}", added - 1))?;
        assert!(snapshot.commit(&p)?, "a failed save must remain dirty");
        first(&mut loaded)?;
        assert_eq!(loaded.color, 1);
        assert_eq!(loaded.notes(last, step)[0][3], 77);
        assert!(!snapshot.commit(&p)?);
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    {
        project::remove(63)?;
        assert!(!project::exists(63)?);
    }
    Ok(())
}
#[test]
fn rejects_broken_files_without_replacing_work() -> Result<()> {
    mount()?;
    let mut p = empty();
    assert!(p.assign(0, 0, 60, 99, 0, false));
    p.write_file("/seq00", &p.chains)?;
    let mut raw = [0; 239];
    assert_eq!(storage::read("/seq00", &mut raw)?, raw.len());
    assert_eq!(&raw[..9], b"SEQ\x02\x03\x78\x32\x00\x00");
    for i in [
        0, 3, 4, 5, 6, 7, 8, 9, 10, 11, 21, 25, 89, 90, 91, 92, 218, 219, 220, 221, 222, 223, 224,
        225, 232, 234, 235, 236, 237, 238,
    ] {
        let mut bad = raw;
        bad[i] = 255;
        storage::write_atomic("/seq00", &bad)?;
        #[cfg(feature = "launchpad-pro-mk3")]
        {
            assert_eq!(p.load(0), Err(Error::Corrupt), "byte {i}");
            assert_eq!(p.notes(0, 0)[0][2], 72);
        }
        #[cfg(not(feature = "launchpad-pro-mk3"))]
        {
            let mut snapshot = project::Autosave::NEW;
            let mut p = empty();
            assert_eq!(snapshot.open(&mut p), Err(Error::Corrupt), "byte {i}");
            assert!(p.notes(0, 0).is_empty());
            assert_eq!(p.bpm, 120);
            assert!(p.assign(0, 0, 45, 77, 0, false));
            let before = crate::ops();
            assert_eq!(snapshot.commit(&p), Err(Error::Corrupt));
            assert_eq!(crate::ops(), before);
        }
    }
    storage::write_atomic("/seq00", &raw[..238])?;
    assert_eq!(first(&mut p), Err(Error::Corrupt));
    Ok(())
}
fn first(p: &mut Project) -> Result<bool> {
    #[cfg(feature = "launchpad-pro-mk3")]
    {
        p.load(0)
    }
    #[cfg(not(feature = "launchpad-pro-mk3"))]
    {
        let mut auto = project::Autosave::NEW;
        auto.open(p)
    }
}

#[test]
fn pattern_edit_wear() -> Result<()> {
    use crate::{erase_log, ops, wear::measure};

    mount()?;
    crate::settings::load();
    let mut p = empty();
    #[cfg(not(feature = "launchpad-pro-mk3"))]
    let mut auto = project::Autosave::NEW;
    #[cfg(not(feature = "launchpad-pro-mk3"))]
    auto.open(&mut p)?;
    #[cfg(not(feature = "launchpad-pro-mk3"))]
    let mut save = |p: &Project| auto.commit(p).map(|_| ());
    #[cfg(feature = "launchpad-pro-mk3")]
    let save = |p: &Project| p.save(0);
    // All five profiles can hold four notes on each of 32 steps.
    let start = erase_log().len();
    let generation = storage::usage()?.generation;
    measure("add 128 notes", || {
        for i in 0..128 {
            assert!(p.assign(0, i / 4, 36 + i % 4, 96, 0, false));
            save(&p)?;
        }
        Ok(())
    })?;
    let max_erases = match crate::BLOCK {
        2048 => 100,
        3840 => 20,
        _ => 0,
    };
    assert!(erase_log().len() - start <= max_erases);
    assert_eq!(storage::usage()?.generation, generation + 128);
    let before = (ops(), storage::usage()?.generation);
    measure("repeat 128 saves", || (0..128).try_for_each(|_| save(&p)))?;
    assert_eq!((ops(), storage::usage()?.generation), before);
    measure("128 tempo edits", || {
        for _ in 0..128 {
            p.bpm = if p.bpm == 120 { 115 } else { 120 };
            save(&p)?;
        }
        Ok(())
    })?;
    measure("128 velocity edits", || {
        for _ in 0..128 {
            p.edit(0, 31)[3][3] ^= 0x40; // 96 ↔ 32
            save(&p)?;
        }
        Ok(())
    })?;
    assert_eq!(storage::usage()?.generation, generation + 384);
    crate::reboot();
    storage::mount()?;
    let mut disk = empty();
    assert!(first(&mut disk)?);
    for step in 0..32 {
        assert_eq!(disk.notes(0, step), p.notes(0, step));
    }
    assert_eq!(disk.bpm, p.bpm);
    Ok(())
}

#[test]
fn legacy_project_migrates_polyphony_and_relative_pitch() -> Result<()> {
    mount()?;
    let mut p = empty();
    p.root = 7;
    p.write_file("/seq00", &p.chains)?;
    let mut raw = [0; 233];
    assert_eq!(storage::read("/seq00", &mut raw)?, raw.len());
    raw[3] = 1;
    raw[221..].copy_from_slice(&[8, 1, 43, 101, 0, 7, 8, 1, 50, 72, 253, 35]);
    storage::write_atomic("/seq00", &raw)?;
    p = empty();
    assert!(first(&mut p)?);
    let chord = [[8, 1, 48, 101, 6, 7], [40, 161, 55, 72, 192, 35]];
    assert_eq!(p.notes(8, 1), chord);
    assert_eq!(p.live, empty().live);
    p.write_file("/seq00", &p.chains)?;
    p = empty();
    assert!(first(&mut p)?);
    assert_eq!(p.notes(8, 1), chord);
    Ok(())
}
#[test]
fn pool_edits_preserve_order_and_polyphony() {
    let mut p = empty();
    for n in 0..8 {
        assert!(p.assign(2, 31, n, 127, 0, true));
    }
    assert!(!p.assign(2, 31, 8, 127, 1, true));
    assert!(!p.replace(2, 31, 1, Some([2, 31, 0])));
    assert!(p.replace(0, NONE, NONE, Some([2, NONE, NONE])));
    assert_eq!(p.notes(0, 31).len(), 8);
    assert!(p.assign(2, 31, 3, 127, 0, true));
    assert!(p.replace(2, 30, NONE, Some([2, 31, NONE])));
    assert_eq!(p.notes(2, 30).len(), 7);
    assert!(p.replace(0, NONE, NONE, None));
    assert!(p.notes(0, 31).is_empty());
    assert_eq!(p.notes(2, 31).len(), 7);
}
#[test]
#[cfg(feature = "launchpad-pro-mk3")]
fn subdivision_clocks_and_record_boundaries() {
    // Surface order, including coincident attacks at the three fastest rates.
    let attacks = [
        [0, 4, 8, 12, 16, 20],
        [0, 2, 5, 8, 10, 13],
        [0, 2, 4, 6, 8, 10],
        [0, 2, 3, 4, 6, 7],
        [0, 1, 2, 3, 4, 5],
        [0, 0, 1, 2, 2, 3],
        [0, 0, 1, 1, 2, 2],
        [0, 0, 0, 1, 1, 1],
    ];
    for (index, &rate) in player::RATES.iter().enumerate() {
        for micro in 0..6 {
            assert_eq!(
                player::micro_tick(rate, micro),
                attacks[index][micro as usize]
            );
        }
        let mut p = empty();
        p.patterns[0] = [31, 31, index as u8, 0];
        p.patterns[1] = [2, 7, index as u8, 1];
        p.chains[0] = 1;
        let mut engine = Player::NEW;
        engine.start(&mut p, false, true);
        for m in 0..=rate {
            for free in [false, true] {
                let (pattern, step, _, onset, deadline) = engine.record_position(&p, 0, free);
                let next = m == rate || (!free && m > rate.div_ceil(2));
                assert_eq!((pattern, step), if next { (1, 7) } else { (0, 31) });
                let start = if next {
                    rate
                } else if free {
                    m
                } else {
                    0
                };
                assert_eq!(onset, u32::from(start));
                let window = if free { rate } else { rate.div_ceil(2) + 1 };
                assert_eq!(deadline, u32::from(window + if next { rate } else { 0 }));
            }
            engine.tick(&mut p, true);
        }
        drain();
    }
}

#[test]
fn transport_clocks_gates_and_microsteps() {
    let mut p = empty();
    let mut player = Player::NEW;
    p.assign(0, 0, 48, 96, 0, false);
    p.assign(0, 0, 49, 100, 3, false);
    p.edit(0, 0)[0][4] = 12;
    player.start(&mut p, false, false);
    assert_eq!(drain(), [[0xfa, 0, 0], [0xf8, 0, 0], [0, 48, 96]]);
    let mut notes = Vec::new();
    let mut clocks = 0;
    for tick in 1..=500 {
        player.tick(&mut p, false);
        for e in drain() {
            if e[0] == 0xf8 {
                clocks += 1;
            } else {
                notes.push((tick, e));
            }
        }
    }
    assert_eq!(clocks, 24);
    assert_eq!(
        notes,
        [(63, [0, 49, 100]), (187, [0, 49, 0]), (249, [0, 48, 0])]
    );
    assert_eq!(player.step(0), 4);
    player.start(&mut p, false, true);
    drain();
    for _ in 0..500 {
        player.tick(&mut p, false);
    }
    assert_eq!(player.step(0), 0);
    assert!(drain().is_empty(), "external clock is stationary before F8");
    player.tick(&mut p, true);
    assert_eq!(drain(), [[0xf8, 0, 0], [0, 48, 96]]);
    for _ in 0..6 {
        player.tick(&mut p, true);
    }
    assert_eq!(player.step(0), 1);
    player.stop();
    let output: Vec<_> = drain().into_iter().filter(|e| e[0] != 0xf8).collect();
    assert_eq!(output, [[0, 49, 100], [0, 49, 0], [0, 48, 0]]);
}
#[test]
fn startup_slot_and_voice_holes_survive_reboot() -> Result<()> {
    mount()?;
    #[cfg(feature = "launchpad-pro-mk3")]
    let mut colors = [NONE; 64];
    #[cfg(feature = "launchpad-pro-mk3")]
    {
        for invalid in [&[][..], &[64], &[7, 1]] {
            storage::write_atomic("/.seq-last", invalid)?;
            assert_eq!(project::catalog(&mut colors), 0);
        }
        project::remember(63)?;
        assert_eq!(project::catalog(&mut colors), 63);
        assert_eq!(colors[63], NONE);
    }
    let mut p = empty();
    for pitch in 60..68 {
        assert!(p.assign(0, 0, pitch, 127, 0, false));
    }
    for pitch in [61, 64, 65] {
        assert!(p.assign(0, 0, pitch, 127, 0, true));
    }
    let mut loaded = empty();
    p.write_file("/seq00", &p.chains)?;
    assert!(first(&mut loaded)?);
    let slots = |p: &Project| p.notes(0, 0).iter().map(|e| e[0] >> 5).collect::<Vec<_>>();
    assert_eq!(slots(&loaded), [0, 2, 3, 6, 7]);
    assert!(loaded.assign(0, 0, 71, 81, 1, false));
    assert!(loaded.assign(0, 0, 72, 82, 2, false));
    assert_eq!(slots(&loaded), [0, 1, 2, 3, 4, 6, 7]);
    #[cfg(feature = "launchpad-pro-mk3")]
    {
        assert_eq!(project::catalog(&mut colors), 63);
        assert_eq!(colors[0], 3);
    }
    let mut bytes = [0; 233 + 5 * 6];
    storage::read("/seq00", &mut bytes)?;
    bytes[239] = 0; // Duplicate the first voice in the next record.
    storage::write_atomic("/seq00", &bytes)?;
    assert_eq!(first(&mut loaded), Err(Error::Corrupt));
    #[cfg(feature = "launchpad-pro-mk3")]
    assert_eq!(slots(&loaded), [0, 1, 2, 3, 4, 6, 7]);
    Ok(())
}

#[test]
fn polyphony_removes_retriggers_then_short_gates_before_attacking() {
    let mut p = empty();
    let mut player = Player::NEW;
    for pitch in 36..41 {
        assert!(p.assign(0, 0, pitch, 96, 0, false));
    }
    for event in p.edit(0, 0) {
        event[4] = 48;
    }
    for pitch in 44..47 {
        assert!(p.assign(0, 1, pitch, 96, 0, false));
    }
    for event in p.edit(0, 1) {
        event[4] = 18;
    }
    for pitch in [47, 39, 48] {
        assert!(p.assign(0, 2, pitch, 96, 0, false));
    }
    for event in p.edit(0, 2) {
        event[4] = 30;
    }
    player.start(&mut p, false, true);
    for _ in 0..12 {
        player.tick(&mut p, true);
    }
    drain();
    player.tick(&mut p, true);
    assert_eq!(
        drain(),
        [
            [0xf8, 0, 0],
            [0, 39, 0],
            [0, 44, 0],
            [0, 45, 0],
            [0, 47, 96],
            [0, 39, 96],
            [0, 48, 96]
        ]
    );
    player.stop();
    assert_eq!(drain(), [46, 47, 39, 48, 36, 37, 38, 40].map(|n| [0, n, 0]));
}

#[test]
#[cfg(feature = "launchpad-pro-mk3")]
fn probability_and_mutation_match_483_pitch_sets() {
    // At each Mutation level play one note repeatedly in Drum (C),
    // Scale (C minor, C) and Chromatic (D). Compare the pitches heard
    // on 483, not the order of its hardware random numbers.
    let pitches: [[&[u8]; 3]; 8] = [
        [&[36], &[36], &[38]],
        [&[36, 37], &[34, 36, 38, 39, 41], &[38, 50]],
        [&[35, 36, 37, 38], &[32, 34, 36, 38, 39, 41], &[38, 45, 50]],
        [
            &[35, 36, 37, 38, 39],
            &[31, 32, 34, 36, 38, 39, 41, 43],
            &[31, 38, 43, 50],
        ],
        [
            &[34, 35, 36, 37, 38, 39, 40],
            &[29, 31, 32, 36, 39, 41, 43],
            &[31, 38, 43, 45, 50],
        ],
        [
            &[34, 35, 36, 37, 38, 39, 40, 41],
            &[29, 31, 34, 36, 39, 41, 43, 46],
            &[26, 33, 38, 45, 50],
        ],
        [
            &[33, 34, 35, 36, 37, 38, 39, 40, 41, 42],
            &[24, 29, 31, 32, 34, 36, 38, 39, 41, 43, 48],
            &[26, 31, 33, 38, 43, 45, 50],
        ],
        [
            &[33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43],
            &[24, 26, 27, 29, 31, 32, 34, 36, 38, 39, 41, 43, 44, 46, 48],
            &[26, 31, 33, 38, 40, 43, 45, 50],
        ],
    ];
    let mut p = empty();
    let mut player = Player::NEW;
    p.tracks[2][1] = 2;
    const TRIALS: usize = 32768;
    for (level, kinds) in pitches.iter().enumerate() {
        for (t, &expected) in kinds.iter().enumerate() {
            let code = if t == 2 { 50 } else { 48 };
            let mut heard = [false; 128];
            let mut played = 0usize;
            for _ in 0..TRIALS {
                let n = player.variation(&p, t, code, (level as u8) << 3 | 7);
                heard[n as usize] = true;
                if player.variation(&p, t, code, level as u8) != NONE {
                    played += 1;
                }
            }
            let notes: Vec<_> = (0..128u8).filter(|&n| heard[n as usize]).collect();
            assert_eq!(notes, expected, "kind {t}, mutation {level}");
            // Probability pads are 1/8 through 8/8. This fixed-seed
            // test allows two percentage points of sampling error.
            let expected = TRIALS / 8 * (level + 1);
            assert!(played.abs_diff(expected) < TRIALS / 50, "{level}: {played}");
            if level == 7 {
                assert_eq!(played, TRIALS);
            }
        }
    }
}

#[test]
#[cfg(feature = "launchpad-pro-mk3")]
fn random_direction_stays_in_wrapped_range_and_changes_pattern_on_time() {
    let mut p = empty();
    p.patterns[0] = [30, 1, 4, 3];
    p.patterns[1] = [5, 5, 4, 0];
    p.chains[0] = 1;
    let mut player = Player::NEW;
    player.start(&mut p, false, true);
    player.tick(&mut p, true);
    let mut heard = 0u32;
    for _ in 0..64 {
        for i in 0..5 {
            let step = player.step(0);
            if i == 4 {
                assert_eq!((player.pattern(0), step), (1, 5));
            } else {
                assert_eq!(player.pattern(0), 0);
                assert!(matches!(step, 30 | 31 | 0 | 1));
                heard |= 1 << step;
            }
            for _ in 0..6 {
                player.tick(&mut p, true);
            }
        }
    }
    assert_eq!(heard, 0xc0000003);
}

#[test]
#[cfg(feature = "launchpad-pro-mk3")]
fn ping_pong_queue_and_swing() {
    let mut p = empty();
    p.patterns[0] = [2, 3, 4, 2];
    p.patterns[1] = [7, 9, 4, 1];
    p.swing = 60;
    let mut player = Player::NEW;
    player.start(&mut p, false, false);
    player.chain(&mut p, 0, 0x11, false);
    let changes: Vec<_> = (1..=500)
        .filter_map(|tick| {
            let old = player.step(0);
            player.tick(&mut p, false);
            (old != player.step(0)).then_some((tick, player.step(0)))
        })
        .collect();
    // The pending second pattern takes over at the top turn, with the
    // reverse pattern starting at its high endpoint (483, 0x0802d80a).
    assert_eq!(changes, [(149, 3), (249, 9), (398, 8), (497, 7)]);
    assert_eq!(player.pattern(0), 1);
}

#[test]
#[cfg(feature = "launchpad-pro-mk3")]
fn scene_chain_switches_before_retriggering_the_previous_scene() {
    let mut p = empty();
    let mut player = Player::NEW;
    for t in 0..4 {
        p.patterns[8 * t][1] = 0;
        p.assign((8 * t) as u8, 0, 60, 96, 0, false);
        p.assign((8 * t + 1) as u8, 0, 72, 96, 0, false);
    }
    p.scenes[1] = [0x11; 4];
    player.scene_end = 1;
    player.start(&mut p, false, true);
    player.tick(&mut p, true);
    drain();
    for _ in 0..6 {
        player.tick(&mut p, true);
    }
    let notes: Vec<_> = drain().into_iter().filter(|e| e[0] != 0xf8).collect();
    assert_eq!(player.scene, 1);
    assert_eq!(notes.len(), 8);
    for t in 0..4 {
        assert!(notes.contains(&[t, 60, 0]));
        assert!(notes.contains(&[t, 72, 96]));
    }
}

#[cfg(not(feature = "launchpad-pro-mk3"))]
#[test]
fn fixed_loop_ignores_legacy_arrangement_and_records_across_wrap() {
    let mut p = empty();
    p.chains = [0x11; 4];
    p.patterns.fill([2, 4, 0, 1]);
    let mut player = Player::NEW;
    player.start(&mut p, false, true);
    for tick in 0..=192 {
        player.tick(&mut p, true);
        for t in 0..4 {
            assert_eq!(player.pattern(t), t as u8 * 8);
            assert_eq!(player.step(t), (tick / 6) & 31);
            if tick == 191 {
                let (pattern, step, micro, ..) = player.record_position(&p, t, true);
                assert_eq!((pattern, step, micro), (t as u8 * 8, 0, 0));
            }
        }
    }
}

#[test]
fn overdub_reserves_voices_and_closes_at_the_recording_boundary() {
    let mut p = empty();
    let mut player = Player::NEW;
    let mut rec = record::Recorder::NEW;
    player.start(&mut p, false, true);
    for n in [64, 63, 67, 60] {
        assert!(rec.attack(&p, &player, 0, false, n, n + 10));
    }
    for _ in 0..3 {
        player.tick(&mut p, true);
        assert!(!rec.due(&player));
    }
    for n in [60, 67, 63] {
        assert!(rec.finish(&mut p, n, player.elapsed(), false));
    }
    assert!(p.notes(0, 0).is_empty());
    player.tick(&mut p, true);
    assert!(rec.due(&player));
    assert!(rec.finish(&mut p, NONE, 0, true));
    assert_eq!(
        p.notes(0, 0),
        [
            [32, 0, 75, 73, 3, 7],
            [64, 0, 79, 77, 3, 7],
            [96, 0, 72, 70, 3, 7]
        ]
    );
    for _ in 0..5 {
        player.tick(&mut p, true);
    }
    assert!(rec.finish(&mut p, 64, player.elapsed(), false));
    assert_eq!(p.notes(0, 0)[0], [0, 0, 76, 74, 9, 7]);
    player.stop();
    drain();
}

#[test]
fn overdub_keeps_matching_voices_and_resets_step_fx() {
    let mut p = empty();
    let mut player = Player::NEW;
    let mut rec = record::Recorder::NEW;
    for n in 36..44 {
        assert!(p.assign(0, 0, n, 96, 0, false));
    }
    for e in p.edit(0, 0) {
        e[5] = 12;
    }
    player.start(&mut p, false, true);
    // Voice zero initially looks like a replacement candidate. The next
    // three attacks match existing voices, so the first attack moves.
    for n in [65, 36, 37, 38] {
        assert!(rec.attack(&p, &player, 0, false, n, 66));
        assert!(rec.finish(&mut p, n, player.elapsed(), false));
    }
    assert!(rec.finish(&mut p, NONE, 0, false));
    let notes = p.notes(0, 0);
    assert_eq!(
        notes.iter().map(|e| e[2] - 12).collect::<Vec<_>>(),
        [36, 37, 38, 65, 40, 41, 42, 43]
    );
    assert!(notes.iter().all(|e| e[5] == 7));
    assert!(notes[..4].iter().all(|e| e[3] == 66 && e[4] == 1));
    player.stop();
    drain();
}

#[cfg(not(feature = "launchpad-pro-mk3"))]
#[test]
fn single_project_inline_and_streamed_are_interchangeable() -> Result<()> {
    mount()?;
    let mut save = project::Autosave::NEW;
    let mut p = empty();
    save.open(&mut p)?;
    let free = storage::available()?;
    for i in 0..46u8 {
        assert!(p.assign(0, i / 8, 40 + i, 78, 0, false));
    }
    assert!(save.commit(&p)?);
    assert_eq!(
        storage::available()?,
        free,
        "a 509-byte project needs no separate data sector"
    );
    let mut q = empty();
    first(&mut q)?;
    assert_eq!(q.notes(0, 5), p.notes(0, 5));
    assert!(p.assign(0, 5, 86, 78, 0, true));
    assert!(save.commit(&p)?);
    assert!(
        storage::available()? < free,
        "a 515-byte project streams to a data sector"
    );
    first(&mut q)?;
    assert_eq!(q.notes(0, 5), p.notes(0, 5));
    assert!(p.assign(0, 5, 86, 78, 0, true));
    assert!(save.commit(&p)?);
    assert_eq!(storage::available()?, free);
    first(&mut q)?;
    assert_eq!(q.notes(0, 5), p.notes(0, 5));
    Ok(())
}
#[cfg(not(feature = "launchpad-pro-mk3"))]
#[test]
fn single_project_writes_only_for_changes_and_ignores_old_slots() -> Result<()> {
    mount()?;
    let mut old = empty();
    assert!(old.assign(0, 0, 72, 78, 0, false));
    old.write_file("/seq01", &old.chains)?;
    storage::write_atomic("/.seq-last", &[1])?;
    let mut save = project::Autosave::NEW;
    let mut p = empty();
    let before = crate::ops();
    assert!(save.open(&mut p)?);
    assert!(p.notes(0, 0).is_empty());
    assert!(!save.commit(&p)?);
    assert!(p.assign(0, 0, 62, 54, 0, true));
    assert!(p.assign(0, 0, 62, 54, 0, true));
    assert!(!save.commit(&p)?, "identical after undo");
    assert_eq!(before, crate::ops());
    assert!(!storage::exists("/seq00")?);
    assert!(p.assign(0, 0, 64, 78, 0, false));
    assert!(save.commit(&p)?);
    let after = crate::ops();
    assert!(after > before);
    for _ in 0..10 {
        assert!(!save.commit(&p)?);
    }
    assert!(!save.open(&mut p)?);
    assert_eq!(crate::ops(), after);
    p.chains[0] = 0x02;
    assert!(save.commit(&p)?);
    p.arrangement[3] = 9;
    assert!(save.commit(&p)?);
    let after = crate::ops();
    let mut p = empty();
    let mut save = project::Autosave::NEW;
    save.open(&mut p)?;
    assert_eq!(p.notes(0, 0)[0][2], 76);
    assert_eq!(p.chains, [2, 0, 0, 0]);
    assert_eq!(p.arrangement[3], 9);
    assert!(!save.commit(&p)?);
    assert_eq!(after, crate::ops());
    let mut old = [0; 239];
    assert_eq!(storage::read("/seq01", &mut old)?, old.len());
    assert_eq!(old[235], 84);
    let mut marker = [0];
    storage::read("/.seq-last", &mut marker)?;
    assert_eq!(marker, [1]);
    Ok(())
}

#[cfg(not(feature = "launchpad-pro-mk3"))]
#[test]
fn autosave_keeps_the_next_edit_dirty() -> Result<()> {
    mount()?;
    let mut save = project::Autosave::NEW;
    let mut p = empty();
    save.open(&mut p)?;
    for step in 0..32 {
        for pitch in 36..40 {
            assert!(p.assign(0, step, pitch, 78, 0, false));
        }
    }
    let mut job = project::Transfer::NEW;
    save.transfer(&p, &mut job);
    // On the external chips a second performance can start inside
    // this write. On the F103 it starts after the write returns.
    let mut polled = false;
    let mut edit = || {
        p.bpm = 112;
        p.chains[0] = 0x11;
        polled = true;
    };
    assert!(job.run(&mut edit)?);
    #[cfg(not(feature = "components"))]
    edit();
    assert!(polled);
    save.complete(&job);
    let mut disk = empty();
    first(&mut disk)?;
    assert_eq!((disk.bpm, disk.chains[0]), (120, 0));
    assert_eq!(disk.notes(0, 31), p.notes(0, 31));
    assert!(save.commit(&p)?);
    first(&mut disk)?;
    assert_eq!((disk.bpm, disk.chains[0]), (112, 0x11));
    assert!(!save.commit(&p)?);
    Ok(())
}

#[cfg(not(feature = "launchpad-pro-mk3"))]
#[test]
fn autosave_power_loss_between_inline_and_streamed_data() -> Result<()> {
    #[cfg(feature = "components")]
    use crate::image;
    #[cfg(not(feature = "components"))]
    use crate::snapshot as image;
    fn boot(snapshot: &[u8], cut: usize) -> Result<()> {
        #[cfg(feature = "components")]
        {
            crate::interrupt(snapshot, cut);
            storage::mount()
        }
        #[cfg(not(feature = "components"))]
        {
            crate::boot(snapshot.to_vec(), cut)
        }
    }
    fn file() -> Result<Vec<u8>> {
        let mut bytes = vec![0; 233 + CAPACITY * 6];
        let count = storage::read("/seq00", &mut bytes)?;
        bytes.truncate(count);
        Ok(bytes)
    }
    let mut small = empty();
    small.bpm = 147;
    small.assign(0, 0, 45, 91, 0, false);
    let mut large = empty();
    for i in 0..CAPACITY {
        assert!(large.assign(
            (i / 256) as u8,
            ((i / 8) % 32) as u8,
            36 + (i % 8) as u8,
            107,
            2,
            false
        ));
    }
    for (from, to) in [(&small, &large), (&large, &small)] {
        mount()?;
        let mut save = project::Autosave::NEW;
        save.open(&mut empty())?;
        assert!(save.commit(from)?);
        let before = image();
        let old = file()?;
        // Remount for the reference write so allocation starts in
        // exactly the same place in every interrupted simulation.
        boot(&before, usize::MAX)?;
        assert!(save.commit(to)?);
        let count = crate::ops();
        let new = file()?;
        assert_ne!(old, new);
        assert!(count > 0);
        for cut in 1..=count {
            boot(&before, cut)?;
            let mut save = project::Autosave::NEW;
            save.open(&mut empty())?;
            assert!(save.commit(to).is_err(), "write {cut}/{count}");
            boot(&image(), usize::MAX)?;
            let current = file()?;
            assert!(
                current == old || current == new,
                "torn save at write {cut}/{count}"
            );
            let mut saved = empty();
            let mut retry = project::Autosave::NEW;
            retry.open(&mut saved)?;
            assert!(!retry.commit(&saved)?);
            assert_eq!(retry.commit(to)?, current != new);
            assert_eq!(file()?, new);
        }
    }
    Ok(())
}

#[cfg(feature = "launchpad-pro-mk3")]
#[test]
fn short_project_edits_reuse_real_nor_pages() -> Result<()> {
    mount()?;
    let mut p = empty();
    p.assign(0, 0, 60, 127, 0, false);
    // A one-note version takes 239 bytes plus a DATA header. The
    // first also has a sector tag. Fifteen versions fit in 16 pages.
    for i in 0..16 {
        p.bpm = 100 + i;
        p.save(0)?;
        crate::reboot();
        storage::mount()?;
        let mut saved = empty();
        assert!(saved.load(0)?);
        assert_eq!(saved.bpm, p.bpm);
        assert_eq!(saved.notes(0, 0), p.notes(0, 0));
        let touched = crate::NOR.with_borrow(|n| {
            n.mem[crate::START..crate::END]
                .chunks_exact(4096)
                .filter(|b| &b[16..20] == b"DATA")
                .count()
        });
        assert_eq!(touched, if i < 15 { 1 } else { 2 }, "version {i}");
        let before = crate::ops();
        p.save(0)?;
        assert_eq!(crate::ops(), before);
    }
    Ok(())
}
