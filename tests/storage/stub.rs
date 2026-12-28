// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

#![allow(dead_code)]
#[path = "../../src/sys/storage/mod.rs"]
mod storage;
use storage::*;
#[test]
fn unsupported() {
    assert_eq!(mount(), Err(Error::Unsupported));
    assert_eq!(capacity(), Err(Error::Unsupported));
    assert_eq!(used(), Err(Error::Unsupported));
    assert_eq!(available(), Err(Error::Unsupported));
    assert_eq!(mkdir("/app"), Err(Error::Unsupported));
    assert_eq!(read("/a", &mut []), Err(Error::Unsupported));
    assert_eq!(write_atomic("/a", b"data"), Err(Error::Unsupported));
    assert_eq!(exists("/a"), Err(Error::Unsupported));
    assert_eq!(remove("/a"), Err(Error::Unsupported));
    assert_eq!(list("/", |_| panic!()), Err(Error::Unsupported));
}
