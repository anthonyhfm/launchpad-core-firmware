// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

#![allow(dead_code)]
use std::cell::RefCell;
#[cfg(feature = "components")]
#[path = "../components/runtime.rs"]
mod app;
#[cfg(feature = "launchpad-pro-mk3")]
mod naffs;
mod onboarding;
#[path = "../../src/sys/storage/mod.rs"]
mod storage;
#[path = "../../src/sys"]
mod sys {
    pub mod settings;
    #[cfg(feature = "components")]
    pub use crate::app::led;
    pub mod midi;
    pub mod rotation;
}
use sys::settings;
#[path = "../../src/utils/device.rs"]
pub mod device;
#[path = "../../src/utils/palette.rs"]
pub mod palette;
mod utils {
    pub use super::device;
    pub use super::palette;
}
mod driver {
    #[cfg(feature = "components")]
    pub use crate::app::send_midi;
    pub fn set_brightness(_: u8) {}
    pub mod common {
        pub mod usb {
            #[cfg(components_keyboard)]
            pub use crate::app::{keyboard_pad, release_keyboard};
            pub const SYSEX_MAX_LEN: usize = 960;
        }
        pub mod storage {
            pub use crate::ExtFlash;
        }
    }
}
use storage::{Error, Result};
const PRO: bool = cfg!(feature = "launchpad-pro-mk3");
const START: usize = if PRO { 4096 } else { 0x17000 };
const END: usize = if PRO { 0xffe000 } else { 0x20000 };
const BLOCK: usize = if PRO { 4080 } else { 3840 };
const ID: [u8; 3] = [0xc2, 0x20, if PRO { 0x18 } else { 0x14 }];

struct Nor {
    mem: Vec<u8>,
    id: [u8; 3],
    enabled: bool,
    busy: bool,
    log: Vec<(u8, usize, usize)>,
    cut: usize,
    failed: bool,
    ignore_program: bool,
    lose_commit_ack: bool,
}
impl Nor {
    fn new() -> Self {
        let mut mem = vec![0xff; 1 << ID[2]];
        if PRO {
            mem[END..].fill(0xa6);
            onboarding::seed(&mut mem);
        } else {
            mem[..START].fill(0x55);
            mem[END..].fill(0xa6);
        }
        Self {
            mem,
            id: ID,
            enabled: false,
            busy: false,
            log: vec![],
            cut: usize::MAX,
            failed: false,
            ignore_program: false,
            lose_commit_ack: false,
        }
    }
}
thread_local! { static NOR:RefCell<Nor> = RefCell::new(Nor::new()); }
pub struct ExtFlash<'a>(std::marker::PhantomData<&'a ()>);
impl ExtFlash<'_> {
    pub fn transaction(&mut self, cmd: &[u8], data: &[u8], out: &mut [u8]) -> Result<()> {
        NOR.with_borrow_mut(|n| {
            if n.failed {
                return Err(Error::Io);
            }
            let addr = if cmd.len() == 4 {
                u32::from_be_bytes([0, cmd[1], cmd[2], cmd[3]]) as usize
            } else {
                0
            };
            match cmd[0] {
                5 => out[0] = n.busy as u8 | (n.enabled as u8) << 1,
                6 => n.enabled = true,
                0x9f => out.copy_from_slice(&n.id),
                3 => out.copy_from_slice(&n.mem[addr..addr + out.len()]),
                op @ (2 | 0x20) => {
                    assert!(std::mem::take(&mut n.enabled));
                    let len = if op == 2 { data.len() } else { 4096 };
                    assert!(
                        (addr >= START && addr + len <= END)
                            || (PRO
                                && (8..4096).contains(&addr)
                                && addr % 8 == 0
                                && data == [0; 8])
                    );
                    if op == 2 {
                        assert!(len > 0 && addr % 256 + len <= 256);
                        assert!(data.iter().any(|&v| v != 0xff), "empty Page Program");
                        if !PRO && addr % 256 != 0 {
                            // Even the first fragment of a journal record or
                            // packed DATA must follow its confstore marker.
                            let page = addr & !255;
                            assert_eq!(&n.mem[page..page + 8], &[0; 8]);
                            assert_eq!(&n.mem[page + 8..page + 16], b"coreFS01");
                        }
                    } else {
                        assert_eq!(addr % 4096, 0);
                    }
                    n.log.push((op, addr, len));
                    if op == 2 && std::mem::take(&mut n.ignore_program) {
                        return Ok(());
                    }
                    n.failed = n.log.len() == n.cut;
                    let count = if n.failed { len / 2 } else { len };
                    let target = &mut n.mem[addr..addr + count];
                    if op == 2 {
                        for (b, &value) in target.iter_mut().zip(data) {
                            *b &= value;
                        }
                    } else {
                        target.fill(0xff);
                    }
                    if n.failed || (data == b"ROOT" && std::mem::take(&mut n.lose_commit_ack)) {
                        return Err(Error::Io);
                    }
                }
                _ => panic!("unexpected command"),
            }
            Ok(())
        })
    }
}
fn reboot() {
    NOR.with_borrow_mut(|n| {
        n.enabled = false;
        n.failed = false;
    });
    storage::install(ExtFlash(std::marker::PhantomData));
}
fn reset() {
    NOR.with_borrow_mut(|n| *n = Nor::new());
    reboot();
}
fn ops() -> usize {
    NOR.with_borrow(|n| n.log.len())
}
fn image() -> Vec<u8> {
    NOR.with_borrow(|n| n.mem.clone())
}
fn protected(before: &[u8]) {
    NOR.with_borrow(|n| {
        assert!(n.mem[END..] == before[END..]);
        if PRO {
            onboarding::verify(before, &n.mem);
        }
        let stop = if PRO { 8 } else { START };
        assert!(n.mem[..stop] == before[..stop]);
    })
}

#[test]
fn files() -> Result<()> {
    reset();
    let before = image();
    storage::mount()?;
    let keep = if PRO { onboarding::SECTORS.len() } else { 0 };
    assert_eq!(
        storage::capacity()?,
        (((END - START) / 4096 - keep) * BLOCK) as u32
    );
    assert_eq!(storage::usage()?.capacity, storage::capacity()?);
    assert_eq!(storage::usage()?.available, storage::available()?);
    assert_eq!(storage::used()?, BLOCK as u32);
    storage::mkdir("/app")?;
    storage::write_stream("/app/data", |w| {
        for i in 0..50 {
            w.write(&[i; 171])?;
        }
        Ok(())
    })?;
    reboot();
    storage::mount()?;
    storage::read_stream("/app/data", |r| {
        let mut buf = [0; 171];
        for i in 0..50 {
            assert_eq!(r.read(&mut buf)?, 171);
            assert_eq!(buf, [i; 171]);
        }
        assert_eq!(r.read(&mut buf)?, 0);
        Ok(())
    })?;
    let mut entries = vec![];
    storage::list("/app", |entry| {
        assert_eq!(storage::exists("/"), Err(Error::Busy));
        entries.push((entry.name.to_owned(), entry.is_dir, entry.size));
    })?;
    assert_eq!(entries, vec![("data".into(), false, 8550)]);
    assert_eq!(
        storage::read("/app/data", &mut [0; 1]),
        Err(Error::BufferTooSmall)
    );
    storage::write_atomic("/app/data", b"new")?;
    assert_eq!(
        storage::write_stream("/app/data", |w| {
            w.write(b"aborted")?;
            Err(Error::Io)
        }),
        Err(Error::Io)
    );
    let mut b = [0; 3];
    assert_eq!(storage::read("/app/data", &mut b)?, 3);
    assert_eq!(&b, b"new");
    for p in ["a", "/..", "/a/../b", "/a//b", "/.core.tmp", "/a\0b"] {
        assert_eq!(storage::remove(p), Err(Error::InvalidPath));
    }
    storage::remove("/app/data")?;
    storage::remove("/app")?;
    assert!(!storage::exists("/app")?);
    protected(&before);
    Ok(())
}

#[test]
fn unknown_or_corrupt_never_formats() -> Result<()> {
    reset();
    NOR.with_borrow_mut(|n| n.failed = true);
    assert_eq!(storage::mount(), Err(Error::Io));
    assert_eq!(ops(), 0);
    if PRO {
        for addr in [0, 4096 - 8] {
            reset();
            legacy(0xffe100, true);
            NOR.with_borrow_mut(|n| n.mem[addr..addr + 2].fill(0));
            let original = image();
            assert_eq!(storage::mount(), Err(Error::UnknownMedia));
            assert_eq!(ops(), 0);
            assert!(image() == original);
        }
    }
    reset();
    NOR.with_borrow_mut(|n| n.id[2] -= 1);
    assert_eq!(storage::mount(), Err(Error::WrongChip));
    NOR.with_borrow_mut(|n| {
        n.id = ID;
        n.busy = true;
    });
    assert_eq!(storage::mount(), Err(Error::Timeout));
    NOR.with_borrow_mut(|n| {
        n.busy = false;
        n.mem[END - 4096] = 0;
    });
    assert_eq!(storage::mount(), Err(Error::UnknownMedia));
    assert_eq!(ops(), 0);
    reset();
    storage::mount()?;
    storage::write_atomic("/data", b"keep")?;
    let writes = ops();
    NOR.with_borrow_mut(|n| {
        for addr in [START, START + 4096] {
            n.mem[addr + 16..addr + 64].fill(0);
        }
    });
    reboot();
    assert!(storage::mount().is_err());
    assert_eq!(ops(), writes);
    Ok(())
}

fn legacy(addr: usize, extended: bool) {
    NOR.with_borrow_mut(|n| {
        let wire = &mut n.mem[addr..addr + 1169 + extended as usize];
        wire[..6].copy_from_slice(b"COREFW");
        wire[10..17].copy_from_slice(&[3, 1, 2, 1, 2, 4, 1]);
        wire[17..1169].fill(23);
        if extended {
            wire[1169] = 2;
        }
        let mut crc = !0u32;
        for &b in &wire[10..] {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    crc >> 1 ^ 0xedb88320
                } else {
                    crc >> 1
                };
            }
        }
        wire[6..10].copy_from_slice(&(!crc).to_le_bytes());
        if PRO {
            let mut project = vec![0; 0xbff0];
            project[..4].copy_from_slice(b"USER");
            project[4..8].copy_from_slice(&0xbff0u32.to_le_bytes());
            onboarding::file(&mut n.mem, 1, 1, 0, &project, &(1..=13).collect::<Vec<_>>());
            let mut template = [0; 100];
            template[..4].copy_from_slice(&12u32.to_le_bytes());
            template[4] = 1;
            onboarding::file(&mut n.mem, 2, 2, 0, &template, &[14]);
            n.mem[17] = 0x80;
        } else {
            n.mem[START..START + 8].copy_from_slice(&[0xa5, 0x5a, 0x6d, 0xcf, 255, 255, 255, 0x4f]);
        }
    })
}
#[test]
fn ignores_old_settings_and_loads_only_corefs() -> Result<()> {
    for &addr in if PRO {
        &[0xffe100, 0xffe000][..]
    } else {
        &[0xfe000][..]
    } {
        for ext in [false, true] {
            if ext && !cfg!(feature = "pad-trigger-threshold") {
                continue;
            }
            reset();
            legacy(addr, ext);
            let before = image();
            settings::load();
            assert!(!storage::exists("/.migrated")?);
            assert_eq!(storage::usage()?.generation, 1);
            assert!(!storage::exists("/settings")? && !storage::exists("/palettes")?);
            assert_eq!(storage::used()?, BLOCK as u32);
            if PRO {
                NOR.with_borrow(|n| assert_eq!(n.mem[8..24], [0; 16]));
            }
            let writes = ops();
            settings::save();
            assert_eq!(writes, ops());
            reboot();
            settings::load();
            let s = settings::get();
            assert_eq!(
                [
                    s.brightness,
                    s.velocity_enabled,
                    s.velocity_curve,
                    s.aftertouch_mode,
                    s.aftertouch_curve,
                    s.palette,
                    s.mirror_enabled
                ],
                [7, 0, 1, 0, 0, 0, 0]
            );
            #[cfg(feature = "pad-trigger-threshold")]
            assert_eq!(s.pad_trigger_level, 0);
            assert_eq!(
                s.custom_palette,
                [palette::PALETTE_NOVATION.into_channels(); 3]
            );
            settings::update(|s| {
                s.brightness = 6;
                s.custom_palette = [[[23; 128]; 3]; 3];
            });
            settings::save();
            storage::edit_inline(|cat| cat.set_inline("/palettes/1.bin", Some(&[0; 390])))?;
            reboot();
            settings::load();
            assert_eq!(settings::get().brightness, 6);
            assert_eq!(
                settings::get().custom_palette[1],
                palette::PALETTE_NOVATION.into_channels()
            );
            assert_eq!(settings::get().custom_palette[0][0][0], 23);
            protected(&before);
        }
    }
    reset();
    let addr = if PRO { 0xffe100 } else { 0xfe000 };
    legacy(addr, false);
    NOR.with_borrow_mut(|n| n.mem[addr + 10] ^= 1);
    settings::load();
    assert_eq!(settings::get().brightness, 7);
    assert!(!storage::exists("/palettes")? && !storage::exists("/settings")?);
    settings::update(|s| s.brightness = 2);
    settings::save();
    assert!(storage::exists("/settings/system.bin")?);
    settings::update(|s| s.brightness = 7);
    settings::save();
    assert!(!storage::exists("/settings/system.bin")?);
    Ok(())
}

#[cfg(feature = "launchpad-pro-mk3")]
#[test]
fn midi_settings_are_global_and_independent_of_system_settings() -> Result<()> {
    use settings::MidiSettings;
    const PATH: &str = "/settings/midi.bin";
    reset();
    settings::load();
    assert_eq!(settings::get().midi, MidiSettings::DEFAULT);
    assert!(!storage::exists(PATH)?);
    for mode in 0..16 {
        let midi = MidiSettings {
            receive_clock: mode & 1 != 0,
            transmit_clock: mode & 2 != 0,
            thru: mode & 4 != 0,
            unquantized: mode & 8 != 0,
        };
        settings::update(|s| {
            s.midi = midi;
            s.brightness = 3;
        });
        settings::save();
        reboot();
        settings::load();
        assert_eq!(settings::get().midi, midi);
        assert_eq!(storage::exists(PATH)?, mode != 3);
    }
    for flags in [0x80, 0] {
        let mut bytes = [6, 1, flags, 0, 0, 0, 0];
        if flags == 0x80 {
            let crc = storage::crc32(&bytes[..3]);
            bytes[3..].copy_from_slice(&crc.to_le_bytes());
        }
        storage::edit_inline(|cat| cat.set_inline(PATH, Some(&bytes)))?;
        reboot();
        settings::load();
        assert_eq!(settings::get().midi, MidiSettings::DEFAULT);
        assert_eq!(settings::get().brightness, 3);
    }
    Ok(())
}

#[test]
fn old_marker_is_ignored_and_preserved() -> Result<()> {
    reset();
    settings::load();
    storage::edit_inline(|cat| cat.set_inline("/.migrated", Some(b"invalid")))?;
    let writes = ops();
    reboot();
    settings::load();
    assert_eq!(ops(), writes);
    settings::update(|s| s.brightness = 4);
    settings::save();
    reboot();
    settings::load();
    assert_eq!(settings::get().brightness, 4);
    let mut marker = [0; 7];
    storage::read("/.migrated", &mut marker)?;
    assert_eq!(&marker, b"invalid");
    Ok(())
}

#[test]
fn full_and_wear() -> Result<()> {
    reset();
    storage::mount()?;
    for i in 0..40 {
        storage::write_atomic("/large", &[i; 900])?;
    }
    let sectors = NOR.with_borrow(|n| {
        n.log
            .iter()
            .filter(|e| e.0 == 2 && e.1 >= START && e.1 % 4096 == 0)
            .map(|e| e.1)
            .collect::<std::collections::BTreeSet<_>>()
    });
    if PRO {
        assert!(erase_log().is_empty());
        // Four versions of 900 bytes fit per block. All 40 catalog
        // updates share the block used at format time.
        assert_eq!(sectors.len(), 11);
    } else {
        assert_eq!(sectors.len(), 9);
        assert!(erase_log().len() <= 4);
    }
    assert_eq!(
        storage::write_stream("/large", |w| loop {
            w.write(&[1; 4096])?;
        }),
        Err(Error::NoSpace)
    );
    reboot();
    storage::mount()?;
    let mut buf = [0; 900];
    storage::read("/large", &mut buf)?;
    assert_eq!(buf, [39; 900]);
    assert!(storage::available()? > 0);
    Ok(())
}

fn interrupt(before: &[u8], cut: usize) {
    NOR.with_borrow_mut(|n| {
        n.mem.copy_from_slice(before);
        n.log.clear();
        n.cut = cut;
    });
    reboot();
}
#[test]
fn reset_during_format_never_imports_old_settings() -> Result<()> {
    reset();
    legacy(if PRO { 0xffe000 } else { 0xfe000 }, false);
    let initial = image();
    settings::load();
    assert!(!storage::exists("/.migrated")?);
    let count = ops();
    for cut in 1..=count {
        interrupt(&initial, cut);
        settings::load();
        assert_eq!(ops(), cut);
        reboot();
        settings::load();
        protected(&initial);
        assert_eq!(settings::get().brightness, 7);
        assert_eq!(
            settings::get().custom_palette,
            [palette::PALETTE_NOVATION.into_channels(); 3]
        );
        match storage::exists("/.migrated") {
            Ok(false) => assert!(!storage::exists("/palettes")?),
            Err(Error::NotMounted) => assert_eq!(ops(), cut),
            other => panic!("format cut {cut}: {other:?}"),
        }
    }
    Ok(())
}

#[test]
fn atomic_reset() -> Result<()> {
    reset();
    storage::mount()?;
    let old = [0x37; 1000];
    let new = [0x69; 1000];
    storage::write_atomic("/test", &old)?;
    let before = image();
    let start = ops();
    storage::write_atomic("/test", &new)?;
    for cut in 1..=ops() - start {
        interrupt(&before, cut);
        storage::mount()?;
        assert!(storage::write_atomic("/test", &new).is_err());
        reboot();
        storage::mount()?;
        let mut buf = [0; 1000];
        assert_eq!(storage::read("/test", &mut buf)?, 1000);
        assert!(buf == old || buf == new);
        storage::write_atomic("/test", b"retry")?;
        assert_eq!(storage::read("/test", &mut buf)?, 5);
        assert_eq!(&buf[..5], b"retry");
        protected(&before);
    }
    Ok(())
}

#[test]
#[ignore]
fn fill_fixture() -> Result<()> {
    let path = std::env::var("NOR_IMAGE").unwrap();
    reset();
    NOR.with_borrow_mut(|n| n.mem = std::fs::read(&path).unwrap());
    storage::mount()?;
    assert!(!storage::exists("/.migrated")?);
    let blocks = storage::available()? as usize / BLOCK;
    let count = if std::env::var("FILL").unwrap() == "partial" {
        blocks / 2
    } else {
        blocks
    };
    storage::write_stream("/fixture", |w| {
        for i in 0..count {
            w.write(&[(i % 251) as u8; BLOCK - 16])?;
        }
        Ok(())
    })?;
    if count == blocks {
        // Force a catalog rollover to include the last spare sector in
        // the stock firmware's cleanup, even with journaled catalogs.
        for value in 0..8 {
            storage::write_atomic("/rollover", &[value; 512])?;
        }
        storage::remove("/rollover")?;
        assert_eq!(storage::available()?, 0);
    }
    println!("allocated {} / {}", storage::used()?, storage::capacity()?);
    std::fs::write(path, image()).unwrap();
    Ok(())
}

#[test]
fn repeated_settings_and_interrupted_save() -> Result<()> {
    reset();
    settings::load();
    settings::update(|s| {
        s.custom_palette = [[[19; 128]; 3]; 3];
        s.velocity_curve = 2;
    });
    settings::save();
    assert!(storage::exists("/palettes/2.bin")?);
    let unchanged = ops();
    settings::update(|s| s.brightness = 3);
    settings::update(|s| s.brightness = 7);
    settings::save();
    assert_eq!(ops(), unchanged);
    for value in 1..=64 {
        settings::update(|s| s.custom_palette[2][1].fill(value));
        settings::save();
        reboot();
        settings::load();
        assert_eq!(settings::get().custom_palette[2][1], [value; 128]);
    }
    let snapshot = image();
    let start = ops();
    let generation = storage::usage()?.generation;
    let edit = || {
        settings::update(|s| s.custom_palette[2][1].fill(42));
        settings::save();
    };
    edit();
    assert_eq!(storage::usage()?.generation, generation + 1);
    assert!(ops() > start);
    for cut in 1..=ops() - start {
        interrupt(&snapshot, cut);
        settings::load();
        edit();
        reboot();
        settings::load();
        let s = settings::get();
        assert_eq!(s.velocity_curve, 2);
        assert_eq!(s.custom_palette[0], [[19; 128]; 3]);
        assert!(s.custom_palette[2][1] == [42; 128] || s.custom_palette[2][1] == [64; 128]);
        protected(&snapshot);
    }
    Ok(())
}

#[test]
fn old_littlefs_and_damaged_catalog_are_read_only() -> Result<()> {
    reset();
    NOR.with_borrow_mut(|n| {
        let header = &mut n.mem[END - 4096..][..32];
        header[..8].fill(0);
        if PRO {
            header[..2].copy_from_slice(&0x7fffu16.to_le_bytes());
        }
        header[8..16].copy_from_slice(b"CoreLFS1");
    });
    let old = image();
    assert_eq!(storage::mount(), Err(Error::UnknownMedia));
    assert_eq!(ops(), 0);
    assert!(old == image());

    reset();
    storage::mount()?;
    storage::write_atomic("/keep", b"data")?;
    let count = ops();
    NOR.with_borrow_mut(|n| n.mem[START + 48] ^= 1);
    reboot();
    assert_eq!(storage::mount(), Err(Error::Corrupt));
    assert_eq!(ops(), count);
    Ok(())
}

#[test]
fn directories_and_catalog_limit() -> Result<()> {
    reset();
    storage::mount()?;
    storage::mkdir("/ä")?;
    storage::mkdir("/ä/sub")?;
    storage::write_atomic("/ä/sub/empty", &[])?;
    assert_eq!(storage::mkdir("/ä"), Err(Error::AlreadyExists));
    assert_eq!(storage::remove("/ä"), Err(Error::NotEmpty));
    assert_eq!(storage::write_atomic("/ä", b"x"), Err(Error::IsDirectory));
    assert_eq!(storage::mkdir("/ä/sub/empty/b"), Err(Error::NotDirectory));
    assert_eq!(storage::read("/ä/sub/empty", &mut []), Ok(0));
    let mut names = Vec::new();
    storage::list("/", |e| names.push((e.name.to_owned(), e.is_dir)))?;
    assert_eq!(names, vec![("ä".into(), true)]);
    let mut count = 0;
    for i in 0..1000 {
        match storage::mkdir(&format!("/dir{i}")) {
            Ok(()) => count += 1,
            Err(Error::NoSpace) => break,
            result => panic!("{result:?}"),
        }
    }
    assert!(count > 0 && count < 1000);
    reboot();
    storage::mount()?;
    assert!(storage::exists("/ä/sub/empty")?);
    storage::remove("/dir0")?;
    storage::mkdir("/new")?;
    Ok(())
}

#[test]
fn corrupt_stream_and_broken_link() -> Result<()> {
    reset();
    storage::mount()?;
    storage::write_atomic("/s", &[7; 5000])?;
    let first = NOR.with_borrow(|n| {
        n.mem[START..END]
            .chunks_exact(4096)
            .position(|b| &b[16..20] == b"DATA")
            .unwrap()
            * 4096
            + START
    });
    NOR.with_borrow_mut(|n| n.mem[first + 32] ^= 1);
    let writes = ops();
    assert_eq!(
        storage::read_stream("/s", |r| {
            assert_eq!(r.read(&mut [0; 5000]), Err(Error::Corrupt));
            assert_eq!(r.read(&mut [0; 1]), Err(Error::Corrupt));
            Ok(())
        }),
        Err(Error::Corrupt)
    );
    NOR.with_borrow_mut(|n| n.mem[first + 24] ^= 1);
    reboot();
    assert_eq!(storage::mount(), Err(Error::Corrupt));
    assert_eq!(ops(), writes);
    Ok(())
}

#[test]
fn full_volume_keeps_one_working_sector() -> Result<()> {
    reset();
    storage::mount()?;
    let free = storage::available()? as usize / BLOCK;
    storage::write_stream("/full", |w| {
        for _ in 0..free {
            w.write(&[0x5a; BLOCK - 16])?;
        }
        Ok(())
    })?;
    assert_eq!(storage::available()?, 0);
    assert_eq!(
        storage::write_stream("/full", |w| {
            assert_eq!(w.write(&[1]), Err(Error::NoSpace));
            Ok(())
        }),
        Err(Error::NoSpace)
    );
    storage::write_atomic("/small", b"ok")?;
    reboot();
    storage::mount()?;
    storage::read_stream("/full", |r| {
        let mut buf = [0; BLOCK - 16];
        for _ in 0..free {
            assert_eq!(r.read(&mut buf)?, buf.len());
            assert!(buf.iter().all(|&b| b == 0x5a));
        }
        Ok(())
    })?;
    storage::remove("/full")?;
    assert_eq!(storage::available()? as usize, free * BLOCK);
    Ok(())
}

#[test]
fn palette_template_only_replaces_empty_slots() {
    let mut s = settings::Settings::empty();
    for blank in [0, 0xff] {
        s.custom_palette[0] = [[blank; 128]; 3];
        for i in 0..384 {
            s.custom_palette[0].as_flattened_mut()[i] = 23;
            assert!(!s.fill_palette_template(0));
            assert_eq!(s.custom_palette[0].as_flattened()[i], 23);
            s.custom_palette[0].as_flattened_mut()[i] = blank;
        }
        assert!(s.fill_palette_template(0));
        assert_eq!(
            s.custom_palette[0],
            palette::PALETTE_NOVATION.into_channels()
        );
    }
    s.custom_palette[0] = [[23; 128]; 3];
    assert!(!s.fill_palette_template(0));
}

#[test]
fn settings_and_palette_are_one_commit() -> Result<()> {
    reset();
    settings::load();
    let before = image();
    let start = ops();
    let generation = storage::usage()?.generation;
    let edit = || {
        settings::update(|s| {
            s.brightness = 2;
            s.custom_palette[1] = [[9; 128]; 3];
        });
        settings::save();
    };
    edit();
    assert_eq!(storage::usage()?.generation, generation + 1);
    assert!(!NOR.with_borrow(|n| n.log[start..].iter().any(|e| e.0 == 0x20)));
    let writes = ops() - start;
    for cut in 1..=writes {
        interrupt(&before, cut);
        settings::load();
        edit();
        reboot();
        settings::load();
        let s = settings::get();
        assert!(
            (s.brightness == 7 && s.custom_palette[1] == palette::PALETTE_NOVATION.into_channels())
                || (s.brightness == 2 && s.custom_palette[1] == [[9; 128]; 3])
        );
    }
    Ok(())
}

#[test]
fn settings_survive_a_full_user_catalog() -> Result<()> {
    reset();
    settings::load();
    let before = ops();
    for path in [
        "/.migrated",
        "/settings",
        "/settings/system.bin",
        "/palettes/1.bin",
    ] {
        assert_eq!(storage::write_atomic(path, b"x"), Err(Error::InvalidPath));
        assert_eq!(storage::remove(path), Err(Error::InvalidPath));
        assert_eq!(storage::mkdir(path), Err(Error::InvalidPath));
        assert_eq!(
            storage::write_stream(path, |_| panic!()),
            Err(Error::InvalidPath)
        );
    }
    assert_eq!(ops(), before);
    storage::mkdir("/settings2")?;
    for i in 0..500 {
        match storage::mkdir(&format!("/settings2/{i}")) {
            Ok(()) => (),
            Err(Error::NoSpace) => break,
            other => panic!("{other:?}"),
        }
    }
    settings::update(|s| {
        s.brightness = 3;
        s.velocity_enabled = 1;
        s.aftertouch_mode = 1;
        s.custom_palette = [[[12; 128]; 3]; 3];
    });
    settings::save();
    reboot();
    settings::load();
    assert_eq!(settings::get().custom_palette, [[[12; 128]; 3]; 3]);
    assert_eq!(settings::get().brightness, 3);
    assert_eq!(settings::get().velocity_enabled, 1);
    assert_eq!(settings::get().aftertouch_mode, 1);
    assert!(storage::exists("/settings2/0")?);
    Ok(())
}

#[test]
fn silent_program_failure_and_lost_commit_ack() -> Result<()> {
    reset();
    storage::mount()?;
    storage::write_atomic("/a", b"before")?;
    NOR.with_borrow_mut(|n| n.ignore_program = true);
    assert_eq!(storage::write_atomic("/a", b"lost"), Err(Error::Io));
    let mut buf = [0; 6];
    storage::read("/a", &mut buf)?;
    assert_eq!(&buf, b"before");
    NOR.with_borrow_mut(|n| n.lose_commit_ack = true);
    assert_eq!(storage::write_atomic("/a", b"commit"), Err(Error::Io));
    let count = ops();
    assert_eq!(
        storage::write_atomic("/a", b"retry"),
        Err(Error::NotMounted)
    );
    assert_eq!(ops(), count);
    storage::mount()?;
    storage::read("/a", &mut buf)?;
    assert_eq!(&buf, b"commit");
    storage::write_atomic("/a", b"retry")?;
    reboot();
    storage::mount()?;
    assert_eq!(storage::read("/a", &mut buf)?, 5);
    assert_eq!(&buf[..5], b"retry");
    Ok(())
}

#[test]
fn upload_power_loss_and_management() -> Result<()> {
    let path = "/apps/atomic.capp";
    let write = |data: &[u8]| -> Result<()> {
        let mut tx = storage::Upload::begin(path, data.len() as u32)?;
        assert!(matches!(storage::Upload::begin(path, 1), Err(Error::Busy)));
        assert_eq!(storage::mkdir("/other"), Err(Error::Busy));
        for part in data.chunks(448) {
            tx.push(part)?;
        }
        tx.commit(storage::crc32(data), |_, r| {
            let mut out = vec![0; data.len()];
            r.exact(&mut out)?;
            assert_eq!(out, data);
            Ok(())
        })
    };
    reset();
    storage::mount()?;
    let old = [23; 401];
    let new = [73; 4103];
    write(&old)?;
    let before = image();
    let generation = storage::usage()?.generation;
    let start = ops();
    let plan = storage::preflight(path, new.len() as u32)?;
    assert_eq!(plan.blocks, 2);
    assert!(plan.replacing);
    assert_eq!(ops(), start);
    write(&new)?;
    assert!(matches!(
        storage::page("/apps", generation, 0, |_, _| true),
        Err(Error::Stale)
    ));
    for cut in 1..=ops() - start {
        interrupt(&before, cut);
        storage::mount()?;
        assert!(write(&new).is_err());
        reboot();
        storage::mount()?;
        let mut out = [0; 401];
        assert_eq!(storage::read(path, &mut out)?, old.len());
        assert_eq!(out, old);
    }
    Ok(())
}

#[test]
fn settings_save_deferred_while_upload_is_open() -> Result<()> {
    reset();
    settings::load();
    let tx = storage::Upload::begin("/apps/atomic.capp", 50)?;
    let start = ops();
    settings::update(|s| s.brightness = 3);
    settings::save();
    assert_eq!(ops(), start);
    drop(tx);
    settings::retry_deferred();
    reboot();
    settings::load();
    assert_eq!(settings::get().brightness, 3);
    assert!(!storage::exists("/apps")?);
    Ok(())
}

#[path = "../sequencer/engine.rs"]
mod sequencer;

mod wear;
fn erase_log() -> Vec<usize> {
    NOR.with_borrow(|n| {
        n.log
            .iter()
            .filter(|e| e.0 == 0x20)
            .map(|e| (e.1 - START) / 4096)
            .collect()
    })
}

fn disk_root(block: usize) -> usize {
    START + block * 4096 + 16
}
fn restore(mem: &[u8], cut: usize) -> Result<()> {
    interrupt(mem, cut);
    storage::mount()
}

fn cut_after(commands: usize) {
    NOR.with_borrow_mut(|n| n.cut = n.log.len().saturating_add(commands));
}

#[test]
fn blank_check_covers_the_entire_physical_sector() -> Result<()> {
    reset();
    storage::mount()?;
    assert!(erase_log().is_empty());
    NOR.with_borrow_mut(|n| n.mem[START + 8191] = 0);
    storage::write_stream("/a", |w| w.write(b"only the last byte was dirty"))?;
    assert_eq!(erase_log(), [1]);
    assert_eq!(image()[START + 8191], 0xff);
    storage::write_atomic("/b", b"short")?;
    assert_eq!(erase_log(), [1]);
    Ok(())
}

#[test]
fn journal_on_fully_previously_programmed_media() -> Result<()> {
    reset();
    settings::load();
    settings::update(|s| s.custom_palette = [[[22; 128]; 3]; 3]);
    settings::save();
    // Force a real erase even on the first visit to every free sector.
    // The catalog already occupies a marked block and keeps its tail.
    NOR.with_borrow_mut(|n| {
        for sector in n.mem[START..END].chunks_exact_mut(4096) {
            if sector.iter().all(|&b| b == 0xff) {
                sector[4095] = 42;
            }
        }
        n.log.clear();
    });
    reboot();
    settings::load();
    let version = storage::usage()?.generation;
    for i in 0..1000 {
        settings::update(|s| s.brightness = (i % 7) as u8);
        settings::save();
    }
    let log = erase_log();
    assert_eq!(storage::usage()?.generation, version + 1000);
    let sectors = log.iter().collect::<std::collections::BTreeSet<_>>();
    println!(
        "1000 updates with all sectors used, {} erases across {} sectors",
        log.len(),
        sectors.len()
    );
    assert!((1..=16).contains(&log.len()));
    assert_eq!(sectors.len(), log.len().min((END - START) / 4096));
    reboot();
    settings::load();
    assert_eq!(settings::get().custom_palette, [[[22; 128]; 3]; 3]);
    assert_eq!(settings::get().brightness, (999 % 7) as u8);
    Ok(())
}

#[test]
fn erased_payload_is_verified_without_programming_ff() -> Result<()> {
    reset();
    storage::mount()?;
    // The controller above rejects every all-FF Page Program. Check
    // partial pages and the final one after a cold mount as well.
    let bytes = vec![0xff; BLOCK - 16];
    storage::write_atomic("/empty", &bytes)?;
    reboot();
    storage::mount()?;
    let mut buffer = vec![0; bytes.len()];
    assert_eq!(storage::read("/empty", &mut buffer)?, bytes.len());
    assert_eq!(buffer, bytes);
    let unchanged = ops();
    storage::write_atomic("/empty", &bytes)?;
    assert_eq!(ops(), unchanged);
    Ok(())
}

#[test]
fn page_aligned_append_recovers_after_a_torn_tag_or_lost_root_ack() -> Result<()> {
    reset();
    storage::mount()?;
    // The base and one short entry occupy 240 logical bytes. On X
    // and Mini this puts the next ROOT on a fresh confstore page.
    let old = [0x11; 199];
    let new = [0x22; 199];
    storage::write_atomic("/a", &old)?;
    let before = image();
    let start = ops();
    let generation = storage::usage()?.generation;
    storage::write_atomic("/a", &new)?;
    let count = ops() - start;
    assert_eq!(count, if PRO { 2 } else { 3 });
    let mut buffer = [0; 199];
    for cut in 1..=count {
        restore(&before, cut)?;
        assert_eq!(storage::write_atomic("/a", &new), Err(Error::Io));
        reboot();
        storage::mount()?;
        storage::read("/a", &mut buffer)?;
        assert_eq!(buffer, old);
        storage::write_atomic("/a", &new)?;
        reboot();
        storage::mount()?;
        storage::read("/a", &mut buffer)?;
        assert_eq!(buffer, new);
    }

    restore(&before, usize::MAX)?;
    NOR.with_borrow_mut(|n| n.lose_commit_ack = true);
    assert_eq!(storage::write_atomic("/a", &new), Err(Error::Io));
    assert_eq!(storage::used(), Err(Error::NotMounted));
    let issued = ops();
    storage::mount()?;
    assert_eq!(storage::usage()?.generation, generation + 1);
    storage::write_atomic("/a", &new)?;
    assert_eq!(ops(), issued);
    storage::read("/a", &mut buffer)?;
    assert_eq!(buffer, new);
    Ok(())
}
