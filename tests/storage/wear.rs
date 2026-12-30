// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

use super::*;

#[cfg(feature = "launchpad-pro-mk3")]
#[path = "pool.rs"]
mod pool;
#[path = "stress.rs"]
mod stress;

pub(super) fn measure(name: &str, run: impl FnOnce() -> Result<()>) -> Result<()> {
    let count = ops();
    let start = erase_log().len();
    let generation = storage::usage()?.generation;
    run()?;
    let log = erase_log();
    let erased = &log[start..];
    let mut pages = std::collections::BTreeMap::new();
    for &page in erased {
        *pages.entry(page).or_insert(0) += 1;
    }
    println!(
        "{name} commits={} programs={} erases={} pages={} max={}",
        storage::usage()?.generation - generation,
        ops() - count - erased.len(),
        erased.len(),
        pages.len(),
        pages.values().max().copied().unwrap_or(0)
    );
    Ok(())
}

#[test]
fn workload() -> Result<()> {
    for size in [1, 251, 900] {
        reset();
        settings::load();
        let change = |i| storage::write_atomic("/test", &vec![i; size]);
        let start = erase_log().len();
        measure(&format!("{size}B"), || (1..=128).try_for_each(change))?;
        if size == 900 {
            // Two versions fit per internal block, four per NOR sector.
            // Include catalog rollovers in the erase count.
            let max_erases = match BLOCK {
                2048 => 128,
                3840 => 32,
                _ => 0, // Pro MK3 is still using erased sectors.
            };
            assert!(erase_log().len() - start <= max_erases);
        }
        let before = (ops(), storage::usage()?.generation);
        measure(&format!("{size}B identical"), || {
            (0..32).try_for_each(|_| change(128))
        })?;
        assert_eq!((ops(), storage::usage()?.generation), before);
        reboot();
        storage::mount()?;
        let mut buf = vec![0; size];
        assert_eq!(storage::read("/test", &mut buf)?, size);
        assert!(buf.iter().all(|&b| b == 128));
    }
    reset();
    settings::load();
    settings::update(|s| s.custom_palette = [[[22; 128]; 3]; 3]);
    settings::save();
    #[cfg(any(feature = "launchpad-pro", feature = "launchpad-mk2"))]
    settings::flush_requested();
    measure("brightness with palettes", || {
        for i in 0..128 {
            settings::update(|s| s.brightness = i % 7);
            settings::save();
            #[cfg(any(feature = "launchpad-pro", feature = "launchpad-mk2"))]
            settings::flush_requested();
        }
        Ok(())
    })?;
    reset();
    settings::load();
    let len = if cfg!(feature = "launchpad-pro-mk3") {
        49385
    } else {
        2 * (BLOCK - 16) + 10
    };
    let mut bytes = vec![5; len];
    let stream = |data: &[u8]| {
        storage::write_stream("/song", |w| {
            for part in data.chunks(193) {
                w.write(part)?;
            }
            Ok(())
        })
    };
    stream(&bytes)?;
    measure("song same", || stream(&bytes))?;
    bytes[1] += 1;
    measure("song header edit", || stream(&bytes))?;
    bytes[len - 1] += 1;
    measure("song last edit", || stream(&bytes))?;
    reboot();
    storage::mount()?;
    let mut buf = vec![0; len];
    assert_eq!(storage::read("/song", &mut buf)?, len);
    assert_eq!(buf, bytes);
    Ok(())
}

fn upload_file(path: &str, data: &[u8]) -> Result<()> {
    let mut tx = storage::Upload::begin(path, data.len() as u32)?;
    for part in data.chunks(448) {
        tx.push(part)?;
    }
    tx.commit(storage::crc32(data), |_, r| {
        let mut got = vec![0; data.len()];
        r.exact(&mut got)?;
        assert_eq!(got, data);
        Ok(())
    })
}

fn check_file(path: &str, data: &[u8]) -> Result<()> {
    let mut got = vec![0; data.len() + 1];
    let len = storage::read(path, &mut got)?;
    assert_eq!(len, data.len());
    assert_eq!(&got[..len], data);
    Ok(())
}

#[test]
fn unchanged_means_no_mutation_for_every_writer() -> Result<()> {
    let path = "/data/sample";
    let p = BLOCK - 16;
    for size in [0, 1, 31, 251, 512, 513, p - 1, p, p + 1, 2 * p + 7] {
        reset();
        storage::mount()?;
        storage::mkdir("/data")?;
        let data: Vec<_> = (0..size).map(|i| (i % 239) as u8).collect();
        storage::write_atomic(path, &data)?;
        reboot();
        storage::mount()?;
        let before = (ops(), storage::usage()?.generation);
        storage::write_atomic(path, &data)?;
        let mut polls = 0;
        storage::write_stream_with(
            path,
            &mut || {
                polls += 1;
                assert_eq!(storage::used(), Err(Error::Busy));
            },
            |w| {
                for part in data.chunks(73) {
                    w.write(part)?;
                }
                Ok(())
            },
        )?;
        if size > 512 {
            assert!(polls >= size / 128);
        }
        upload_file(path, &data)?;
        let mut tx = storage::Upload::begin(path, size as u32)?;
        for part in data.chunks(444) {
            tx.push(part)?;
        }
        assert_eq!(
            tx.commit(storage::crc32(&data), |_, _| Err(Error::Incompatible)),
            Err(Error::Incompatible)
        );
        assert_eq!(
            (ops(), storage::usage()?.generation),
            before,
            "{size} bytes"
        );
        check_file(path, &data)?;
        upload_file(path, &[])?;
        reboot();
        storage::mount()?;
        check_file(path, &[])?;
    }
    Ok(())
}

#[test]
fn deferred_stream_replays_once_and_can_shrink_or_grow() -> Result<()> {
    let p = BLOCK - 16;
    let original: Vec<_> = (0..2 * p + 41).map(|i| (i % 253) as u8).collect();
    for at in [0, 7, p - 1, p, p + 1, 2 * p, original.len() - 1] {
        reset();
        storage::mount()?;
        storage::write_atomic("/a", &original)?;
        let mut data = original.clone();
        data[at] ^= 0x80;
        let mut calls = 0;
        storage::write_stream("/a", |w| {
            calls += 1;
            for part in data.chunks(127) {
                w.write(part)?;
            }
            Ok(())
        })?;
        assert_eq!(calls, 1);
        reboot();
        storage::mount()?;
        check_file("/a", &data)?;
        for len in [2 * p, 2 * p + 1, p - 1, 499, original.len(), 0] {
            storage::write_stream("/a", |w| w.write(&data[..len]))?;
            reboot();
            storage::mount()?;
            check_file("/a", &data[..len])?;
        }
    }
    Ok(())
}

#[test]
fn matching_upload_prefix_is_not_written_on_cancel_or_bad_checksum() -> Result<()> {
    let path = "/apps/test.capp";
    let mut data = vec![7; BLOCK + 11];
    reset();
    storage::mount()?;
    upload_file(path, &data)?;
    reboot();
    storage::mount()?;
    let before = (ops(), storage::usage()?.generation);
    // Include a valid, complete re-upload of an odd-sized executable.
    // On Pro and MK2 this takes the raw contiguous extent path.
    upload_file(path, &data)?;
    assert_eq!((ops(), storage::usage()?.generation), before);
    {
        let mut tx = storage::Upload::begin(path, data.len() as u32)?;
        tx.push(&data[..448])?;
    }
    let mut tx = storage::Upload::begin(path, data.len() as u32)?;
    for chunk in data.chunks(448) {
        tx.push(chunk)?;
    }
    assert_eq!(
        tx.commit(!storage::crc32(&data), |_, _| panic!()),
        Err(Error::Corrupt)
    );
    assert_eq!((ops(), storage::usage()?.generation), before);
    data[BLOCK + 9] = 4;
    upload_file(path, &data)?;
    reboot();
    storage::mount()?;
    check_file(path, &data)
}

#[test]
fn a_change_in_the_first_block_can_share_the_verified_tail() -> Result<()> {
    reset();
    storage::mount()?;
    let payload = BLOCK - 16;
    let mut data = vec![5; payload * 2 + 3];
    storage::write_atomic("/song", &data)?;
    let left = storage::available()? as usize / BLOCK;
    storage::write_stream("/full", |w| {
        for _ in 1..left {
            w.write(&vec![8; payload])?;
        }
        Ok(())
    })?;
    assert_eq!(storage::available()?, BLOCK as u32);
    data[3] = 9;
    storage::write_atomic("/song", &data)?;
    reboot();
    storage::mount()?;
    check_file("/song", &data)?;
    let mut changed = data.clone();
    changed[payload + 3] = 9;
    assert_eq!(
        storage::write_atomic("/song", &changed),
        Err(Error::NoSpace)
    );
    reboot();
    storage::mount()?;
    check_file("/song", &data)?;
    assert_eq!(storage::available()?, BLOCK as u32);
    Ok(())
}

#[test]
fn rotation_across_resets() -> Result<()> {
    reset();
    storage::mount()?;
    let mut hot = std::collections::BTreeMap::new();
    for i in 0..192 {
        reboot();
        storage::mount()?;
        let before = erase_log().len();
        storage::write_atomic("/a", &[i; 900])?;
        for &addr in &erase_log()[before..] {
            *hot.entry(addr).or_insert(0) += 1;
        }
    }
    println!("physical erases after repeated cold boots {hot:?}");
    if BLOCK == 4080 {
        assert!(hot.is_empty());
    } else {
        let pages = if BLOCK == 2048 { 16 } else { 9 };
        assert!(hot.values().max().is_some_and(|&n| n <= 30));
        for page in (0..pages).step_by(if pages == 16 { 2 } else { 1 }) {
            assert!(hot.contains_key(&page), "missing {page}");
        }
    }
    reboot();
    storage::mount()?;
    check_file("/a", &[191; 900])?;
    Ok(())
}

#[test]
fn old_root_is_read_without_writes_and_retired_on_first_change() -> Result<()> {
    reset();
    storage::mount()?;
    let mut disk = image();
    let base = disk_root(0);
    // Construct an actual v1 catalog independently of today's writer.
    // Generation 2, one 3-byte inline file named /a, 28 bytes total.
    let len = 28;
    disk[base + 8..base + 12].copy_from_slice(&(!2u32).to_le_bytes());
    disk[base + 12..base + 16].copy_from_slice(&(len as u32).to_le_bytes());
    disk[base + 16..base + len].copy_from_slice(b"\x03\0\0\0\xff\xff\x02/aold");
    let crc = storage::crc32(&disk[base + 8..base + len]);
    disk[base + 4..base + 8].copy_from_slice(&crc.to_le_bytes());
    restore(&disk, usize::MAX)?;
    assert_eq!(storage::usage()?.generation, 2);
    check_file("/a", b"old")?;
    storage::write_atomic("/a", b"old")?;
    assert_eq!(ops(), 0);
    storage::write_atomic("/b", b"new")?;
    let changed = image();
    assert_eq!(&changed[base..base + len], &disk[base..base + len]);
    let new = disk_root(1);
    assert_eq!(&changed[new..new + 4], b"ROOT");
    assert_eq!(
        u16::from_le_bytes(changed[new + 14..new + 16].try_into().unwrap()),
        16
    );
    reboot();
    storage::mount()?;
    check_file("/a", b"old")?;
    check_file("/b", b"new")?;
    Ok(())
}

#[test]
fn every_interrupted_append_preserves_old_data_and_allows_retry() -> Result<()> {
    reset();
    storage::mount()?;
    storage::write_atomic("/a", b"first")?;
    let before = image();
    let start = ops();
    storage::write_atomic("/a", &[42; 251])?;
    assert!(erase_log().is_empty());
    let committed = image();
    let writes = ops() - start;
    assert!(writes >= 2);
    assert_eq!(storage::usage()?.generation, 3);
    for cut in 1..=writes {
        restore(&before, cut)?;
        assert_eq!(storage::write_atomic("/a", &[42; 251]), Err(Error::Io));
        reboot();
        storage::mount()?;
        check_file("/a", b"first")?;
        assert_eq!(storage::usage()?.generation, 2);
        storage::write_atomic("/a", b"retry")?;
        reboot();
        storage::mount()?;
        check_file("/a", b"retry")?;
    }
    // A fully signed but damaged entry must never silently rewind.
    let mut bad = committed;
    let base = disk_root(0);
    let pos = bad[base + 16..base + 80]
        .windows(4)
        .rposition(|w| w == b"ROOT")
        .unwrap();
    bad[base + 16 + pos + 4] ^= 1;
    assert_eq!(restore(&bad, usize::MAX), Err(Error::Corrupt));
    assert_eq!(ops(), 0);
    Ok(())
}

#[test]
fn interruption_while_replaying_and_sharing_existing_blocks() -> Result<()> {
    reset();
    storage::mount()?;
    let payload = BLOCK - 16;
    let old = vec![1; payload * 2 + 9];
    let mut new = old.clone();
    new[payload + 75] = 9;
    storage::write_atomic("/song", &old)?;
    let before = image();
    let start = ops();
    storage::write_atomic("/song", &new)?;
    let writes = ops() - start;
    reboot();
    storage::mount()?;
    check_file("/song", &new)?;
    for cut in 1..=writes {
        restore(&before, cut)?;
        assert_eq!(
            storage::write_atomic("/song", &new),
            Err(Error::Io),
            "cut {cut}/{writes}"
        );
        reboot();
        storage::mount()?;
        check_file("/song", &old)?;
    }
    Ok(())
}

fn save_brightness(i: usize) {
    settings::update(|s| s.brightness = (i % 7) as u8);
    settings::save();
    #[cfg(any(feature = "launchpad-pro", feature = "launchpad-mk2"))]
    settings::flush_requested();
}

#[test]
fn sustained_changes() -> Result<()> {
    reset();
    settings::load();
    settings::update(|s| s.custom_palette = [[[22; 128]; 3]; 3]);
    for i in 0..1000 {
        save_brightness(i);
    }
    let before = erase_log().len();
    let version = storage::usage()?.generation;
    measure("1000 brightness changes after 1000 warmup", || {
        for i in 1000..2000 {
            save_brightness(i);
        }
        Ok(())
    })?;
    assert_eq!(storage::usage()?.generation, version + 1000);
    let erases = erase_log().len() - before;
    reboot();
    settings::load();
    assert_eq!(settings::get().brightness, (1999 % 7) as u8);
    assert_eq!(settings::get().custom_palette, [[[22; 128]; 3]; 3]);
    reset();
    settings::load();
    let mut song = [42; 251];
    let mut edit = |i: usize| {
        song[7] = i as u8;
        storage::write_atomic("/test", &song)
    };
    (0..1000).try_for_each(&mut edit)?;
    let start = erase_log().len();
    measure("1000 one-byte edits of 251B after 1000 warmup", || {
        (1000..2000).try_for_each(&mut edit)
    })?;
    let small = erase_log().len() - start;
    reboot();
    storage::mount()?;
    check_file("/test", &song)?;
    // Limits count physical erases, including both halves of a full
    // internal catalog. The Pro MK3 is still on its first rotation.
    assert!(
        erases
            <= if BLOCK == 2048 {
                100
            } else if BLOCK == 3840 {
                18
            } else {
                0
            }
    );
    assert!(
        small
            <= if BLOCK == 2048 {
                25
            } else if BLOCK == 3840 {
                12
            } else {
                0
            }
    );
    Ok(())
}

#[test]
fn cancelled_uploads_rotate_without_a_catalog_commit() -> Result<()> {
    for path in ["/apps/a.capp", "/data/file"] {
        reset();
        storage::mount()?;
        let version = storage::usage()?.generation;
        for i in 0..81 {
            let mut tx = storage::Upload::begin(path, 450)?;
            tx.push(&[i; 448])?;
        }
        let mut pages = std::collections::BTreeMap::new();
        for page in erase_log() {
            *pages.entry(page).or_insert(0) += 1;
        }
        if BLOCK == 4080 {
            assert!(pages.is_empty());
        } else {
            assert!(pages.len() >= 7);
            assert!(pages.values().all(|&n| n <= 12));
        }
        reboot();
        storage::mount()?;
        assert_eq!(storage::usage()?.generation, version);
        assert!(!storage::exists(path)?);
    }
    Ok(())
}

#[test]
fn tiny_range_changes_preserve_neighbours_across_resets_and_torn_writes() -> Result<()> {
    reset();
    storage::mount()?;
    storage::write_atomic("/first", &[0; 333])?;
    storage::write_atomic("/next", b"unrelated file")?;
    let before = image();
    let start = ops();
    let mut changed = [0; 333];
    changed[3] = 9;
    storage::write_atomic("/first", &changed)?;
    let count = ops() - start;
    assert!((1..=10).contains(&count));
    reboot();
    storage::mount()?;
    check_file("/first", &changed)?;
    check_file("/next", b"unrelated file")?;
    for cut in 1..=count {
        restore(&before, cut)?;
        assert!(storage::write_atomic("/first", &changed).is_err());
        reboot();
        storage::mount()?;
        check_file("/first", &[0; 333])?;
        check_file("/next", b"unrelated file")?;
    }
    Ok(())
}

#[test]
fn packed_data_can_be_abandoned_retried_and_replaced() -> Result<()> {
    reset();
    storage::mount()?;
    let old = [27; 901];
    let new = [42; 999];
    storage::write_atomic("/test", &old)?;
    let free = storage::available()?;
    let before = image();
    let start = ops();
    storage::write_atomic("/test", &new)?;
    let count = ops() - start;
    assert!(count > 0 && erase_log().is_empty());
    assert_eq!(storage::available()?, free);
    reboot();
    storage::mount()?;
    check_file("/test", &new)?;
    for cut in 1..=count {
        restore(&before, cut)?;
        assert_eq!(storage::write_atomic("/test", &new), Err(Error::Io));
        reboot();
        storage::mount()?;
        check_file("/test", &old)?;
        let retry = [77; 975];
        storage::write_atomic("/test", &retry)?;
        reboot();
        storage::mount()?;
        check_file("/test", &retry)?;
        assert_eq!(storage::available()?, free);
    }
    Ok(())
}

#[test]
fn empty_seeks_and_identical_saves_preserve_the_read_cursor() -> Result<()> {
    reset();
    storage::mount()?;
    let path = "/track";
    let mut bytes = vec![44; BLOCK + 48];
    bytes[BLOCK - 16..].fill(19);
    storage::write_atomic(path, &bytes)?;
    let generation = storage::usage()?.generation;
    let start = ops();
    let mut cursor = storage::ReadCursor::default();
    let mut buf = vec![0; BLOCK - 21];
    assert_eq!(cursor.read(path, generation, 0, &mut buf)?, buf.len());
    storage::write_atomic(path, &bytes)?;
    assert_eq!(cursor.read(path, generation, 37, &mut [])?, 0);
    assert_eq!(
        cursor.read(path, generation, bytes.len() as u32 + 1, &mut []),
        Err(Error::Bounds)
    );
    let mut tail = [0; 69];
    assert_eq!(
        cursor.read(path, generation, buf.len() as u32, &mut tail)?,
        tail.len()
    );
    assert_eq!(tail, bytes[buf.len()..]);
    assert_eq!(ops(), start);
    bytes[0] += 1;
    storage::write_atomic(path, &bytes)?;
    assert_eq!(cursor.read(path, generation, 0, &mut []), Err(Error::Stale));
    Ok(())
}

#[test]
fn mixed_writers_and_seeks_follow_the_committed_record() -> Result<()> {
    reset();
    storage::mount()?;
    storage::mkdir("/data")?;
    let path = "/data/track";
    for i in 0..96 {
        let n = [
            515, 704, 1001, 541, 515, 515, 902, 1700, 900, 4096, 1007, 1008, 1009, 383, 10, 520,
        ][i % 16];
        let data = vec![i as u8; n];
        if i % 2 == 0 {
            storage::write_atomic(path, &data)?;
        } else {
            upload_file(path, &data)?;
        }
        reboot();
        storage::mount()?;
        let (version, stat, checksum) = storage::stat(path)?;
        assert_eq!(checksum, storage::crc32(&data));
        assert_eq!(stat.size as usize, n);
        let mut cursor = storage::ReadCursor::default();
        for pos in [n - 7, 0, 4, 8, n - 1] {
            let mut out = [0; 4];
            let got = cursor.read(path, version, pos as u32, &mut out)?;
            assert_eq!(got, 4.min(n - pos));
            assert_eq!(out[..got], data[pos..pos + got]);
        }
        check_file(path, &data)?;
        let start = ops();
        upload_file(path, &data)?;
        storage::write_atomic(path, &data)?;
        assert_eq!(ops(), start);
    }
    Ok(())
}

#[test]
fn rollover_can_recycle_a_stale_root_after_any_interruption() -> Result<()> {
    reset();
    storage::mount()?;
    // Fill the active catalog exactly far enough that one more full
    // change must start a fresh log. Seed its destination with an old
    // root and a dirty tail so even a virgin NOR needs a real erase.
    let last = if BLOCK == 2048 { 3 } else { 7 };
    for i in 1..=last {
        storage::write_atomic("/test", &[i; 512])?;
    }
    let mut before = image();
    let prefix = if BLOCK == 2048 { 0 } else { 16 };
    let start = disk_root(0) - prefix;
    let next = disk_root(1) - prefix;
    before.copy_within(start..start + prefix + 16, next);
    before[next + BLOCK - 1] = 0;
    restore(&before, usize::MAX)?;
    let generation = storage::usage()?.generation;
    assert_eq!(ops(), 0);
    storage::write_atomic("/test", &[30; 512])?;
    let count = ops();
    assert_eq!(erase_log().len(), if BLOCK == 2048 { 2 } else { 1 });
    reboot();
    storage::mount()?;
    check_file("/test", &[30; 512])?;
    for cut in 1..=count {
        restore(&before, cut)?;
        assert_eq!(storage::write_atomic("/test", &[30; 512]), Err(Error::Io));
        reboot();
        storage::mount()?;
        assert_eq!(storage::usage()?.generation, generation);
        check_file("/test", &[last; 512])?;
        storage::write_atomic("/test", &[80; 512])?;
        reboot();
        storage::mount()?;
        assert_eq!(storage::usage()?.generation, generation + 1);
        check_file("/test", &[80; 512])?;
    }
    Ok(())
}

#[test]
fn unchanged_small_stream_stays_put_until_an_inline_edit_can_free_it() -> Result<()> {
    reset();
    storage::mount()?;
    // A previous stream took a block, but its next version would fit
    // inline. Keep the final spare block available for catalog rotation.
    let path = "/small";
    storage::write_stream(path, |w| w.write(&[37; 251]))?;
    let free = storage::available()? as usize / BLOCK;
    let piece = vec![14; BLOCK - 16];
    storage::write_stream("/full", |w| {
        for _ in 0..free {
            w.write(&piece)?;
        }
        Ok(())
    })?;
    reboot();
    storage::mount()?;
    assert_eq!(storage::available()?, 0);
    let unchanged = (ops(), storage::usage()?.generation);
    storage::write_atomic(path, &[37; 251])?;
    assert_eq!((ops(), storage::usage()?.generation), unchanged);
    assert_eq!(storage::available()?, 0);
    storage::write_atomic(path, &[48; 251])?;
    reboot();
    storage::mount()?;
    assert_eq!(storage::available()?, BLOCK as u32);
    check_file(path, &[48; 251])?;
    storage::read_stream("/full", |r| {
        let mut buf = vec![0; piece.len()];
        for _ in 0..free {
            r.exact(&mut buf)?;
            assert_eq!(buf, piece);
        }
        Ok(())
    })
}

#[test]
fn updates_to_linked_files_leave_following_catalog_rows_in_place() -> Result<()> {
    reset();
    storage::mount()?;
    storage::mkdir("/data")?;
    let path = "/data/track";
    storage::write_atomic(path, &[21; 600])?;
    storage::write_atomic("/data/keep", &[42; 251])?;
    let list = || {
        let mut names = Vec::new();
        storage::list("/data", |entry| names.push(entry.name.to_owned()))?;
        Ok::<_, Error>(names)
    };
    let initial = list()?;
    assert_eq!(initial, ["track", "keep"]);
    for i in 0..16 {
        let n = 648 + i as usize;
        let data = vec![i; n];
        if i % 2 == 0 {
            storage::write_atomic(path, &data)?;
        } else {
            upload_file(path, &data)?;
        }
        reboot();
        storage::mount()?;
        check_file(path, &data)?;
        check_file("/data/keep", &[42; 251])?;
        assert_eq!(list()?, initial);
    }
    Ok(())
}

#[test]
fn directory_views_agree_across_upload_and_local_writes() -> Result<()> {
    reset();
    storage::mount()?;
    storage::mkdir("/data")?;
    storage::mkdir("/data/sub")?;
    storage::write_atomic("/data/sub/hidden", b"nested")?;
    storage::write_atomic("/data/one", b"a")?;
    upload_file("/data/two", &[42; 900])?;
    let generation = storage::usage()?.generation;
    let before = ops();
    let mut entries = Vec::new();
    storage::list("/data", |e| {
        entries.push((e.name.to_owned(), e.is_dir, e.size));
    })?;
    assert_eq!(
        entries,
        [
            ("sub".into(), true, 0),
            ("one".into(), false, 1),
            ("two".into(), false, 900)
        ]
    );
    let mut page = Vec::new();
    assert_eq!(
        storage::page("/data", generation, 1, |name, item| {
            page.push((name.to_vec(), item.size));
            false
        })?,
        generation
    );
    assert_eq!(page, [(b"one".to_vec(), 1)]);
    let mut files = Vec::new();
    storage::visit_files("/data", |name, reader| {
        let mut byte = [0];
        reader.exact(&mut byte).unwrap();
        files.push((name.to_vec(), byte[0]));
        true
    })?;
    assert_eq!(files, [(b"one".to_vec(), b'a'), (b"two".to_vec(), 42)]);
    storage::write_atomic("/data/two", &[42; 900])?;
    assert_eq!(ops(), before);
    assert_eq!(storage::usage()?.generation, generation);
    storage::remove("/data/one")?;
    assert_eq!(
        storage::page("/data", generation, 2, |_, _| panic!()),
        Err(Error::Stale)
    );
    Ok(())
}
