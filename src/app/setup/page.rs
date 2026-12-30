// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use crate::app::SurfaceEvent;

#[derive(Copy, Clone, Eq, PartialEq)]
pub enum PageId {
    Init,
    #[cfg(feature = "app-config")]
    Config,
    Leds,
    #[cfg(feature = "pressure-sensitive")]
    Velocity,
    #[cfg(feature = "pressure-sensitive")]
    Aftertouch,
    #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
    Midi,
}

/// Pages for the setup app. They have a smaller version of the core App framework.
pub trait Page {
    fn on_enter(&mut self);

    fn on_surface(&mut self, event: SurfaceEvent);
}
