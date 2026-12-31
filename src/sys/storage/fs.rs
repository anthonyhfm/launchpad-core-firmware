// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use super::{Entry, Error, Result, block::*};
use core::{
    cell::UnsafeCell,
    mem::MaybeUninit,
    sync::atomic::{AtomicBool, Ordering},
};

struct Slot(UnsafeCell<MaybeUninit<Volume>>);
unsafe impl Sync for Slot {}
static SLOT: Slot = Slot(UnsafeCell::new(MaybeUninit::uninit()));
static INSTALLED: AtomicBool = AtomicBool::new(false);
static BUSY: AtomicBool = AtomicBool::new(false);
static UPLOADING: AtomicBool = AtomicBool::new(false);
static MOUNTED: AtomicBool = AtomicBool::new(false);

struct Session;
impl Drop for Session {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::Release);
    }
}
impl Session {
    #[inline(never)]
    fn acquire() -> Result<Self> {
        #[cfg(target_arch = "arm")]
        if unsafe { (0xe000_ed04 as *const u32).read_volatile() } & 0x1ff != 0 {
            return Err(Error::Interrupt);
        }
        if BUSY.swap(true, Ordering::Acquire) {
            return Err(Error::Busy);
        }
        Ok(Self)
    }

    #[inline(never)]
    fn mounted() -> Result<Self> {
        let session = Self::acquire()?;
        if !MOUNTED.load(Ordering::Relaxed) {
            return Err(Error::NotMounted);
        }
        Ok(session)
    }

    fn volume(&mut self) -> Result<&mut Volume> {
        if !INSTALLED.load(Ordering::Relaxed) {
            return Err(Error::NotMounted);
        }
        Ok(unsafe { (&mut *SLOT.0.get()).assume_init_mut() })
    }
}

#[inline(never)]
pub(crate) fn install(bus: Bus) {
    let _session = Session::acquire().unwrap();
    MOUNTED.store(false, Ordering::Relaxed);
    unsafe {
        let slot = &mut *SLOT.0.get();
        if INSTALLED.load(Ordering::Relaxed) {
            slot.assume_init_drop();
        }
        slot.write(Volume {
            dev: Device::new(bus),
            root: 0,
            generation: 0,
            tail: 0,
            free: Free::empty(0),
        });
        INSTALLED.store(true, Ordering::Relaxed);
    }
}

#[cfg(all(feature = "launchpad-pro-mk3", target_arch = "arm"))]
pub(crate) fn flash_info() -> Option<crate::driver::FlashInfo> {
    let mut session = Session::acquire().ok()?;
    let dev = &mut session.volume().ok()?.dev;
    let jedec_id = dev.id().unwrap_or([0; 3]);
    Some(crate::driver::FlashInfo {
        present: jedec_id == [0xc2, 0x20, 0x18],
        jedec_id,
        status1: dev.status().unwrap_or(0xff),
    })
}

// Extent v1. Older firmware rejects the out-of-range block number and
// leaves the volume intact. No changes to the existing DATA/INLINE formats.
pub(crate) const INTERNAL: bool = cfg!(any(feature = "launchpad-pro", feature = "launchpad-mk2"));
const XIP: u32 = 0x8000;
fn extent(first: u32) -> bool {
    INTERNAL && (XIP..XIP + COUNT).contains(&first)
}

fn writable() -> Result<()> {
    if UPLOADING.load(Ordering::Relaxed) {
        Err(Error::Busy)
    } else {
        Ok(())
    }
}

const LEGACY_BACKUP: &[u8] = b"/.legacy";
const ROOT: u32 = u32::from_le_bytes(*b"ROOT");
const DATA: u32 = u32::from_le_bytes(*b"DATA");
const DIR: u32 = 0xfffe;
const INLINE: u32 = 0xffff;
const HEADER: usize = 16;
// In a range update the catalog keeps its existing length.
const PATCH: usize = 1 << 15;
const PAYLOAD: u32 = SIZE - HEADER as u32;

// A short, single-block file can leave room for another complete
// version. The low 12 bits address the physical block. The high four
// give a page offset (zero for ordinary linked data). Raw XIP extents
// use their own address range on boards with only two pages per block.
const MASK: u32 = 0xfff;
const _: () = assert!(COUNT <= MASK && SIZE <= 16 * STEP);
fn data_offset(block: u32) -> u32 {
    ((block >> 12) * STEP).saturating_sub(FIRST_PAGE_PREFIX)
}

struct Volume {
    dev: Device,
    root: u32,
    generation: u32,
    // End of the catalog journal. Zero during discovery, SIZE when sealed.
    tail: usize,
    free: Free,
}

impl Volume {
    fn capacity(&self) -> u32 {
        #[cfg(feature = "launchpad-pro-mk3")]
        let blocks = COUNT - self.dev.reserved_count;
        #[cfg(not(feature = "launchpad-pro-mk3"))]
        let blocks = COUNT;
        blocks * SIZE
    }
}

// A full project can be checked in the middle of a MIDI clock interval.
// A byte table costs 1 KiB on Pro MK3. Use a 64-byte nibble table elsewhere.
const CRC_BITS: usize = if cfg!(feature = "launchpad-pro-mk3") {
    8
} else {
    4
};
static CRC: [u32; 1 << CRC_BITS] = {
    let mut table = [0; 1 << CRC_BITS];
    let mut i = 0;
    while i < table.len() {
        let mut crc = i as u32;
        let mut bits = CRC_BITS;
        while bits != 0 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
            bits -= 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

#[inline(never)]
pub(crate) fn update_crc(mut crc: u32, bytes: &[u8]) -> u32 {
    for &byte in bytes {
        crc ^= u32::from(byte);
        crc = (crc >> CRC_BITS) ^ CRC[crc as usize & (CRC.len() - 1)];
        if CRC_BITS == 4 {
            crc = (crc >> CRC_BITS) ^ CRC[crc as usize & (CRC.len() - 1)];
        }
    }
    crc
}

pub(crate) fn crc32(bytes: &[u8]) -> u32 {
    !update_crc(!0, bytes)
}

fn word(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes[..4].try_into().unwrap())
}

#[inline(never)]
fn validate(path: &str) -> Result<()> {
    if path == "/" {
        return Ok(());
    }
    if path.len() > 127 || !path.starts_with('/') {
        return Err(Error::InvalidPath);
    }
    for part in path.as_bytes()[1..].split(|&b| b == b'/') {
        if part.len() > 63
            || part.is_empty()
            || part == b"."
            || part == b".."
            || part == b".core.tmp"
            || part.contains(&0)
        {
            return Err(Error::InvalidPath);
        }
    }
    Ok(())
}

#[path = "allocation.rs"]
mod allocation;
use allocation::{Free, placement};
#[path = "catalog.rs"]
mod catalog;
pub(crate) use catalog::Catalog;
use catalog::{File, child, parent, walk};
#[path = "journal.rs"]
mod journal;
use journal::scan_root;
#[path = "read.rs"]
mod read;
pub(crate) use read::ReadCursor;
pub use read::{Reader, read_stream};
use read::{file_reader, link, read_data};

// Keep the startup catalog off the main task stack during normal operation.
#[inline(never)]
#[cold]
pub fn mount() -> Result<()> {
    let mut session = Session::acquire()?;
    if MOUNTED.load(Ordering::Relaxed) {
        return Ok(());
    }
    let v = session.volume()?;
    v.dev.probe()?;
    #[cfg(feature = "launchpad-pro-mk3")]
    let directory = v.dev.scan_directory()?;
    v.generation = 0;
    v.tail = 0;
    for block in 0..COUNT {
        #[cfg(feature = "launchpad-pro-mk3")]
        if v.dev.is_reserved(block) {
            continue;
        }
        scan_root(v, block)?;
    }
    let mut catalog = Catalog::empty();
    if v.generation == 0 {
        v.dev.prepare_format()?;
        #[cfg(feature = "launchpad-pro-mk3")]
        let root = directory.import(&mut v.dev)?;
        #[cfg(not(feature = "launchpad-pro-mk3"))]
        let root = 0;
        catalog.commit(v, root, root, &mut || {})?;
    } else {
        #[cfg(feature = "launchpad-pro-mk3")]
        directory.check_mounted()?;
        #[cfg(any(feature = "launchpad-pro", feature = "launchpad-mk2"))]
        v.dev.check_mounted()?;
        catalog.load(v)?;
    }
    let cursor = v.free.cursor;
    v.free = catalog.allocation(&mut v.dev, v.root, &mut || {})?;
    v.free.cursor = cursor;
    MOUNTED.store(true, Ordering::Relaxed);
    Ok(())
}

// Keep the large catalog in one stack frame and share the mount/path
// checks across the different metadata, streaming and settings operations.
#[inline(never)]
fn with_catalog(
    path: &str,
    f: &mut dyn FnMut(&mut Volume, &mut Catalog) -> Result<()>,
) -> Result<()> {
    let mut session = Session::mounted()?;
    validate(path)?;
    let v = session.volume()?;
    let mut cat = Catalog::empty();
    cat.load(v)?;
    f(v, &mut cat)
}

// Only callbacks that consume their captures need an Option and a take check.
fn access<T>(path: &str, mut f: impl FnMut(&mut Volume, &mut Catalog) -> Result<T>) -> Result<T> {
    let mut result = Err(Error::Io);
    with_catalog(path, &mut |v, c| {
        result = f(v, c);
        Ok(())
    })?;
    result
}

fn edit(path: &str, f: impl FnOnce(&mut Volume, &mut Catalog) -> Result<()>) -> Result<()> {
    let mut once = Some(f);
    with_catalog(path, &mut |v, c| once.take().unwrap()(v, c))
}

pub(crate) fn edit_inline(f: impl FnOnce(&mut Catalog) -> Result<()>) -> Result<()> {
    writable()?;
    edit("/", |v, cat| {
        f(cat)?;
        cat.publish_inline(v, &mut || {})
    })
}

// A single-block transaction for internal files with fixed paths. Read both
// inline records and DATA blocks so old files need no migration. The existing
// catalog and data stay live until publish, including on callback failure.
#[cfg(feature = "components")]
pub(crate) fn edit_block<'a>(
    path: &'static str,
    buf: &'a mut [u8],
    poll: &mut dyn FnMut(),
    apply: impl FnOnce(Option<&'a [u8]>) -> Result<Option<[&'a [u8]; 2]>>,
) -> Result<()> {
    writable()?;
    // The paths are internal constants, just like edit_inline's keys.
    // Validate them in debug builds and in the host tests.
    debug_assert!(validate(path).is_ok() && !reserved(path.as_bytes()));
    edit("/", |v, cat| {
        let path = path.as_bytes();
        let old = match cat.find(path) {
            Ok(f) => {
                if f.first == DIR {
                    return Err(Error::IsDirectory);
                }
                let data = buf
                    .get_mut(..f.size as usize)
                    .ok_or(Error::BufferTooSmall)?;
                file_reader(&mut v.dev, cat, f).exact(data)?;
                Some(f)
            }
            Err(Error::NotFound) => None,
            Err(e) => return Err(e),
        };
        let Some(parts) = apply(old.map(|f| &buf[..f.size as usize]))? else {
            return Ok(());
        };
        let size = parts[0].len() + parts[1].len();
        if size == 0 || size > PAYLOAD as usize {
            return Err(Error::TooLarge);
        }
        cat.ensure_parent(path)?;
        if old.is_some_and(|f| f.size as usize == size)
            && buf[..size].split_at(parts[0].len()) == (parts[0], parts[1])
        {
            return Ok(());
        }
        save(
            v,
            cat,
            path,
            old,
            Change::Parts {
                parts: &parts,
                size,
                compared: true,
            },
            poll,
        )
    })
}

pub fn capacity() -> Result<u32> {
    Ok(Session::mounted()?.volume()?.capacity())
}
pub fn used() -> Result<u32> {
    let mut session = Session::mounted()?;
    let v = session.volume()?;
    Ok(v.capacity() - v.free.count * SIZE)
}
pub fn available() -> Result<u32> {
    Ok((Session::mounted()?.volume()?.free.count - 1) * SIZE)
}
pub fn exists(path: &str) -> Result<bool> {
    access(path, |_, cat| match cat.find(path.as_bytes()) {
        Ok(_) => Ok(true),
        Err(Error::NotFound) => Ok(false),
        Err(e) => Err(e),
    })
}

pub fn list(path: &str, mut callback: impl FnMut(Entry<'_>)) -> Result<()> {
    walk(path, 0, 0, &mut |part, file, _, _| {
        callback(Entry {
            name: core::str::from_utf8(part).map_err(|_| Error::Corrupt)?,
            size: file.size,
            is_dir: file.first == DIR,
        });
        Ok(true)
    })
    .map(|_| ())
}

#[path = "output.rs"]
mod output;
use output::Output;
pub use output::Writer;

// Indices in the USAGE response. Top-level directories count as "other".
// Settings and palettes are reserved even when naming the directory itself.
const APPS: usize = 0;
const DATA_FILES: usize = 1;
const PALETTES: usize = 3;
const SETTINGS: usize = 4;
const NAMESPACES: [&[u8]; 5] = [
    b"/apps/",
    b"/data/",
    b"/novation-components/",
    b"/palettes/",
    b"/settings/",
];

#[inline(never)]
fn namespace(path: &[u8]) -> usize {
    NAMESPACES
        .iter()
        .position(|prefix| path.starts_with(prefix))
        .unwrap_or(NAMESPACES.len())
}

fn settings_path(path: &[u8]) -> bool {
    matches!(namespace(path), PALETTES | SETTINGS) || path == b"/settings" || path == b"/palettes"
}

fn reserved(path: &[u8]) -> bool {
    // Older volumes can still contain these files. Keep them read-only
    // without deducting their size from the settings reserve.
    settings_path(path) || path == b"/.migrated" || (INTERNAL && path == LEGACY_BACKUP)
}

enum Change<'a> {
    Parts {
        parts: &'a [&'a [u8]],
        size: usize,
        compared: bool,
    },
    Stream(&'a mut dyn FnMut(&mut Writer<'_>) -> Result<()>),
}

// Keep directory operations independent of the local file writer. On MK2
// the only file writes are streamed uploads, which have their own commit.
fn metadata(path: &str, remove: bool, poll: &mut dyn FnMut()) -> Result<()> {
    writable()?;
    edit(path, |v, cat| {
        let path = path.as_bytes();
        if path == b"/" {
            return Err(Error::IsDirectory);
        }
        if reserved(path) {
            return Err(Error::InvalidPath);
        }
        let mut free = v.free;
        if remove {
            let file = cat.find(path)?;
            if file.first == DIR {
                let mut pos = HEADER;
                while let Some((name, _)) = cat.next(&mut pos)? {
                    if child(path, name).is_some() {
                        return Err(Error::NotEmpty);
                    }
                }
            }
            cat.detach(Some(file));
        } else {
            match cat.find(path) {
                Ok(_) => return Err(Error::AlreadyExists),
                Err(Error::NotFound) => (),
                Err(e) => return Err(e),
            }
            cat.directory(parent(path))?;
            cat.user_room(path, 0)?;
            cat.replace(path, None, DIR, 0, &[])?;
        }
        cat.publish(v, &mut free, poll)
    })
}

fn change(path: &str, change: Change<'_>, poll: &mut dyn FnMut()) -> Result<()> {
    writable()?;
    edit(path, |v, cat| {
        let path = path.as_bytes();
        if path == b"/" {
            return Err(Error::IsDirectory);
        }
        if reserved(path) {
            return Err(Error::InvalidPath);
        }
        let old = match cat.find(path) {
            Ok(file) if file.first == DIR => return Err(Error::IsDirectory),
            Ok(file) => Some(file),
            Err(Error::NotFound) => {
                cat.directory(parent(path))?;
                None
            }
            Err(e) => return Err(e),
        };
        save(v, cat, path, old, change, poll)
    })
}

fn save(
    v: &mut Volume,
    cat: &mut Catalog,
    path: &[u8],
    old: Option<File>,
    change: Change<'_>,
    poll: &mut dyn FnMut(),
) -> Result<()> {
    let mut free = v.free;
    let room = cat.user_room(path, old.map_or(0, File::len))?;
    if let Change::Parts {
        parts: [data],
        size,
        ..
    } = change
        && size <= room.min(512)
    {
        if let Some(f) = old
            && f.size as usize == size
        {
            if cat.patch(f, data) {
                return cat.publish_inline(v, poll);
            }
            // An older stream can occupy a whole block even though
            // the next value would fit inline. Keep an exact match
            // where it is. Only a real edit should free that block.
            let mut bytes = [0; 512];
            let buf = &mut bytes[..size];
            file_reader(&mut v.dev, cat, f).exact(buf)?;
            if buf == *data {
                return Ok(());
            }
        }
        cat.replace(path, old, INLINE, size as u32, data)?;
        return cat.publish(v, &mut free, poll);
    }
    let (len, source) = match change {
        // A change in length cannot keep a linked suffix.
        Change::Stream(_) => (0, old),
        // Components already compared both halves with its
        // verified copy, so there is no need to read them twice.
        Change::Parts { size, compared, .. } => {
            (size, old.filter(|f| !compared && f.size as usize == size))
        }
    };
    let mut out = Output::new(free, placement(old, len as u32), source);
    let inline = old.map_or(&[][..], |f| cat.inline(f));
    let mut w = out.writer(v, inline, poll);
    match change {
        Change::Stream(f) => f(&mut w)?,
        Change::Parts { parts, .. } => {
            for part in parts {
                w.write(part)?;
            }
        }
    }
    w.finish()?;
    if out.unchanged() {
        return Ok(());
    }
    cat.replace(path, old, out.first, out.offset, &[])?;
    cat.publish(v, &mut out.free, poll)
}

pub fn mkdir(path: &str) -> Result<()> {
    metadata(path, false, &mut || {})
}
pub fn remove(path: &str) -> Result<()> {
    remove_with(path, &mut || {})
}
pub(crate) fn remove_with(path: &str, poll: &mut dyn FnMut()) -> Result<()> {
    metadata(path, true, poll)
}
pub fn write_atomic(path: &str, data: &[u8]) -> Result<()> {
    write_atomic_with(path, data, &mut || {})
}
pub(crate) fn write_atomic_with(path: &str, data: &[u8], poll: &mut dyn FnMut()) -> Result<()> {
    change(
        path,
        Change::Parts {
            parts: &[data],
            size: data.len(),
            compared: false,
        },
        poll,
    )
}

// Unlike an open-ended stream, a set of slices can safely use the
// remaining pages of a DATA block. No contiguous staging copy is needed.
#[cfg(any(test, feature = "launchpad-pro-mk3"))]
pub(crate) fn write_parts_with(path: &str, parts: &[&[u8]], poll: &mut dyn FnMut()) -> Result<()> {
    let size = parts
        .iter()
        .try_fold(0usize, |n, b| n.checked_add(b.len()))
        .ok_or(Error::TooLarge)?;
    change(
        path,
        Change::Parts {
            parts,
            size,
            compared: false,
        },
        poll,
    )
}

pub fn write_stream(path: &str, f: impl FnOnce(&mut Writer<'_>) -> Result<()>) -> Result<()> {
    write_stream_with(path, &mut || {}, f)
}
// The volume stays locked for the whole transaction. A callback can
// pump MIDI, but any attempt at nested storage access returns Busy.
pub(crate) fn write_stream_with(
    path: &str,
    poll: &mut dyn FnMut(),
    f: impl FnOnce(&mut Writer<'_>) -> Result<()>,
) -> Result<()> {
    let mut once = Some(f);
    change(path, Change::Stream(&mut |w| once.take().unwrap()(w)), poll)
}

// Management uses the same catalog and allocation rules as local operations.
#[path = "management.rs"]
mod management;
pub(crate) use management::*;
