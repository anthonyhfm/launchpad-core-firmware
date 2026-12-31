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
    0x0801_0000
};
pub const END: u32 = START + CAP as u32;
const LEGACY: usize = (0x0801_e000 - START) as usize;
const CAP: usize = if cfg!(feature = "launchpad-mk2") {
    65536
} else {
    16384
};
const MAX_FILE: usize = (CAP / 2048 - 2) * (2048 - 16);
pub struct Flash {
    mem: Vec<u8>,
    supported: bool,
}
#[derive(Default)]
struct Trace {
    image: Vec<u8>,
    ops: usize,
    erases: Vec<usize>,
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
                erases: Vec::new(),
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
            TRACE.with_borrow_mut(|t| t.erases.push(pos / 1024));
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

#[test]
fn old_settings_are_discarded_without_an_import_commit() -> Result<()> {
    for extension in [b"".as_slice(), EXTENSION] {
        let old = legacy_flash(extension);
        let original = old.mem.clone();
        old.install(usize::MAX);
        settings::load();
        assert_eq!(settings::get().brightness, 7);
        #[cfg(feature = "launchpad-pro")]
        assert_eq!(settings::get().pad_trigger_level, 1);
        #[cfg(feature = "launchpad-mk2")]
        assert_eq!(settings::get().user_channels, [0, 0]);
        assert_ne!(settings::get().custom_palette, [[[23; 128]; 3]; 3]);
        assert_eq!(storage::usage()?.generation, 1);
        let root = disk_root(0);
        assert_eq!(&snapshot()[..root], &original[..root]);
        assert_eq!(&snapshot()[root + 16..], &original[root + 16..]);
        for path in ["/.legacy", "/.migrated", "/settings", "/palettes"] {
            assert!(!storage::exists(path)?);
        }
        settings::update(|s| {
            s.brightness = 5;
            s.custom_palette = [[[23; 128]; 3]; 3];
        });
        settings::save();
        settings::flush_requested();
        boot(snapshot(), usize::MAX)?;
        settings::load();
        assert_eq!(settings::get().brightness, 5);
        assert_eq!(settings::get().custom_palette, [[[23; 128]; 3]; 3]);
        assert_eq!(ops(), 0);
    }
    Ok(())
}

#[test]
fn valid_old_settings_do_not_authorize_erasing_other_bytes() {
    for offset in [0, LEGACY - 1, LEGACY + 1169 + EXTENSION.len(), CAP - 1] {
        let mut bus = legacy_flash(EXTENSION);
        bus.mem[offset] = 0;
        assert_eq!(boot(bus.mem, usize::MAX), Err(Error::UnknownMedia));
        assert_eq!(ops(), 0);
    }
}

#[test]
fn existing_corefs_settings_load_without_consulting_the_import_marker() -> Result<()> {
    boot(vec![255; CAP], usize::MAX)?;
    settings::load();
    settings::update(|s| s.brightness = 4);
    settings::save();
    settings::flush_requested();
    let room = storage::usage()?.catalog_free;
    storage::edit_inline(|cat| {
        cat.set_inline("/.migrated", Some(b"CoreFW\x01"))?;
        cat.set_inline("/.legacy", Some(b"saved"))
    })?;
    boot(snapshot(), usize::MAX)?;
    settings::load();
    assert_eq!(settings::get().brightness, 4);
    let metadata = 2 * 7 + "/.migrated".len() + "/.legacy".len() + 7 + 5;
    assert_eq!(storage::usage()?.catalog_free, room - metadata as u32);
    assert_eq!(storage::read("/.legacy", &mut [0; 5])?, 5);
    assert_eq!(ops(), 0);
    Ok(())
}

#[test]
fn refuses_corrupt_records_or_mixed_media_before_erase() {
    for invalid_crc in [true, false] {
        let mut bus = legacy_flash(EXTENSION);
        if invalid_crc {
            bus.mem[LEGACY + 6] ^= 1;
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
fn full_palette_set_survives_block_rotation() -> Result<()> {
    let original = legacy_flash(EXTENSION).mem;
    boot(original.clone(), usize::MAX)?;
    settings::load();
    settings::update(|s| {
        s.custom_palette = [[[23; 128]; 3]; 3];
        #[cfg(feature = "launchpad-mk2")]
        {
            s.user_channels = [6, 14];
        }
    });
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
    // Keep writing through every block even with the compact journal.
    for i in 0u16..257 {
        settings::update(|s| s.brightness = (i % 7) as u8);
        settings::save();
        settings::flush_requested();
    }
    let saved = snapshot();
    assert_ne!(&saved[LEGACY..LEGACY + 6], b"COREFW");
    assert_ne!(&saved[CAP - 1024..], &original[CAP - 1024..]);
    boot(saved, usize::MAX)?;
    settings::load();
    assert_eq!(settings::get().brightness, 4);
    #[cfg(feature = "launchpad-mk2")]
    assert_eq!(settings::get().user_channels, [6, 14]);
    assert_eq!(settings::get().custom_palette, [[[23; 128]; 3]; 3]);
    assert_eq!(ops(), 0);
    Ok(())
}

#[test]
fn odd_stream_fragments_and_capacity() -> Result<()> {
    boot(vec![255; CAP], usize::MAX)?;
    assert_eq!(storage::capacity()?, CAP as u32);
    assert_eq!(storage::available()?, CAP as u32 - 4096);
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
    assert_eq!((plan.blocks, plan.spare), (4, CAP as u32 / 2048 - 6));
    assert_eq!(ops(), count);
    assert!(!storage::exists("/apps")?);
    upload(path, &[42; 8192])?;
    boot(snapshot(), usize::MAX)?;
    #[cfg(feature = "launchpad-pro")]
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
    let files_count = CAP / 2048 - 2;
    for i in 0..files_count {
        upload(&format!("/apps/{i}.capp"), &[42; 20])?;
    }
    let mut files: Vec<_> = (0..files_count)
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
    assert_eq!(usage.available, files_count as u32 * 1024);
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

#[cfg(feature = "launchpad-pro")]
#[path = "../sequencer/engine.rs"]
mod sequencer;

mod wear;
fn erase_log() -> Vec<usize> {
    TRACE.with_borrow(|t| t.erases.clone())
}
fn reset() {
    Flash::new().install(usize::MAX);
}
fn reboot() {
    Flash {
        mem: snapshot(),
        ..Flash::new()
    }
    .install(usize::MAX);
}
const BLOCK: usize = 2048;

fn image() -> Vec<u8> {
    snapshot()
}
fn disk_root(block: usize) -> usize {
    (block * 2048 + CAP - 16384) % CAP
}
fn restore(mem: &[u8], cut: usize) -> Result<()> {
    boot(mem.to_vec(), cut)
}

fn cut_after(commands: usize) {
    TRACE.with_borrow_mut(|t| t.cut = t.ops.saturating_add(commands));
}

#[test]
fn stat_rejects_a_corrupt_data_block_without_writing() -> Result<()> {
    boot(vec![255; CAP], usize::MAX)?;
    let path = "/track";
    storage::write_atomic(path, &[42; 900])?;
    let mut image = snapshot();
    let block = image
        .chunks_exact_mut(2048)
        .find(|b| b.starts_with(b"DATA"))
        .unwrap();
    block[16 + 899] ^= 1;
    boot(image, usize::MAX)?;
    let before = ops();
    assert!(matches!(storage::stat(path), Err(Error::Corrupt)));
    assert_eq!(ops(), before);
    Ok(())
}

#[test]
fn stat_and_seeks_across_executable_pages() -> Result<()> {
    boot(vec![255; CAP], usize::MAX)?;
    let path = "/apps/read.capp";
    let data: Vec<u8> = (0..4101).map(|i| (i % 251) as u8).collect();
    upload(path, &data)?;
    let (generation, item, crc) = storage::stat(path)?;
    assert_eq!(item.flags, 4);
    assert_eq!(crc, storage::crc32(&data));
    assert_eq!(storage::stat("/apps")?.2, 0);
    let mut cursor = storage::ReadCursor::default();
    for pos in [2047, 2056, 4094, 4101, 0] {
        let mut buf = [0; 9];
        let n = cursor.read(path, generation, pos as u32, &mut buf)?;
        assert_eq!(n, (data.len() - pos).min(buf.len()));
        assert_eq!(buf[..n], data[pos..pos + n]);
    }
    Ok(())
}

#[cfg(feature = "launchpad-mk2")]
#[test]
fn mk2_extends_existing_volume_without_moving_apps() -> Result<()> {
    boot(vec![255; CAP], usize::MAX)?;
    let path = "/apps/old.capp";
    upload(path, &[42; 4096])?;
    settings::load();
    settings::update(|s| s.brightness = 3);
    settings::save();
    settings::flush_requested();
    let mut old = snapshot();
    let split = CAP - 16384;
    assert!(old[..split].iter().all(|&b| b == 255));
    old[..split].fill(0xa5); // Previous firmware's upper code.
    boot(old.clone(), usize::MAX)?;
    settings::load();
    assert_eq!(settings::get().brightness, 3);
    let addr = storage::read_stream(path, |r| Ok(r.xip().unwrap()))?;
    assert!((0x0801_c000..=0x0801_f000).contains(&addr));
    assert_eq!(snapshot(), old);
    assert_eq!(ops(), 0);
    // Force writes into the reclaimed area without crossing the physical wrap.
    let mut reclaimed = 0;
    for i in 0..4 {
        let name = format!("/apps/{i}.capp");
        upload(&name, &[i + 1; 8192])?;
        let addr = storage::read_stream(&name, |r| Ok(r.xip().unwrap()))?;
        assert!((0x0801_0000..=0x0801_e000).contains(&addr));
        if addr < 0x0801_c000 {
            assert!(addr + 8192 <= 0x0801_c000);
            reclaimed += 1;
        }
        assert_eq!(&snapshot()[addr - START as usize..][..8192], &[i + 1; 8192]);
    }
    assert!(reclaimed >= 3);
    boot(snapshot(), usize::MAX)?;
    let mut data = [0; 4096];
    assert_eq!(storage::read(path, &mut data)?, data.len());
    assert_eq!(data, [42; 4096]);
    Ok(())
}
