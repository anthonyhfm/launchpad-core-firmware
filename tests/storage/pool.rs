// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

//! The same logical volume with different physical placements of the drive.
use super::*;

const PAYLOAD: usize = BLOCK - 16;
const SONG: &str = "/data/kit/song";
const APP: &str = "/apps/kit.capp";

fn load(keep: &[usize]) -> Vec<u8> {
    reset();
    NOR.with_borrow_mut(|n| {
        n.mem[START..END].fill(0xff);
        onboarding::seed_at(&mut n.mem, keep);
    });
    image()
}

// Independent of the driver's bitmap. A write followed by a restore is a failure too.
fn untouched(before: &[u8], keep: &[usize]) {
    NOR.with_borrow(|n| {
        let mut protected = [false; 4096];
        for sector in keep.iter().copied().chain([0, 4094, 4095]) {
            protected[sector] = true;
            let at = sector * 4096;
            assert!(
                before[at..at + 4096] == n.mem[at..at + 4096],
                "sector {sector}"
            );
        }
        for &(_, addr, _) in &n.log {
            assert!(!protected[addr / 4096], "SPI mutation at {addr:#x}");
        }
    });
}

fn usage(app: usize, data: usize) -> Result<()> {
    let u = storage::usage()?;
    let allocated = |bytes: usize| (bytes.div_ceil(PAYLOAD) * BLOCK) as u32;
    assert_eq!(u.capacity, 2046 * BLOCK as u32);
    assert_eq!(u.capacity, storage::capacity()?);
    assert_eq!(u.reserved, BLOCK as u32);
    assert_eq!(u.logical[..2], [app as u32, data as u32]);
    assert_eq!(u.allocated[..2], [allocated(app), allocated(data)]);
    assert_eq!(u.allocated.iter().sum::<u32>(), storage::used()?);
    assert_eq!(u.available, storage::available()?);
    assert_eq!(u.capacity, u.available + u.reserved + storage::used()?);
    Ok(())
}

#[test]
fn one_volume_regardless_of_drive_placement() -> Result<()> {
    // All usable sectors except the current catalog and its rollover spare.
    let bytes: Vec<_> = (0..2044 * PAYLOAD)
        .map(|i| (i ^ (i >> 8) ^ (i >> 16)) as u8)
        .collect();
    for keep in [
        (2047..=4093).collect::<Vec<_>>(), // single contiguous pool
        (1..=4093).step_by(2).collect(),   // no two free sectors adjacent
        (0..2047).map(|i| 1 + (i * 733) % 4093).collect(), // unordered chain
    ] {
        let before = load(&keep);
        storage::mount()?;
        usage(0, 0)?;
        storage::mkdir("/data")?;
        storage::mkdir("/data/kit")?;
        let size = bytes.len() as u32;
        let plan = storage::preflight(SONG, size)?;
        assert_eq!((plan.blocks, plan.spare), (2044, 0));
        assert!(matches!(
            storage::preflight(SONG, size + 1),
            Err(Error::NoSpace)
        ));
        upload_file(SONG, &bytes)?;
        assert_eq!(storage::available()?, 0);
        reboot();
        storage::mount()?;
        usage(0, bytes.len())?;
        let start = ops();
        let (generation, meta, crc) = storage::stat(SONG)?;
        assert_eq!((meta.size, crc), (size, storage::crc32(&bytes)));
        check_file(SONG, &bytes)?;
        let mut cursor = storage::ReadCursor::default();
        // Sequential reads straddle sector boundaries. Then seek directly to
        // exact multiples of both the coreFS and NAFFS payload lengths.
        for (i, chunk) in bytes.chunks(512).enumerate() {
            let mut out = [0; 512];
            let got = cursor.read(SONG, generation, (i * 512) as u32, &mut out)?;
            assert_eq!(&out[..got], chunk, "512-byte chunk {i}");
        }
        for pos in [
            size - 7,
            0,
            4063,
            4064,
            4065,
            127 * 512,
            2047 * 512,
            4064 * 1024 - 31,
            size,
        ] {
            let mut out = [0; 98];
            let got = cursor.read(SONG, generation, pos, &mut out)?;
            let rest = &bytes[pos as usize..];
            assert_eq!(got, rest.len().min(out.len()));
            assert_eq!(out[..got], rest[..got]);
        }
        storage::write_atomic(SONG, &bytes)?;
        assert_eq!(ops(), start);
        assert!(matches!(storage::preflight(APP, 1), Err(Error::NoSpace)));
        assert_eq!(storage::remove("/data/kit"), Err(Error::NotEmpty));
        storage::remove(SONG)?;
        assert_eq!(
            cursor.read(SONG, generation, 0, &mut [0]),
            Err(Error::Stale)
        );
        usage(0, 0)?;

        // Give seven blocks to /apps and all remaining space to /data.
        // Deleting just the app must let another directory use all seven.
        let (app, rest) = bytes.split_at(7 * PAYLOAD);
        upload_file(APP, app)?;
        storage::write_stream(SONG, |w| {
            rest.chunks(5003).try_for_each(|part| w.write(part))
        })?;
        usage(app.len(), rest.len())?;
        assert_eq!(storage::available()?, 0);
        let mut root = vec![];
        storage::list("/", |e| root.push(e.name.to_owned()))?;
        root.sort();
        assert_eq!(root, ["apps", "data"]);
        check_file(APP, app)?;
        storage::remove(APP)?;
        assert_eq!(storage::available()?, (7 * BLOCK) as u32);
        upload_file("/data/other", app)?;
        reboot();
        storage::mount()?;
        usage(0, bytes.len())?;
        check_file("/data/other", app)?;
        check_file(SONG, rest)?;
        assert!(!storage::exists(APP)?);
        untouched(&before, &keep);
    }
    Ok(())
}

#[test]
fn mixed_operations_with_only_isolated_sectors() -> Result<()> {
    let keep: Vec<_> = (1..=4093).step_by(2).collect();
    let before = load(&keep);
    stress::run()?;
    untouched(&before, &keep);
    Ok(())
}

#[test]
fn replacing_a_file_across_gaps_is_atomic_when_space_is_tight() -> Result<()> {
    // Room for a catalog and a spare plus exactly two three-block versions.
    let keep: Vec<_> = (1..=4093).filter(|n| n % 500 != 0).collect();
    let original = load(&keep);
    storage::mount()?;
    let old = vec![0x25; PAYLOAD * 3];
    let new = vec![0xb7; PAYLOAD * 3];
    upload_file("/data/clip", &old)?;
    let free = 3 * BLOCK as u32;
    assert_eq!(storage::available()?, free);
    // The failed attempt programs the three remaining blocks before it
    // runs out of space. The next valid replacement has to erase them.
    assert_eq!(
        storage::write_stream("/data/clip", |w| {
            w.write(&new)?;
            w.write(&[1])
        }),
        Err(Error::NoSpace)
    );
    reboot();
    storage::mount()?;
    check_file("/data/clip", &old)?;
    assert_eq!(storage::available()?, free);
    untouched(&original, &keep);
    let snapshot = image();
    let start = ops();
    upload_file("/data/clip", &new)?;
    let writes = ops() - start;
    assert_eq!(erase_log().len(), 3);
    check_file("/data/clip", &new)?;
    untouched(&original, &keep);
    for cut in 1..=writes {
        restore(&snapshot, cut)?;
        assert_eq!(upload_file("/data/clip", &new), Err(Error::Io), "cut {cut}");
        reboot();
        storage::mount()?;
        check_file("/data/clip", &old)?;
        assert_eq!(storage::available()?, free);
        upload_file("/data/clip", &new)?;
        reboot();
        storage::mount()?;
        check_file("/data/clip", &new)?;
        assert_eq!(storage::available()?, free);
        untouched(&original, &keep);
    }
    println!("Verified {writes} interruption points including erase and catalog commit");
    Ok(())
}

#[test]
fn catalog_limit_and_reuse_are_independent_of_physical_gaps() -> Result<()> {
    let isolated: Vec<_> = (1..=4093).step_by(2).collect();
    let mut counts = Vec::new();
    for keep in [&onboarding::SECTORS[..], &isolated] {
        let before = load(keep);
        storage::mount()?;
        storage::mkdir("/data")?;
        let initial = storage::usage()?;
        let data = [13; 1024];
        let name = |i| format!("/data/{i:04}.bin");
        let entry_size = (7 + name(0).len()) as u32;
        let count = initial.catalog_free / entry_size;
        for i in 0..count {
            upload_file(&name(i), &data)?;
        }
        let used = storage::usage()?;
        assert_eq!(used.catalog_free, initial.catalog_free % entry_size);
        assert_eq!(used.available, initial.available - count * BLOCK as u32);
        assert!(used.available > BLOCK as u32);
        let start = ops();
        assert_eq!(upload_file(&name(count), &data), Err(Error::NoSpace));
        assert_eq!(ops(), start);
        reboot();
        storage::mount()?;
        let mut names = vec![];
        storage::list("/data", |e| names.push(e.name.to_owned()))?;
        assert_eq!(names.len(), count as usize);
        assert!(!storage::exists(&name(count))?);
        storage::remove(&name(0))?;
        upload_file(&name(count), &data)?;
        check_file(&name(count), &data)?;
        assert_eq!(storage::usage()?.catalog_free, used.catalog_free);
        untouched(&before, keep);
        println!(
            "{count} files of 1024 bytes, {} bytes still available",
            used.available
        );
        counts.push(count);
    }
    assert_eq!(counts[0], counts[1]);
    Ok(())
}
