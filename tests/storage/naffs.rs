// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

use super::*;
use onboarding::{FIRST, SECTORS, file};

#[test]
fn invalid_directory_cannot_retire_even_the_first_project() {
    let bad: &[fn(&mut [u8])] = &[
        |m| m[FIRST..FIRST + 8].fill(0),
        |m| m[FIRST + 8..FIRST + 16].fill(255),
        |m| m[FIRST + 2] = 1, // partial USB sector
        |m| m[FIRST + 10] = 31,
        |m| m[FIRST + 18] = 2,
        |m| m[FIRST..FIRST + 2].copy_from_slice(&0x4000u16.to_le_bytes()),
        |m| m[123 * 4096..][..2].copy_from_slice(&0x4ffeu16.to_le_bytes()),
        |m| m[123 * 4096..][..2].copy_from_slice(&0x407bu16.to_le_bytes()),
        |m| m[123 * 4096..][..2].copy_from_slice(&0x7fffu16.to_le_bytes()),
        |m| m[91 * 4096..][..2].copy_from_slice(&0x405eu16.to_le_bytes()),
        |m| m[91 * 4096..][..2].fill(255),
        |m| file(m, 511, 0x90, 2, &[0; 512], &[88]),
        |m| file(m, 511, 0x71, 0x1234, b"duplicate", &[88]),
        |m| m[FIRST + 24..FIRST + 26].copy_from_slice(&0x400eu16.to_le_bytes()),
        |m| m[4095] = 0, // torn last directory slot
        |m| m[8..4096].fill(255),
    ];
    for (i, corrupt) in bad.iter().enumerate() {
        reset();
        legacy(0xffe100, true);
        NOR.with_borrow_mut(|n| corrupt(&mut n.mem));
        assert_eq!(storage::mount(), Err(Error::UnknownMedia), "case {i}");
        settings::load();
        settings::save();
        assert_eq!(ops(), 0, "case {i}");
        assert_eq!(storage::capacity(), Err(Error::NotMounted));
    }
}

#[test]
fn unknown_versions_and_optional_switch() -> Result<()> {
    for flag in [None, Some(0), Some(1)] {
        reset();
        legacy(0xffe100, true);
        NOR.with_borrow_mut(|n| {
            let m = &mut n.mem;
            m[4096 + 2] = b'?'; // unknown project type
            m[14 * 4096 + 6] = 2; // unknown template version
            file(m, 511, 0x90, 0x102, &[42; 5000], &[15, 16]);
            if let Some(value) = flag {
                m[93 * 4096 + 2] = value;
            } else {
                m[FIRST + 16..FIRST + 24].fill(0);
            }
        });
        let before = image();
        storage::mount()?;
        storage::write_atomic("/test", &[5; 600])?;
        reboot();
        storage::mount()?;
        assert_eq!(
            storage::capacity()?,
            (4093 - 21 - u32::from(flag.is_some())) * 4080
        );
        protected(&before);
        NOR.with_borrow(|n| assert!(n.mem[..17 * 4096] == before[..17 * 4096]));
    }
    Ok(())
}

#[test]
fn fragmented_drive_at_both_ends_survives_full_disk_rollovers() -> Result<()> {
    reset();
    NOR.with_borrow_mut(|n| {
        let m = &mut n.mem;
        file(m, 500, 0x90, 2, &[42; 8192], &[1, 4093, 91]);
        m[4097] = 0x8f; // second valid link state
    });
    let before = image();
    storage::mount()?;
    assert_eq!(storage::used()?, 4080);
    assert_eq!(storage::available()?, (4093 - 6 - 2) * 4080);
    let count = storage::available()? / 4080;
    storage::write_stream("/full", |w| {
        for _ in 0..count {
            w.write(&[42; BLOCK - 16])?;
        }
        Ok(())
    })?;
    for i in 0..24 {
        storage::write_atomic("/inline", &[i; 512])?;
    }
    reboot();
    storage::mount()?;
    assert_eq!(storage::available()?, 0);
    let usage = storage::usage()?;
    assert_eq!(
        usage.capacity,
        usage.allocated.iter().sum::<u32>() + usage.reserved
    );
    assert_eq!(
        storage::write_atomic("/more", &[1; 600]),
        Err(Error::NoSpace)
    );
    NOR.with_borrow(|n| {
        let keep = [1, 4093, 91, 92, 93, 94];
        assert_eq!(n.mem[..4096], before[..4096]);
        assert!(n.mem[END..] == before[END..]);
        assert!(
            n.log
                .iter()
                .all(|&(_, addr, _)| !keep.contains(&(addr / 4096)))
        );
        for sector in keep {
            let start = sector * 4096;
            assert!(n.mem[start..start + 4096] == before[start..start + 4096]);
        }
    });
    Ok(())
}

#[test]
fn remount_rechecks_directory_and_accepts_empty_legacy_directory_only_with_root() -> Result<()> {
    reset();
    storage::mount()?;
    storage::write_atomic("/keep", b"existing")?;
    let writes = ops();
    let before = image();
    for change in [
        |m: &mut [u8]| m[FIRST..FIRST + 8].fill(0),
        |m: &mut [u8]| m[FIRST + 24..FIRST + 26].copy_from_slice(&0x4001u16.to_le_bytes()),
        |m: &mut [u8]| file(m, 1, 2, 1, &[0; 0x58], &[45]),
    ] {
        NOR.with_borrow_mut(|n| {
            n.mem.copy_from_slice(&before);
            change(&mut n.mem);
        });
        reboot();
        assert_eq!(storage::mount(), Err(Error::UnknownMedia));
        assert_eq!(ops(), writes);
    }
    NOR.with_borrow_mut(|n| {
        n.mem[8..4096].fill(0);
        for sector in SECTORS {
            n.mem[sector * 4096..][..4096].fill(255);
        }
    });
    reboot();
    storage::mount()?;
    assert!(storage::exists("/keep")?);
    assert_eq!(storage::capacity()?, 4093 * 4080);
    assert_eq!(ops(), writes);
    Ok(())
}

#[test]
fn no_space_for_working_sector_leaves_directory_intact() {
    reset();
    NOR.with_borrow_mut(|n| {
        let sectors: Vec<_> = (1..=4092).filter(|n| !SECTORS.contains(n)).collect();
        file(
            &mut n.mem,
            1,
            0x71,
            0,
            &vec![0; sectors.len() * 4094],
            &sectors,
        );
        file(&mut n.mem, 2, 2, 0, &[0; 0x58], &[4093]);
    });
    assert_eq!(storage::mount(), Err(Error::NoSpace));
    assert_eq!(ops(), 0);
}

#[test]
fn disk_catalog_cannot_claim_a_protected_data_sector() -> Result<()> {
    reset();
    storage::mount()?;
    storage::write_atomic("/keep", &[42; 600])?;
    NOR.with_borrow_mut(|n| {
        // Make an external slot reference the live DATA block. Remove the tag
        // to exercise the catalog's own independent block ownership check.
        let m = &mut n.mem;
        let off = 2 * 4096;
        m[off + 8..off + 16].fill(0);
        m[8..16].copy_from_slice(&[2, 0x40, 0xfe, 0x0f, 0, 0, 0, 0x77]);
    });
    let count = ops();
    reboot();
    assert_eq!(storage::mount(), Err(Error::Corrupt));
    assert_eq!(ops(), count);
    Ok(())
}

#[test]
fn full_directory_preserves_unknown_keys_and_retires_the_last_slot() -> Result<()> {
    reset();
    NOR.with_borrow_mut(|n| {
        for slot in 1..511 {
            if !(500..504).contains(&slot) {
                file(&mut n.mem, slot, 0x71, slot as u16, &[42], &[slot + 1000]);
            }
        }
        file(&mut n.mem, 511, 2, 7, &[0; 0x58], &[4093]);
    });
    let before = image();
    storage::mount()?;
    assert_eq!(storage::capacity()?, (4093 - 512) * 4080);
    reboot();
    storage::mount()?;
    NOR.with_borrow(|n| {
        assert_eq!(before[..4088], n.mem[..4088]);
        assert_eq!(n.mem[4088..4096], [0; 8]);
        assert!(n.mem[1000 * 4096..] == before[1000 * 4096..]);
        assert_eq!(n.log[0], (2, 4088, 8));
    });
    Ok(())
}
