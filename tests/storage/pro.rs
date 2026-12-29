// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

#![allow(dead_code)]
use std::cell::RefCell;
#[path = "../../src/sys/storage/mod.rs"]
mod storage;
#[path = "../../src/sys"]
mod sys {
    pub mod settings;
}
use sys::settings;
#[path = "../../src/utils/palette.rs"]
pub mod palette;
mod utils {
    pub use super::palette;
}
mod driver {
    pub fn set_brightness(_: u8) {}
    #[cfg(feature = "launchpad-mk2")]
    pub use launchpad_pro as launchpad_mk2;
    pub mod launchpad_pro {
        pub mod flash {
            pub use crate::{END, Flash, PAGE, START};
        }
    }
}
use storage::{Error, Result};

pub const PAGE: u32 = 1024;
pub const START: u32 = if cfg!(feature = "launchpad-pro") {
    0x0801_bc00
} else {
    0x0801_c000
};
pub const END: u32 = START + CAP as u32;
const LEGACY: usize = (0x0801_e000 - START) as usize;
const CAP: usize = 16 * 1024;
const MAX_FILE: usize = 6 * (2048 - 16);
pub struct Flash {
    mem: Vec<u8>,
    supported: bool,
}
#[derive(Default)]
struct Trace {
    image: Vec<u8>,
    ops: usize,
    cut: usize,
}
thread_local! { static TRACE: RefCell<Trace> = RefCell::default(); }

impl Flash {
    fn new() -> Self {
        Self {
            mem: vec![0xff; CAP],
            supported: true,
        }
    }
    fn install(self, cut: usize) {
        TRACE.with_borrow_mut(|t| {
            *t = Trace {
                image: self.mem.clone(),
                ops: 0,
                cut,
            }
        });
        storage::install(self);
    }
    pub fn probe(&self) -> Result<()> {
        if self.supported {
            Ok(())
        } else {
            Err(Error::WrongChip)
        }
    }
    pub fn bytes(&self) -> &[u8] {
        assert!(self.supported);
        &self.mem
    }
    fn mutate(&mut self, pos: usize, data: &[u8]) -> Result<()> {
        assert!(self.supported);
        TRACE.with_borrow_mut(|t| {
            t.ops += 1;
            assert!(t.ops <= t.cut);
            let stop = t.ops == t.cut;
            let n = if stop { data.len() / 2 } else { data.len() };
            self.mem[pos..pos + n].copy_from_slice(&data[..n]);
            t.image[pos..pos + n].copy_from_slice(&data[..n]);
            if stop { Err(Error::Io) } else { Ok(()) }
        })
    }
    pub fn erase_page(&mut self, off: u32) -> Result<()> {
        assert_eq!(off % PAGE, 0);
        let pos = off as usize;
        if self.mem[pos..pos + 1024].iter().any(|&v| v != 255) {
            self.mutate(pos, &[255; 1024])?;
        }
        Ok(())
    }
    pub fn program(&mut self, off: u32, data: &[u8]) -> Result<()> {
        assert_eq!(off % 2, 0);
        assert_eq!(data.len() % 2, 0);
        for (i, pair) in data.chunks_exact(2).enumerate() {
            let pos = off as usize + 2 * i;
            assert_eq!(self.mem[pos..pos + 2], [255; 2]);
            if pair != [255; 2] {
                self.mutate(pos, pair)?;
            }
        }
        Ok(())
    }
}

fn snapshot() -> Vec<u8> {
    TRACE.with_borrow(|t| t.image.clone())
}
fn ops() -> usize {
    TRACE.with_borrow(|t| t.ops)
}
fn boot(mem: Vec<u8>, cut: usize) -> Result<()> {
    Flash {
        mem,
        ..Flash::new()
    }
    .install(cut);
    storage::mount()
}

#[test]
fn rejects_wrong_size_and_foreign_storage() {
    Flash {
        supported: false,
        ..Flash::new()
    }
    .install(usize::MAX);
    settings::load();
    assert_eq!(storage::mount(), Err(Error::WrongChip));
    assert_eq!(ops(), 0);
    for index in [0, 127, 128, LEGACY - 1, LEGACY, LEGACY + 1170, CAP - 1] {
        let mut mem = vec![255; CAP];
        mem[index] = 0;
        assert_eq!(boot(mem, usize::MAX), Err(Error::UnknownMedia));
        settings::load();
        settings::update(|s| s.brightness = 3);
        settings::save();
        settings::flush_requested();
        assert_eq!(ops(), 0);
    }
}

#[cfg(feature = "launchpad-pro")]
#[test]
fn original_pro_trigger_zero_survives_reset() -> Result<()> {
    Flash::new().install(usize::MAX);
    settings::load();
    assert_eq!(settings::get().pad_trigger_level, 1);
    assert!(!storage::exists("/settings/velocity.bin")?);
    for level in [0, 3, 2, 1] {
        settings::update(|s| s.pad_trigger_level = level);
        settings::save();
        settings::flush_requested();
        boot(snapshot(), usize::MAX)?;
        settings::load();
        assert_eq!(settings::get().pad_trigger_level, level);
        assert_eq!(storage::exists("/settings/velocity.bin")?, level != 1);
    }
    Ok(())
}

fn legacy_flash(extension: &[u8]) -> Flash {
    let mut bus = Flash::new();
    let mut record = vec![3, 1, 2, 1, 2, 4, 1];
    record.extend([23; 1152]);
    record.extend_from_slice(extension);
    bus.mem[LEGACY..LEGACY + 6].copy_from_slice(b"COREFW");
    bus.mem[LEGACY + 6..LEGACY + 10].copy_from_slice(&storage::crc32(&record).to_le_bytes());
    bus.mem[LEGACY + 10..LEGACY + 10 + record.len()].copy_from_slice(&record);
    bus
}

#[cfg(feature = "launchpad-pro")]
const EXTENSION: &[u8] = &[2];
#[cfg(feature = "launchpad-mk2")]
const EXTENSION: &[u8] = &[6, 14];

#[cfg(feature = "launchpad-mk2")]
#[test]
fn legacy_channels_follow_bootloader_unless_valid() -> Result<()> {
    for (old, channels) in [
        (&[][..], [0, 0]),
        (&[5, 15], [5, 15]),
        (&[7, 13], [7, 13]),
        (&[4, 14], [0, 14]),
        (&[6, 16], [6, 0]),
    ] {
        legacy_flash(old).install(usize::MAX);
        settings::load();
        assert_eq!(settings::get().user_channels, channels);
        boot(snapshot(), usize::MAX)?;
        settings::load();
        assert_eq!(settings::get().user_channels, channels);
        assert_eq!(ops(), 0);
    }
    Ok(())
}

#[test]
fn mixed_legacy_survives_interrupted_format_and_page_reuse() -> Result<()> {
    let mut bus = legacy_flash(EXTENSION);
    // Sparse remnants, including the SDK page, left by earlier installs.
    for i in 0..6 {
        bus.mem[0x1800 + 80 + 9 * i] = 0;
    }
    bus.mem[LEGACY + 1169 + EXTENSION.len()] = 42;
    bus.mem[0x3000..0x3000 + 864]
        .iter_mut()
        .step_by(96)
        .for_each(|b| *b = 3);
    bus.mem[0x3c00..0x3c04].copy_from_slice(b"CFW\0");
    bus.mem[0x3c04..0x3c98].fill(17);
    bus.mem[CAP - 1] = 0;
    let original = bus.mem.clone();
    bus.install(usize::MAX);
    storage::mount()?;
    let writes = ops();
    for cut in 1..=writes {
        assert_eq!(boot(original.clone(), cut), Err(Error::Io));
        let interrupted = snapshot();
        assert_eq!(interrupted[2048..], original[2048..]);
        boot(interrupted, usize::MAX)?;
        settings::load();
        assert_eq!(settings::get().custom_palette, [[[23; 128]; 3]; 3]);
        assert!(storage::exists("/.migrated")?);
    }
    assert_eq!(storage::available()?, 12288);
    assert_eq!(storage::remove("/.legacy"), Err(Error::InvalidPath));
    assert_eq!(
        storage::write_atomic("/.legacy", b"x"),
        Err(Error::InvalidPath)
    );
    upload("/apps/large.capp", &[43; 8192])?;
    boot(snapshot(), usize::MAX)?;
    settings::load();
    assert_eq!(settings::get().brightness, 3);
    let mut buf = [0; 512];
    let len = storage::read("/.legacy", &mut buf)?;
    let mut restored = vec![255; CAP];
    let mut pos = 0;
    while pos < len {
        let start = u16::from_le_bytes(buf[pos..pos + 2].try_into().unwrap()) as usize;
        let n = u16::from_le_bytes(buf[pos + 2..pos + 4].try_into().unwrap()) as usize;
        restored[start..start + n].copy_from_slice(&buf[pos + 4..pos + 4 + n]);
        pos += 4 + n;
    }
    assert_eq!(pos, len);
    restored[LEGACY..LEGACY + 1169 + EXTENSION.len()]
        .copy_from_slice(&original[LEGACY..LEGACY + 1169 + EXTENSION.len()]);
    assert_eq!(restored, original);
    Ok(())
}

#[test]
fn refuses_oversized_or_corrupt_mixed_media_before_erase() {
    for invalid_crc in [true, false] {
        let mut bus = legacy_flash(EXTENSION);
        if invalid_crc {
            bus.mem[LEGACY + 6] ^= 1;
            bus.mem[0x3000] = 12;
        } else {
            bus.mem[0x3000..0x3200].fill(12);
        }
        let original = bus.mem.clone();
        bus.install(usize::MAX);
        settings::load();
        assert_eq!(storage::mount(), Err(Error::UnknownMedia));
        assert_eq!(snapshot(), original);
        assert_eq!(ops(), 0);
    }
}

#[test]
fn legacy_does_not_authorize_reformatting_a_damaged_filesystem() {
    for (offset, tag) in [
        (0x3000, b"DATA".as_slice()),
        (0x3000, b"ROOT"),
        (0x3008, b"littlefs"),
        (0x3008, b"CoreLFS1"),
        (0x3008, b"coreFS01"),
    ] {
        let mut bus = legacy_flash(EXTENSION);
        bus.mem[offset..offset + tag.len()].copy_from_slice(tag);
        assert_eq!(boot(bus.mem, usize::MAX), Err(Error::UnknownMedia));
        assert_eq!(ops(), 0);
    }
}

#[test]
fn largest_backup_leaves_room_for_settings_and_an_app() -> Result<()> {
    let mut bus = legacy_flash(EXTENSION);
    bus.mem[0x3000..0x3000 + 508].fill(42);
    bus.install(usize::MAX);
    settings::load();
    assert_eq!(storage::read("/.legacy", &mut [0; 512])?, 512);
    upload("/apps/abcdefghijklmnopqrstuvwxyz012345.capp", &[23; 8192])?;
    boot(snapshot(), usize::MAX)?;
    settings::load();
    assert_eq!(settings::get().custom_palette, [[[23; 128]; 3]; 3]);
    Ok(())
}

#[test]
fn interrupted_import_keeps_the_legacy_record() -> Result<()> {
    for extension in [b"".as_slice(), EXTENSION] {
        let bus = legacy_flash(extension);
        let original = bus.mem.clone();
        bus.install(usize::MAX);
        storage::mount()?;
        let initial = snapshot();
        let init_ops = ops();
        settings::load();
        let writes = ops() - init_ops;
        assert!(writes > 500);
        for cut in 1..=writes {
            boot(initial.clone(), cut)?;
            settings::load();
            assert_eq!(ops(), cut);
            let interrupted = snapshot();
            assert_eq!(&interrupted[LEGACY..], &original[LEGACY..]);
            boot(interrupted, usize::MAX)?;
            settings::load();
            assert!(storage::exists("/.migrated")?);
            assert_eq!(settings::get().custom_palette, [[[23; 128]; 3]; 3]);
            #[cfg(feature = "launchpad-pro")]
            assert_eq!(
                settings::get().pad_trigger_level,
                extension.first().copied().unwrap_or(1)
            );
            #[cfg(feature = "launchpad-mk2")]
            assert_eq!(
                settings::get().user_channels,
                if extension.is_empty() {
                    [0, 0]
                } else {
                    [6, 14]
                }
            );
        }
    }
    Ok(())
}

#[test]
fn legacy_import_and_all_settings_fit() -> Result<()> {
    let bus = legacy_flash(EXTENSION);
    let original = bus.mem.clone();
    for index in [0, 2047, LEGACY + 6, LEGACY + 1169] {
        let mut corrupt = original.clone();
        corrupt[index] ^= 1;
        assert_eq!(boot(corrupt, usize::MAX), Err(Error::UnknownMedia));
        assert_eq!(ops(), 0);
    }
    bus.install(usize::MAX);
    settings::load();
    assert!(storage::exists("/.migrated")?);
    assert_eq!(&snapshot()[LEGACY..], &original[LEGACY..]);
    assert_eq!(settings::get().custom_palette, [[[23; 128]; 3]; 3]);
    #[cfg(feature = "launchpad-pro")]
    assert_eq!(settings::get().pad_trigger_level, 2);
    #[cfg(feature = "launchpad-mk2")]
    assert_eq!(settings::get().user_channels, [6, 14]);
    let writes = ops();
    settings::update(|s| s.brightness = 5);
    settings::save();
    assert_eq!(ops(), writes);
    settings::flush_requested();
    assert!(ops() > writes);
    boot(snapshot(), usize::MAX)?;
    settings::load();
    assert_eq!(settings::get().brightness, 5);
    assert_eq!(settings::get().custom_palette, [[[23; 128]; 3]; 3]);
    settings::update(|s| s.brightness = 5);
    settings::save();
    settings::flush_requested();
    assert_eq!(ops(), 0);
    for i in 0..12 {
        settings::update(|s| s.brightness = i % 7);
        settings::save();
        settings::flush_requested();
    }
    let saved = snapshot();
    assert_ne!(&saved[LEGACY..LEGACY + 6], b"COREFW");
    assert_ne!(&saved[CAP - 1024..], &original[CAP - 1024..]);
    boot(saved, usize::MAX)?;
    settings::load();
    assert_eq!(settings::get().brightness, 4);
    assert_eq!(settings::get().custom_palette, [[[23; 128]; 3]; 3]);
    assert_eq!(ops(), 0);
    Ok(())
}

#[test]
fn odd_stream_fragments_and_capacity() -> Result<()> {
    boot(vec![255; CAP], usize::MAX)?;
    assert_eq!(storage::capacity()?, 16384);
    assert_eq!(storage::available()?, 12288);
    let input: Vec<_> = (0..MAX_FILE).map(|i| (i % 251) as u8).collect();
    storage::mkdir("/test")?;
    for n in [1, 3, 511, 1023, 2031, 2033] {
        storage::write_stream("/test/a", |w| {
            for part in input[..MAX_FILE - 1].chunks(n) {
                w.write(part)?;
            }
            Ok(())
        })?;
        boot(snapshot(), usize::MAX)?;
        assert_eq!(storage::available()?, 0);
        let mut buf = vec![0; MAX_FILE];
        assert_eq!(storage::read("/test/a", &mut buf)?, MAX_FILE - 1);
        assert_eq!(buf[..MAX_FILE - 1], input[..MAX_FILE - 1]);
        assert_eq!(
            storage::write_atomic("/test/a", &input),
            Err(Error::NoSpace)
        );
        storage::remove("/test/a")?;
    }
    storage::write_atomic("/test/a", &input)?;
    let mut out = vec![0; MAX_FILE];
    assert_eq!(storage::read("/test/a", &mut out)?, MAX_FILE);
    assert_eq!(input, out);
    Ok(())
}

#[test]
fn torn_erase_or_halfword_preserves_previous_generation() -> Result<()> {
    boot(vec![255; CAP], usize::MAX)?;
    for v in 1..=12 {
        storage::write_atomic("/a", &[v; 1111])?;
    }
    let before = snapshot();
    boot(before.clone(), usize::MAX)?;
    storage::write_atomic("/a", &[42; 1111])?;
    let count = ops();
    assert!(count > 550);
    for cut in 1..=count {
        boot(before.clone(), cut)?;
        assert_eq!(storage::write_atomic("/a", &[42; 1111]), Err(Error::Io));
        boot(snapshot(), usize::MAX)?;
        let mut buf = [0; 1111];
        assert_eq!(storage::read("/a", &mut buf)?, 1111);
        assert_eq!(buf, [12; 1111]);
    }
    Ok(())
}

#[test]
fn cancelled_odd_write_and_full_user_catalog() -> Result<()> {
    Flash::new().install(usize::MAX);
    settings::load();
    storage::write_atomic("/a", b"old")?;
    assert_eq!(
        storage::write_stream("/a", |w| {
            w.write(b"odd")?;
            Err(Error::Io)
        }),
        Err(Error::Io)
    );
    for i in 0..200 {
        match storage::mkdir(&format!("/dir{i}")) {
            Ok(()) => (),
            Err(Error::NoSpace) => break,
            other => panic!("{other:?}"),
        }
    }
    settings::update(|s| {
        s.brightness = 5;
        s.velocity_enabled = 1;
        s.aftertouch_mode = 1;
        s.custom_palette = [[[22; 128]; 3]; 3];
    });
    settings::save();
    settings::flush_requested();
    boot(snapshot(), usize::MAX)?;
    settings::load();
    assert_eq!(settings::get().custom_palette, [[[22; 128]; 3]; 3]);
    let mut buf = [0; 3];
    assert_eq!(storage::read("/a", &mut buf)?, 3);
    assert_eq!(&buf, b"old");
    Ok(())
}

fn upload(path: &str, data: &[u8]) -> Result<()> {
    let mut tx = storage::Upload::begin(path, data.len() as u32)?;
    for bytes in data.chunks(448) {
        tx.push(bytes)?;
    }
    tx.commit(storage::crc32(data), |_, r| {
        assert!(r.xip().is_some());
        let mut out = vec![0; data.len()];
        r.exact(&mut out)?;
        assert_eq!(out, data);
        Ok(())
    })
}

#[test]
fn xip_full_size_and_interrupted_replacement() -> Result<()> {
    let path = "/apps/test.capp";
    boot(vec![255; CAP], usize::MAX)?;
    let count = ops();
    let plan = storage::preflight(path, 8192)?;
    assert_eq!((plan.blocks, plan.spare), (4, 2));
    assert_eq!(ops(), count);
    assert!(!storage::exists("/apps")?);
    upload(path, &[42; 8192])?;
    boot(snapshot(), usize::MAX)?;
    assert!(matches!(
        storage::preflight(path, 8192),
        Err(Error::NoSpace)
    ));
    let mut out = [0; 8192];
    assert_eq!(storage::read(path, &mut out)?, 8192);
    assert_eq!(out, [42; 8192]);
    storage::remove(path)?;
    upload(path, &[37; 2051])?;
    let before = snapshot();
    let incoming = [67; 2053];
    boot(before.clone(), usize::MAX)?;
    upload(path, &incoming)?;
    let writes = ops();
    for cut in 1..=writes {
        boot(before.clone(), cut)?;
        assert_eq!(upload(path, &incoming), Err(Error::Io));
        boot(snapshot(), usize::MAX)?;
        assert_eq!(storage::read(path, &mut out)?, 2051);
        assert_eq!(out[..2051], [37; 2051]);
    }
    Ok(())
}

#[test]
fn xip_fragmentation_and_root_collision() -> Result<()> {
    boot(vec![255; CAP], usize::MAX)?;
    let mut data = [42; 2052];
    data[2048..].copy_from_slice(b"ROOT");
    assert_eq!(upload("/apps/test.capp", &data), Err(Error::Corrupt));
    boot(snapshot(), usize::MAX)?;
    assert!(!storage::exists("/apps")?);
    for i in 0..6 {
        upload(&format!("/apps/{i}.capp"), &[42; 20])?;
    }
    let mut files: Vec<_> = (0..6)
        .map(|i| {
            let p = format!("/apps/{i}.capp");
            (
                storage::read_stream(&p, |r| Ok(r.xip().unwrap())).unwrap(),
                p,
            )
        })
        .collect();
    files.sort();
    for (_, p) in files.iter().step_by(2) {
        storage::remove(p)?;
    }
    let usage = storage::usage()?;
    assert_eq!(usage.available, 6144);
    assert!(usage.contiguous < 6144);
    assert!(matches!(
        storage::preflight("/apps/z.capp", 6144),
        Err(Error::Fragmented)
    ));
    Ok(())
}

#[test]
fn settings_save_deferred_until_upload_commit() -> Result<()> {
    Flash::new().install(usize::MAX);
    settings::load();
    let mut tx = storage::Upload::begin("/apps/atomic.capp", 8)?;
    settings::update(|s| s.brightness = 2);
    settings::save();
    settings::flush_requested();
    tx.push(b"app data")?;
    tx.commit(storage::crc32(b"app data"), |_, _| Ok(()))?;
    settings::retry_deferred();
    settings::flush_requested();
    boot(snapshot(), usize::MAX)?;
    settings::load();
    assert_eq!(settings::get().brightness, 2);
    assert!(storage::exists("/apps/atomic.capp")?);
    Ok(())
}
