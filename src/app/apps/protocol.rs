// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister
use super::loader;
use crate::{
    driver,
    storage::{self, Error, Result, Upload},
    sys::driver::common::usb,
};
use embassy_time::Instant;

fn session() -> u32 {
    cortex_m::interrupt::free(|_| usb::queues::queues().session)
}
fn word(b: &[u8]) -> u32 {
    u32::from_le_bytes(b[..4].try_into().unwrap())
}
fn split(b: &[u8]) -> Result<(u32, &[u8])> {
    if b.len() < 4 {
        return Err(Error::Bounds);
    }
    Ok((word(b), &b[4..]))
}
fn path(b: &[u8]) -> Result<&str> {
    core::str::from_utf8(b).map_err(|_| Error::InvalidPath)
}
fn write_path(b: &[u8], size: u32) -> Result<&str> {
    let p = path(b)?;
    if let Some(name) = p.strip_prefix("/apps/") {
        if !name
            .strip_suffix(".capp")
            .is_some_and(|id| loader::id_valid(id.as_bytes()))
        {
            return Err(Error::InvalidPath);
        }
        if size as usize > loader::MAX {
            return Err(Error::TooLarge);
        }
    } else if !p.starts_with("/data/") {
        return Err(Error::InvalidPath);
    }
    Ok(p)
}

struct Transfer {
    writer: Upload,
    id: u32,
    expected: u32,
    session: u32,
    time: Instant,
    last: Option<(u32, u32)>,
}
pub struct Service {
    tx: Option<Transfer>,
    serial: u32,
    cursor: Option<storage::ReadCursor>,
}

impl Service {
    pub const fn new() -> Self {
        Self {
            tx: None,
            serial: 0,
            cursor: None,
        }
    }
    pub fn busy(&self) -> bool {
        self.tx.is_some()
    }
    pub fn expire(&mut self) {
        if let Some(t) = &self.tx
            && (t.session != session() || t.time.elapsed().as_secs() >= 10)
        {
            self.tx = None;
            crate::sys::settings::retry_deferred();
        }
    }

    // One stop-and-wait frame. Use a short reply even on OTG boards so
    // the same wire format works on the 45-event PMA transmit path.
    #[inline(never)]
    pub fn receive(&mut self, msg: &[u8], running: bool) -> bool {
        if msg.len() < 11 || msg[7] != 1 || msg.last() != Some(&247) {
            return false;
        }
        self.expire();
        let op = msg[8];
        let mut request = [0; 456];
        let mut out = [0; 98];
        let mut n = 0;
        for chunk in msg[10..msg.len() - 1].chunks(8) {
            let count = chunk.len() - 1;
            if count == 0 || n + count > request.len() || chunk[0] >> count != 0 {
                return false;
            }
            for (i, &byte) in chunk[1..].iter().enumerate() {
                request[n] = byte | ((chunk[0] >> i) << 7);
                n += 1;
            }
        }
        let writing = self.busy();
        let changes_apps = match op {
            8 => self
                .tx
                .as_ref()
                .is_some_and(|t| t.writer.path().starts_with("/apps/")),
            11 => request[..n].starts_with(b"/apps/"),
            _ => false,
        };
        let result = if running && op >= 6 {
            Err(Error::Busy)
        } else {
            self.command(op, &request[..n], &mut out, running)
        };
        if writing && !self.busy() {
            crate::sys::settings::retry_deferred();
        }
        let mut reply = [0; 135];
        reply[..10].copy_from_slice(&msg[..10]);
        reply[6] = 5;
        let count = match result {
            Ok(n) => n,
            Err(e) => {
                reply[10] = e as u8 + 1;
                0
            }
        };
        let mut at = 11;
        for chunk in out[..count].chunks(7) {
            for (i, &byte) in chunk.iter().enumerate() {
                reply[at] |= (byte >> 7) << i;
                reply[at + 1 + i] = byte & 127;
            }
            at += 1 + chunk.len();
        }
        reply[at] = 247;
        let _ = usb::enqueue_tx_message(1, &reply[..=at]);
        result.is_ok() && changes_apps
    }

    #[inline(never)]
    fn command(&mut self, op: u8, b: &[u8], out: &mut [u8; 98], running: bool) -> Result<usize> {
        match op {
            0 => {
                out[..6].copy_from_slice(&[
                    driver::device_id(),
                    1,
                    loader::CAPS,
                    storage::INTERNAL as u8,
                    storage::capacity().is_ok() as u8,
                    running as u8,
                ]);
                out[6..8].copy_from_slice(&(loader::MAX as u16).to_le_bytes());
                out[8..10].copy_from_slice(&(loader::ram_limit() as u16).to_le_bytes());
                Ok(10)
            }
            1 => {
                let u = storage::usage()?;
                let words = [
                    u.generation,
                    u.capacity,
                    u.available,
                    u.reserved,
                    u.catalog_free,
                    u.contiguous,
                ];
                for (dest, value) in out
                    .chunks_exact_mut(4)
                    .zip(words.into_iter().chain(u.allocated).chain(u.logical))
                {
                    dest.copy_from_slice(&value.to_le_bytes());
                }
                Ok(80)
            }
            2 => {
                let (generation, b) = split(b)?;
                let (skip, b) = split(b)?;
                let mut n = 4;
                let generation = storage::page(path(b)?, generation, skip, |name, f| {
                    if n + 10 + name.len() > out.len() {
                        return false;
                    }
                    out[n] = name.len() as u8;
                    out[n + 1] = f.flags;
                    out[n + 2..n + 6].copy_from_slice(&f.size.to_le_bytes());
                    out[n + 6..n + 10].copy_from_slice(&f.allocated.to_le_bytes());
                    out[n + 10..n + 10 + name.len()].copy_from_slice(name);
                    n += 10 + name.len();
                    true
                })?;
                out[..4].copy_from_slice(&generation.to_le_bytes());
                Ok(n)
            }
            3 => {
                let p = path(b)?;
                let (generation, f) = storage::stat(p)?;
                out[..4].copy_from_slice(&generation.to_le_bytes());
                out[4..8].copy_from_slice(&f.size.to_le_bytes());
                out[8..12].copy_from_slice(&f.allocated.to_le_bytes());
                out[12] = f.flags;
                if f.flags & 1 == 0 {
                    let crc = storage::read_stream(p, |r| {
                        let mut crc = !0;
                        let mut buf = [0; 128];
                        while r.remaining() > 0 {
                            let n = r.read(&mut buf)?;
                            crc = storage::update_crc(crc, &buf[..n]);
                        }
                        Ok(!crc)
                    })?;
                    out[13..17].copy_from_slice(&crc.to_le_bytes());
                }
                Ok(17)
            }
            4 => {
                let (generation, b) = split(b)?;
                let (offset, b) = split(b)?;
                self.cursor
                    .get_or_insert_default()
                    .read(path(b)?, generation, offset, out)
            }
            5 => {
                let (size, b) = split(b)?;
                let plan = storage::preflight(write_path(b, size)?, size)?;
                out[..4].copy_from_slice(&plan.blocks.to_le_bytes());
                out[4..8].copy_from_slice(&plan.spare.to_le_bytes());
                out[8] = plan.replacing as u8;
                Ok(9)
            }
            6 => {
                if self.busy() {
                    return Err(Error::Busy);
                }
                let (size, b) = split(b)?;
                let (expected, b) = split(b)?;
                let id = self.serial.wrapping_add(1);
                let current = session();
                let writer = Upload::begin(write_path(b, size)?, size)?;
                self.serial = id;
                self.tx = Some(Transfer {
                    writer,
                    id,
                    expected,
                    session: current,
                    time: Instant::now(),
                    last: None,
                });
                out[..4].copy_from_slice(&id.to_le_bytes());
                Ok(4)
            }
            7..=9 => {
                let (id, b) = split(b)?;
                let tx = self
                    .tx
                    .as_mut()
                    .filter(|t| t.id == id)
                    .ok_or(Error::Stale)?;
                if op == 7 {
                    let (offset, bytes) = split(b)?;
                    let key = (offset, storage::crc32(bytes));
                    if tx.writer.offset == offset {
                        if let Err(e) = tx.writer.push(bytes) {
                            self.tx = None;
                            return Err(e);
                        }
                        tx.last = Some(key);
                    } else if tx.last != Some(key) {
                        return Err(Error::Bounds);
                    }
                    tx.time = Instant::now();
                    out[..4].copy_from_slice(&id.to_le_bytes());
                    out[4..8].copy_from_slice(&tx.writer.offset.to_le_bytes());
                    return Ok(8);
                }
                if !b.is_empty() {
                    return Err(Error::Bounds);
                }
                let t = self.tx.take().unwrap();
                if op == 8 {
                    t.writer.commit(t.expected, |path, r| {
                        if path.starts_with("/apps/") {
                            loader::load(path, r)?;
                        }
                        if session() != t.session {
                            return Err(Error::Stale);
                        }
                        Ok(())
                    })?;
                }
                Ok(0)
            }
            10 => {
                let p = path(b)?;
                if p != "/data" && !p.starts_with("/data/") {
                    return Err(Error::InvalidPath);
                }
                storage::mkdir(p)?;
                Ok(0)
            }
            11 => {
                storage::remove(write_path(b, 0)?)?;
                Ok(0)
            }
            _ => Err(Error::Unsupported),
        }
    }
}
