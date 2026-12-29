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

pub(crate) fn read_legacy(
    buf: &mut [u8],
    valid_len: fn(&[u8]) -> Option<usize>,
) -> Result<Option<usize>> {
    let mut session = Session::acquire()?;
    let dev = &mut session.volume()?.dev;
    dev.probe()?;
    for &addr in LEGACY {
        dev.legacy(addr, buf)?;
        if let Some(len) = valid_len(buf) {
            return Ok(Some(len));
        }
    }
    Ok(None)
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
const PAYLOAD: u32 = SIZE - HEADER as u32;

struct Volume {
    dev: Device,
    root: u32,
    generation: u32,
    free: Free,
}

#[inline(never)]
fn crc_byte(mut crc: u32) -> u32 {
    for _ in 0..8 {
        crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
    }
    crc
}

#[inline(never)]
pub(crate) fn update_crc(mut crc: u32, bytes: &[u8]) -> u32 {
    for &byte in bytes {
        crc = crc_byte(crc ^ byte as u32);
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
            || matches!(part, b"" | b"." | b".." | b".core.tmp")
            || part.iter().any(|&b| b == 0)
        {
            return Err(Error::InvalidPath);
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct File {
    first: u32,
    size: u32,
    start: usize,
    end: usize,
}

pub(crate) struct Catalog {
    dirty: bool,
    bytes: [u8; SIZE as usize],
    end: usize,
}

impl Catalog {
    #[inline(never)]
    fn load(&mut self, v: &mut Volume) -> Result<()> {
        let b = &mut self.bytes;
        v.dev.read(v.root, 0, &mut b[..HEADER])?;
        self.end = word(&b[12..]) as usize;
        if word(b) != ROOT
            || !word(&b[8..]) != v.generation
            || !(HEADER..=b.len()).contains(&self.end)
        {
            return Err(Error::Corrupt);
        }
        v.dev
            .read(v.root, HEADER as u32, &mut b[HEADER..self.end])?;
        if crc32(&b[8..self.end]) != word(&b[4..]) {
            return Err(Error::Corrupt);
        }
        Ok(())
    }

    #[inline(never)]
    fn commit(&mut self, v: &mut Volume, dst: u32, poll: &mut dyn FnMut()) -> Result<()> {
        let generation = v.generation.checked_add(1).ok_or(Error::TooLarge)?;
        let b = &mut self.bytes;
        b[8..12].copy_from_slice(&(!generation).to_le_bytes());
        b[12..16].copy_from_slice(&(self.end as u32).to_le_bytes());
        let crc = crc32(&b[8..self.end]);
        b[4..8].copy_from_slice(&crc.to_le_bytes());
        #[cfg(any(feature = "launchpad-pro", feature = "launchpad-mk2"))]
        if v.generation == 0 {
            v.dev.check_initial_root(&b[4..self.end])?;
        }
        #[cfg(feature = "components")]
        {
            v.dev.erase_with(dst, poll)?;
            v.dev.program_with(dst, 4, &b[4..self.end], poll)?;
        }
        #[cfg(not(feature = "components"))]
        {
            let _ = poll;
            v.dev.erase(dst)?;
            v.dev.program(dst, 4, &b[4..self.end])?;
        }
        if let Err(e) = v.dev.program(dst, 0, &ROOT.to_le_bytes()) {
            MOUNTED.store(false, Ordering::Relaxed);
            return Err(e);
        }
        v.root = dst;
        v.generation = generation;
        Ok(())
    }

    #[inline(never)]
    fn next(&self, pos: &mut usize) -> Result<Option<(&[u8], File)>> {
        if *pos == self.end {
            return Ok(None);
        }
        let bytes = &self.bytes[*pos..self.end];
        if bytes.len() < 7 {
            return Err(Error::Corrupt);
        }
        let size = word(bytes);
        let first = u16::from_le_bytes([bytes[4], bytes[5]]) as u32;
        let n = 7 + bytes[6] as usize;
        let len = if first == INLINE { size as usize } else { 0 };
        if n > bytes.len()
            || len > bytes.len() - n
            || (first >= COUNT && first < DIR && !extent(first))
        {
            return Err(Error::Corrupt);
        }
        let start = *pos;
        *pos += n + len;
        Ok(Some((
            &bytes[7..n],
            File {
                first,
                size,
                start,
                end: *pos,
            },
        )))
    }

    #[inline(never)]
    fn find(&self, path: &[u8]) -> Result<File> {
        if path == b"/" {
            return Ok(File {
                first: DIR,
                size: 0,
                start: 0,
                end: 0,
            });
        }
        let mut pos = HEADER;
        while let Some((name, file)) = self.next(&mut pos)? {
            if path == name {
                return Ok(file);
            }
        }
        Err(Error::NotFound)
    }

    fn directory(&self, path: &[u8]) -> Result<()> {
        if self.find(path)?.first != DIR {
            return Err(Error::NotDirectory);
        }
        Ok(())
    }

    fn detach(&mut self, old: Option<File>) {
        if let Some(old) = old {
            for i in old.end..self.end {
                self.bytes[i - (old.end - old.start)] = self.bytes[i];
            }
            self.end -= old.end - old.start;
        }
    }
    fn room(&self, path: &[u8]) -> Result<usize> {
        self.bytes
            .len()
            .checked_sub(self.end + 7 + path.len())
            .ok_or(Error::NoSpace)
    }
    #[inline(never)]
    fn append(&mut self, path: &[u8], first: u32, size: u32, inline: &[u8]) -> Result<()> {
        if inline.len() > self.room(path)? {
            return Err(Error::NoSpace);
        }
        let start = self.end;
        let row = &mut self.bytes[start..];
        row[..4].copy_from_slice(&size.to_le_bytes());
        row[4..6].copy_from_slice(&(first as u16).to_le_bytes());
        row[6] = path.len() as u8;
        row[7..7 + path.len()].copy_from_slice(path);
        self.end += 7 + path.len();
        self.bytes[self.end..self.end + inline.len()].copy_from_slice(inline);
        self.end += inline.len();
        self.dirty = true;
        Ok(())
    }

    #[inline(never)]
    pub(crate) fn get_inline(&self, path: &str) -> Result<Option<&[u8]>> {
        match self.find(path.as_bytes()) {
            Ok(f) if f.first == INLINE => Ok(Some(&self.bytes[f.end - f.size as usize..f.end])),
            Ok(_) => Err(Error::Corrupt),
            Err(Error::NotFound) => Ok(None),
            Err(e) => Err(e),
        }
    }

    #[inline(never)]
    pub(crate) fn set_inline(&mut self, name: &'static str, data: Option<&[u8]>) -> Result<()> {
        if self.get_inline(name)? == data {
            return Ok(());
        }
        let path = name.as_bytes();
        self.detach(self.find(path).ok());
        self.dirty = true;
        if let Some(bytes) = data {
            self.ensure_parent(path)?;
            self.append(path, INLINE, bytes.len() as u32, bytes)?;
        }
        Ok(())
    }

    #[inline(never)]
    fn ensure_parent(&mut self, path: &[u8]) -> Result<()> {
        let parent = &path[..path.iter().rposition(|&b| b == b'/').unwrap().max(1)];
        match self.directory(parent) {
            Err(Error::NotFound) => self.append(parent, DIR, 0, &[]),
            result => result,
        }
    }

    fn user_capacity(&self) -> Result<usize> {
        let mut reserve = crate::sys::settings::CATALOG_BYTES;
        let mut pos = HEADER;
        while let Some((name, file)) = self.next(&mut pos)? {
            if reserved(name) {
                reserve = reserve.saturating_sub(file.end - file.start);
            }
        }
        Ok((self.bytes.len() - self.end).saturating_sub(reserve))
    }

    fn user_room(&self, path: &[u8]) -> Result<usize> {
        self.user_capacity()?
            .checked_sub(7 + path.len())
            .ok_or(Error::NoSpace)
    }

    fn publish(&mut self, v: &mut Volume, dst: u32, poll: &mut dyn FnMut()) -> Result<()> {
        let map = self.allocation(&mut v.dev, dst)?;
        self.commit(v, dst, poll)?;
        v.free = map;
        Ok(())
    }

    #[inline(never)]
    fn allocation(&self, dev: &mut Device, root: u32) -> Result<Free> {
        let mut free = Free::empty(root);
        free.claim(root)?;
        let mut pos = HEADER;
        while let Some((_, file)) = self.next(&mut pos)? {
            if file.first >= DIR {
                continue;
            }
            if extent(file.first) {
                if file.size == 0 || file.size > 8192 {
                    return Err(Error::Corrupt);
                }
                for i in 0..file.size.div_ceil(SIZE) {
                    free.claim(file.first - XIP + i)?;
                }
                continue;
            }
            let mut block = file.first;
            for _ in 0..file.size.div_ceil(PAYLOAD) {
                free.claim(block)?;
                block = link(dev, block)?.0;
            }
            if block != INLINE {
                return Err(Error::Corrupt);
            }
        }
        Ok(free)
    }
}

const WORDS: usize = COUNT.div_ceil(32) as usize;
#[derive(Clone, Copy)]
struct Free {
    bits: [u32; WORDS],
    cursor: u32,
    count: u32,
}
impl Free {
    fn empty(cursor: u32) -> Self {
        Self {
            bits: [0; WORDS],
            cursor,
            count: COUNT,
        }
    }

    fn release(&mut self, index: u32) {
        self.bits[(index / 32) as usize] &= !(1 << (index % 32));
        self.count += 1;
    }

    fn claim(&mut self, index: u32) -> Result<()> {
        if index >= COUNT {
            return Err(Error::Corrupt);
        }
        let word = &mut self.bits[(index / 32) as usize];
        let bit = 1 << (index % 32);
        if *word & bit != 0 {
            return Err(Error::Corrupt);
        }
        *word |= bit;
        self.count -= 1;
        Ok(())
    }
    #[inline(never)]
    fn take(&mut self) -> Result<u32> {
        if self.count == 0 {
            return Err(Error::NoSpace);
        }
        loop {
            self.cursor = (self.cursor + 1) % COUNT;
            if self.claim(self.cursor).is_ok() {
                return Ok(self.cursor);
            }
        }
    }
}

#[inline(never)]
fn link(dev: &mut Device, block: u32) -> Result<(u32, u32)> {
    let h = dev.header(block)?;
    let next = word(&h[8..]);
    if word(&h) != DATA || word(&h[12..]) != !next {
        return Err(Error::Corrupt);
    }
    Ok((next, word(&h[4..])))
}

// Read each candidate through a single copy of the root check.
#[inline(never)]
fn scan_root(v: &mut Volume, block: u32) -> Result<()> {
    let h = v.dev.header(block)?;
    if word(&h) == ROOT && !word(&h[8..]) > v.generation {
        v.root = block;
        v.generation = !word(&h[8..]);
    }
    Ok(())
}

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
    v.generation = 0;
    for block in 0..COUNT {
        scan_root(v, block)?;
    }
    let mut catalog = Catalog {
        bytes: [0; SIZE as usize],
        dirty: false,
        end: HEADER,
    };
    if v.generation == 0 {
        #[cfg(not(any(feature = "launchpad-pro", feature = "launchpad-mk2")))]
        v.dev.prepare_format()?;
        #[cfg(any(feature = "launchpad-pro", feature = "launchpad-mk2"))]
        {
            // Use the startup catalog as scratch. Keep the entire settings
            // reserve and enough metadata for /apps and its first package.
            const START: usize = HEADER + 7 + LEGACY_BACKUP.len();
            const END: usize = START + 512;
            const _: () = assert!(END + crate::sys::settings::CATALOG_BYTES + 64 <= SIZE as usize);
            let n = v.dev.prepare_format(&mut catalog.bytes[START..END])?;
            if n != 0 {
                catalog.append(LEGACY_BACKUP, INLINE, n as u32, &[])?;
                catalog.end += n;
            }
        }
        catalog.commit(v, 0, &mut || {})?;
    } else {
        v.dev.check_mounted()?;
        catalog.load(v)?;
    }
    v.free = catalog.allocation(&mut v.dev, v.root)?;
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
    let mut cat = Catalog {
        bytes: [0; SIZE as usize],
        dirty: false,
        end: HEADER,
    };
    cat.load(v)?;
    f(v, &mut cat)
}

fn access<T>(path: &str, f: impl FnOnce(&mut Volume, &mut Catalog) -> Result<T>) -> Result<T> {
    let mut once = Some(f);
    let mut result = None;
    with_catalog(path, &mut |v, c| {
        result = Some(once.take().unwrap()(v, c)?);
        Ok(())
    })?;
    result.ok_or(Error::Io)
}

#[inline(never)]
pub(crate) fn edit_inline(f: impl FnOnce(&mut Catalog) -> Result<()>) -> Result<()> {
    writable()?;
    access("/", |v, cat| {
        f(cat)?;
        if cat.dirty {
            let old = v.root;
            let dst = v.free.take()?;
            if let Err(e) = cat.commit(v, dst, &mut || {}) {
                v.free.release(dst);
                v.free.cursor = old;
                return Err(e);
            }
            v.free.release(old);
        }
        Ok(())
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
    edit: impl FnOnce(Option<&'a [u8]>) -> Result<Option<[&'a [u8]; 2]>>,
) -> Result<()> {
    writable()?;
    // The paths are internal constants, just like edit_inline's keys.
    // Validate them in debug builds and in the host tests.
    debug_assert!(validate(path).is_ok() && !reserved(path.as_bytes()));
    access("/", |v, cat| {
        let path = path.as_bytes();
        let old = match cat.find(path) {
            Ok(f) => {
                let out = buf
                    .get_mut(..f.size as usize)
                    .ok_or(Error::BufferTooSmall)?;
                if f.first == INLINE {
                    out.copy_from_slice(&cat.bytes[f.end - out.len()..f.end]);
                } else {
                    if f.first == DIR {
                        return Err(Error::IsDirectory);
                    }
                    v.dev.read(f.first, HEADER as u32, out)?;
                    if link(&mut v.dev, f.first)? != (INLINE, crc32(out)) {
                        return Err(Error::Corrupt);
                    }
                }
                Some(f)
            }
            Err(Error::NotFound) => None,
            Err(e) => return Err(e),
        };
        let Some(parts) = edit(old.map(|f| &buf[..f.size as usize]))? else {
            return Ok(());
        };
        let size = parts[0].len() + parts[1].len();
        if size == 0 || size > PAYLOAD as usize {
            return Err(Error::TooLarge);
        }
        cat.detach(old);
        cat.ensure_parent(path)?;
        cat.user_room(path)?;
        let mut free = v.free;
        let dst = free.take()?;
        let block = free.take()?;
        cat.append(path, block, size as u32, &[])?;
        v.dev.erase_with(block, poll)?;
        let mut offset = HEADER as u32;
        let mut crc = !0;
        for data in parts {
            v.dev.program_with(block, offset, data, poll)?;
            offset += data.len() as u32;
            crc = update_crc(crc, data);
        }
        finish_block(&mut v.dev, block, !crc, INLINE)?;
        cat.publish(v, dst, poll)
    })
}

pub fn capacity() -> Result<u32> {
    let _session = Session::mounted()?;
    Ok(COUNT * SIZE)
}
pub fn used() -> Result<u32> {
    let mut session = Session::mounted()?;
    Ok((COUNT - session.volume()?.free.count) * SIZE)
}
pub fn available() -> Result<u32> {
    Ok((COUNT - 1) * SIZE - used()?)
}
pub fn exists(path: &str) -> Result<bool> {
    access(path, |_, cat| match cat.find(path.as_bytes()) {
        Ok(_) => Ok(true),
        Err(Error::NotFound) => Ok(false),
        Err(e) => Err(e),
    })
}

fn child<'a>(parent: &[u8], name: &'a [u8]) -> Option<&'a [u8]> {
    let rest = if parent == b"/" {
        name
    } else {
        name.strip_prefix(parent)?
    };
    rest.strip_prefix(b"/")
}

pub fn list(path: &str, mut callback: impl FnMut(Entry<'_>)) -> Result<()> {
    access(path, |_, cat| {
        cat.directory(path.as_bytes())?;
        let mut pos = HEADER;
        while let Some((name, file)) = cat.next(&mut pos)? {
            if let Some(part) = child(path.as_bytes(), name)
                && !part.contains(&b'/')
            {
                callback(Entry {
                    name: core::str::from_utf8(part).map_err(|_| Error::Corrupt)?,
                    size: file.size,
                    is_dir: file.first == DIR,
                });
            }
        }
        Ok(())
    })
}

pub struct Reader<'a> {
    dev: &'a mut Device,
    inline: &'a [u8],
    block: u32,
    left: u32,
    offset: u32,
    crc: u32,
    error: Option<Error>,
}
impl Reader<'_> {
    #[inline(never)]
    pub fn read(&mut self, data: &mut [u8]) -> Result<usize> {
        if let Some(e) = self.error {
            return Err(e);
        }
        let result = self.read_chunk(data);
        self.error = result.err();
        result
    }

    fn read_chunk(&mut self, data: &mut [u8]) -> Result<usize> {
        let n = data.len().min(self.left as usize);
        if extent(self.block) {
            let mut out = &mut data[..n];
            while !out.is_empty() {
                let part = out.len().min((SIZE - self.offset % SIZE) as usize);
                self.dev.read(
                    self.block - XIP + self.offset / SIZE,
                    self.offset % SIZE,
                    &mut out[..part],
                )?;
                self.offset += part as u32;
                self.left -= part as u32;
                out = &mut out[part..];
            }
            return Ok(n);
        }
        if self.block == INLINE {
            data[..n].copy_from_slice(&self.inline[..n]);
            self.inline = &self.inline[n..];
            self.left -= n as u32;
            return Ok(n);
        }
        let mut out = &mut data[..n];
        while !out.is_empty() {
            let count = out.len().min((PAYLOAD - self.offset) as usize);
            let (buf, rest) = out.split_at_mut(count);
            self.dev
                .read(self.block, HEADER as u32 + self.offset, buf)?;
            self.crc = update_crc(self.crc, buf);
            self.offset += count as u32;
            self.left -= count as u32;
            if self.offset == PAYLOAD || self.left == 0 {
                let (next, crc) = link(self.dev, self.block)?;
                if crc != !self.crc
                    || (self.left == 0 && next != INLINE)
                    || (self.left > 0 && next >= COUNT)
                {
                    return Err(Error::Corrupt);
                }
                self.block = next;
                self.crc = !0;
                self.offset = 0;
            }
            out = rest;
        }
        Ok(n)
    }
}

pub fn read_stream<T>(path: &str, f: impl FnOnce(&mut Reader<'_>) -> Result<T>) -> Result<T> {
    access(path, |v, cat| {
        let file = cat.find(path.as_bytes())?;
        if file.first == DIR {
            return Err(Error::IsDirectory);
        }
        let mut reader = file_reader(&mut v.dev, cat, file);
        let value = f(&mut reader)?;
        reader.error.map_or(Ok(value), Err)
    })
}

fn finish_block(dev: &mut Device, block: u32, crc: u32, next: u32) -> Result<()> {
    let mut h = [0; HEADER];
    h[..4].copy_from_slice(&DATA.to_le_bytes());
    h[4..8].copy_from_slice(&crc.to_le_bytes());
    h[8..12].copy_from_slice(&next.to_le_bytes());
    h[12..].copy_from_slice(&(!next).to_le_bytes());
    dev.program(block, 0, &h)
}

pub struct Writer<'a> {
    dev: &'a mut Device,
    free: &'a mut Free,
    first: u32,
    block: u32,
    size: u32,
    offset: u32,
    crc: u32,
    error: Option<Error>,
}
impl Writer<'_> {
    #[inline(never)]
    fn finish(&mut self, next: u32) -> Result<()> {
        if self.block == INLINE {
            self.first = next;
        } else {
            finish_block(self.dev, self.block, !self.crc, next)?;
        }
        self.block = next;
        self.offset = 0;
        self.crc = !0;
        Ok(())
    }
    pub fn write(&mut self, mut data: &[u8]) -> Result<()> {
        if let Some(e) = self.error {
            return Err(e);
        }
        let result = (|| {
            while !data.is_empty() {
                if self.block == INLINE || self.offset == PAYLOAD {
                    let next = self.free.take()?;
                    self.finish(next)?;
                    self.dev.erase(next)?;
                }
                let n = data.len().min((PAYLOAD - self.offset) as usize);
                self.dev
                    .program(self.block, HEADER as u32 + self.offset, &data[..n])?;
                self.crc = update_crc(self.crc, &data[..n]);
                self.size += n as u32;
                self.offset += n as u32;
                data = &data[n..];
            }
            Ok(())
        })();
        self.error = result.err();
        result
    }
}

fn reserved(path: &[u8]) -> bool {
    let top = path
        .iter()
        .skip(1)
        .position(|&b| b == b'/')
        .map_or(path, |n| &path[..n + 1]);
    matches!(top, b"/settings" | b"/palettes") || path == b"/.migrated"
}

enum Change<'a> {
    Remove,
    Mkdir,
    Bytes(&'a [u8]),
    Stream(&'a mut dyn FnMut(&mut Writer<'_>) -> Result<()>),
}

#[inline(never)]
fn change(path: &str, change: Change<'_>) -> Result<()> {
    writable()?;
    access(path, |v, cat| {
        let path = path.as_bytes();
        if path == b"/" {
            return Err(Error::IsDirectory);
        }
        if reserved(path) || (INTERNAL && path == LEGACY_BACKUP) {
            return Err(Error::InvalidPath);
        }
        let old = match cat.find(path) {
            Ok(file) => {
                if matches!(change, Change::Mkdir) {
                    return Err(Error::AlreadyExists);
                }
                if file.first == DIR {
                    if !matches!(change, Change::Remove) {
                        return Err(Error::IsDirectory);
                    }
                    let mut pos = HEADER;
                    while let Some((name, _)) = cat.next(&mut pos)? {
                        if child(path, name).is_some() {
                            return Err(Error::NotEmpty);
                        }
                    }
                }
                Some(file)
            }
            Err(Error::NotFound) => {
                if matches!(change, Change::Remove) {
                    return Err(Error::NotFound);
                }
                let parent = path.iter().rposition(|&b| b == b'/').unwrap().max(1);
                cat.directory(&path[..parent])?;
                None
            }
            Err(e) => return Err(e),
        };
        let mut free = v.free;
        let dst = free.take()?;
        cat.detach(old);
        if matches!(change, Change::Remove) {
            return cat.publish(v, dst, &mut || {});
        }
        let room = cat.user_room(path)?;
        let (first, size, inline) = match change {
            Change::Mkdir => (DIR, 0, &[][..]),
            Change::Bytes(data) if data.len() <= 512 && data.len() <= room => {
                (INLINE, data.len() as u32, data)
            }
            _ => {
                let mut w = Writer {
                    dev: &mut v.dev,
                    free: &mut free,
                    block: INLINE,
                    first: INLINE,
                    size: 0,
                    offset: 0,
                    crc: !0,
                    error: None,
                };
                match change {
                    Change::Stream(f) => f(&mut w)?,
                    Change::Bytes(data) => w.write(data)?,
                    _ => unreachable!(),
                }
                if let Some(e) = w.error {
                    return Err(e);
                }
                w.finish(INLINE)?;
                (w.first, w.size, &[][..])
            }
        };
        cat.append(path, first, size, inline)?;
        cat.publish(v, dst, &mut || {})
    })
}

pub fn mkdir(path: &str) -> Result<()> {
    change(path, Change::Mkdir)
}
pub fn remove(path: &str) -> Result<()> {
    change(path, Change::Remove)
}
pub fn write_atomic(path: &str, data: &[u8]) -> Result<()> {
    change(path, Change::Bytes(data))
}
pub fn write_stream(path: &str, f: impl FnOnce(&mut Writer<'_>) -> Result<()>) -> Result<()> {
    let mut once = Some(f);
    change(path, Change::Stream(&mut |w| once.take().unwrap()(w)))
}

// Management uses the same catalog and allocation rules as local operations.
#[path = "management.rs"]
mod management;
pub(crate) use management::*;
