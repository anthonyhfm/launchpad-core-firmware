// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

use crate::utils::device::{Model, is_grid};
use crate::utils::layout::xy_to_dr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Session,
    Note,
    Chord,
    Custom,
    Sequencer,
    Projects,
    Drums,
    Keys,
    User,
}

pub const fn modern(model: Model) -> bool {
    matches!(model, Model::ProMk3 | Model::X | Model::MiniMk3)
}

pub const fn standalone_page(model: Model) -> Page {
    match model {
        Model::ProMk3 | Model::X => Page::Note,
        Model::MiniMk3 => Page::Keys,
        _ => Page::Session,
    }
}

pub const fn standalone_layout(model: Model) -> u8 {
    match model {
        Model::ProMk3 => 4,
        Model::X => 1,
        Model::MiniMk3 => 5,
        _ => 0,
    }
}

pub const fn banks(model: Model) -> usize {
    match model {
        Model::ProMk3 => 4,
        Model::Basic => 0,
        _ => 1,
    }
}

pub fn page_button(model: Model, index: u8) -> Option<Page> {
    use Page::*;
    match (model, index) {
        (Model::ProMk3, 93) | (Model::X | Model::MiniMk3, 95) => Some(Session),
        (Model::ProMk3, 94) | (Model::X, 96) => Some(Note),
        (Model::ProMk3, 95) => Some(Chord),
        (Model::ProMk3, 96) | (Model::X, 97) => Some(Custom),
        (Model::ProMk3, 97) => Some(Sequencer),
        (Model::ProMk3, 98) => Some(Projects),
        (Model::MiniMk3, 96) => Some(Drums),
        (Model::MiniMk3, 97) => Some(Keys),
        (Model::MiniMk3, 98) => Some(User),
        _ => None,
    }
}

// Default User channels and note assignments from the two legacy Live scripts.
pub(super) fn legacy_surface_message(model: Model, layout: u8, index: u8) -> (u8, u8) {
    let standard = (
        if model.is_cc(index) { 0xb0 } else { 0x90 },
        model.wire_index(index),
    );
    match (model, layout) {
        (Model::Mk2, 1 | 2) => {
            #[cfg(feature = "launchpad-mk2")]
            let ch = super::mk2::channel(layout);
            #[cfg(not(feature = "launchpad-mk2"))]
            let ch = if layout == 1 { 5 } else { 13 };
            let wire = if layout == 1 && !model.is_cc(index) {
                xy_to_dr(index)
            } else {
                standard.1
            };
            (standard.0 | ch, wire)
        }
        (Model::Pro, 1) if is_grid(index) => (0x90, xy_to_dr(index)),
        // Launchpad Pro User Guide, Note Mode: lower-left C1, five semitones per row.
        (Model::Pro, 2) if is_grid(index) => {
            let note = 36 + (index / 10 - 1) * 5 + (index % 10 - 1);
            (0x93, note)
        }
        (Model::Pro, 3) if index < 91 => (0x95, xy_to_dr(index)),
        (Model::Pro, 3) if index <= 94 => (0xb5, index),
        _ => standard,
    }
}
