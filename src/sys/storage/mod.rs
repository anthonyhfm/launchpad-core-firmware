// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

//! Flash wear is a coreFS invariant for all writers. Compare before
//! allocating, reuse verified data, append to erased space and publish
//! last. A byte-identical save must issue zero program or erase commands
//! and preserve the catalog generation. See tests/storage/wear.rs.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Management wire status is discriminant + 1. Append new errors only.
#[repr(u8)]
pub enum Error {
    Unsupported,
    NotMounted,
    Busy,
    Interrupt,
    Io,
    Timeout,
    WrongChip,
    UnknownMedia,
    Corrupt,
    NotFound,
    AlreadyExists,
    NotDirectory,
    IsDirectory,
    NotEmpty,
    TooLarge,
    NoSpace,
    InvalidPath,
    Bounds,
    BufferTooSmall,
    Fragmented,
    Incompatible,
    Stale,
}
pub type Result<T> = core::result::Result<T, Error>;

pub struct Entry<'a> {
    pub name: &'a str,
    pub size: u32,
    pub is_dir: bool,
}

#[cfg(corefs)]
#[cfg_attr(
    any(feature = "launchpad-pro", feature = "launchpad-mk2"),
    path = "internal.rs"
)]
mod block;
#[cfg(corefs)]
mod fs;
#[cfg(corefs)]
pub use fs::*;
#[cfg(not(corefs))]
mod stub;
#[cfg(not(corefs))]
pub use stub::*;

pub fn read(path: &str, buffer: &mut [u8]) -> Result<usize> {
    read_stream(path, |reader| {
        let n = reader.read(buffer)?;
        if n == buffer.len() && reader.read(&mut [0])? != 0 {
            return Err(Error::BufferTooSmall);
        }
        Ok(n)
    })
}
