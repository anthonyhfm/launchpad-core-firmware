// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use super::*;

pub struct Reader(());
pub struct Writer(());
impl Reader {
    pub fn read(&mut self, _: &mut [u8]) -> Result<usize> {
        Err(Error::Unsupported)
    }
}
impl Writer {
    pub fn write(&mut self, _: &[u8]) -> Result<()> {
        Err(Error::Unsupported)
    }
}
pub fn mount() -> Result<()> {
    Err(Error::Unsupported)
}
pub fn capacity() -> Result<u32> {
    Err(Error::Unsupported)
}
pub fn used() -> Result<u32> {
    Err(Error::Unsupported)
}
pub fn available() -> Result<u32> {
    Err(Error::Unsupported)
}
pub fn remove(_: &str) -> Result<()> {
    Err(Error::Unsupported)
}
pub fn exists(_: &str) -> Result<bool> {
    Err(Error::Unsupported)
}
pub fn mkdir(_: &str) -> Result<()> {
    Err(Error::Unsupported)
}
pub fn list(_: &str, _: impl FnMut(Entry<'_>)) -> Result<()> {
    Err(Error::Unsupported)
}
pub fn read_stream<T>(_: &str, _: impl FnOnce(&mut Reader) -> Result<T>) -> Result<T> {
    Err(Error::Unsupported)
}
pub fn write_stream(_: &str, _: impl FnOnce(&mut Writer) -> Result<()>) -> Result<()> {
    Err(Error::Unsupported)
}

pub fn write_atomic(_: &str, _: &[u8]) -> Result<()> {
    Err(Error::Unsupported)
}
