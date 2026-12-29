// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

pub mod apptrait;
#[cfg(corefs)]
mod apps;
pub mod boot;
#[cfg(feature = "components")]
mod components;
pub mod daw;
pub mod events;
pub mod host;
#[cfg(feature = "melodic")]
mod note;
pub mod palette_editor;
pub mod performance;
pub mod programmer;
pub mod setup;

pub use crate::sys::midi::MidiPort;
pub use apptrait::App;
pub use boot::{BootAnimationApp, BootApp};
pub use events::{AftertouchEvent, MidiEvent, SurfaceEvent};
pub use host::AppHost;

#[derive(Copy, Clone, Eq, PartialEq)]
pub enum AppId {
    Boot,
    Setup,
    Performance,
    Programmer,
    #[cfg(any(feature = "launchpad-pro", feature = "compact-note"))]
    Note,
    #[cfg(any(feature = "launchpad-pro", feature = "compact-note"))]
    Scale,
    #[cfg(not(feature = "launchpad-pro-mk3"))]
    Chord,
    Daw,
    PaletteEditor,
    #[cfg(corefs)]
    Custom(u8),
}
