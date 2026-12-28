// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    ProMk3,
    X,
    MiniMk3,
    Mk2,
    Pro,
    Basic,
}

impl Model {
    pub const fn current() -> Self {
        if cfg!(feature = "launchpad-pro-mk3") {
            Self::ProMk3
        } else if cfg!(feature = "launchpad-x") {
            Self::X
        } else if cfg!(feature = "launchpad-mini-mk3") {
            Self::MiniMk3
        } else if cfg!(feature = "launchpad-mk2") {
            Self::Mk2
        } else if cfg!(feature = "launchpad-pro") {
            Self::Pro
        } else {
            Self::Basic
        }
    }

    pub const fn product(self) -> Option<u8> {
        match self {
            Self::ProMk3 => Some(0x0e),
            Self::X => Some(0x0c),
            Self::MiniMk3 => Some(0x0d),
            Self::Mk2 => Some(0x18),
            Self::Pro => Some(0x10),
            Self::Basic => None,
        }
    }

    #[inline(never)]
    pub fn valid_index(self, index: u8) -> bool {
        match self {
            Self::X | Self::MiniMk3 => (11..=99).contains(&index) && index % 10 != 0,
            Self::Mk2 | Self::Basic => (11..=98).contains(&index) && index % 10 != 0,
            Self::Pro => (1..=99).contains(&index) && index != 9 && index != 90,
            Self::ProMk3 => (1..=108).contains(&index) && index != 9 && index != 100,
        }
    }

    pub fn is_cc(self, index: u8) -> bool {
        if self == Self::Mk2 {
            (91..=98).contains(&index)
        } else {
            !is_grid(index)
        }
    }

    pub fn wire_index(self, index: u8) -> u8 {
        if self == Self::Mk2 && (91..=98).contains(&index) {
            index + 13
        } else {
            index
        }
    }

    pub fn led_index(self, index: u8) -> u8 {
        if self == Self::ProMk3 && index == 99 {
            0
        } else {
            index
        }
    }

    // Top-row controller numbers from the MK2 and original Pro programmer guides.
    pub fn legacy_top_cc_index(self, wire: u8) -> Option<u8> {
        match self {
            Self::Mk2 if (104..=111).contains(&wire) => Some(wire - 13),
            Self::Pro if (91..=98).contains(&wire) => Some(wire),
            _ => None,
        }
    }

    pub fn legacy_button_cc_index(self, wire: u8) -> Option<u8> {
        match self {
            Self::Pro if wire != 99 => self.physical_index(wire, true),
            _ => self.legacy_top_cc_index(wire),
        }
    }

    pub fn physical_index(self, wire: u8, cc: bool) -> Option<u8> {
        if !cc && self != Self::Mk2 {
            return is_grid(wire).then_some(wire);
        }
        let index = if self == Self::Mk2 && cc {
            self.legacy_top_cc_index(wire).unwrap_or(wire)
        } else {
            wire
        };
        (self.valid_index(index) && self.is_cc(index) == cc).then_some(index)
    }
}

#[inline(never)]
pub fn is_grid(index: u8) -> bool {
    (11..=88).contains(&index) && (1..=8).contains(&(index % 10))
}
