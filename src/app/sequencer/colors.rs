// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

//! The Steps palette is shared by the full and Lite editors.

// RGB sampled at full brightness in CoreEMU. These go through the same
// 8-to-6-bit conversion as the regular grid colours on the device.
pub(super) const TRACK: [u32; 4] = [0xff4500, 0x6128ce, 0x55c620, 0xd2553d];
pub(super) const DIM: [u32; 4] = [0x4d1400, 0x1c0c3d, 0x183908, 0x3d1810];
pub(super) const ROOT: [u32; 4] = [0xff9231, 0x9e7596, 0xbeff96, 0xffaa86];
pub(super) const WHITE: u32 = 0xffffff;
pub(super) const GREY: u32 = 0x4d4d4d;
pub(super) const RED: u32 = 0xff0000;
pub(super) const BLUE: u32 = 0x00ceff;
pub(super) const DARK: u32 = 0x003d4d;
pub(super) const ACTIVE: u32 = 0x55ffff;
pub(super) const AMBER: u32 = 0xffae2d;
pub(super) const GREEN: u32 = 0x00ff00;

pub(super) fn record_quantize(unquantized: bool) -> u32 {
    if unquantized { 0x3d0000 } else { 0x00ff5d }
}
