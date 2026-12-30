// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

#[cfg(feature = "launchpad-pro-mk3")]
use super::Page;

#[cfg(feature = "launchpad-pro-mk3")]
#[derive(Clone, Copy)]
pub(super) struct View {
    pub page: Page,
    pub layout: u8,
    pub subpage: u8,
    pub bank: Option<u8>,
}

#[derive(Clone, Copy)]
struct Visit<V> {
    button: u8,
    previous: V,
}

// Hardware callbacks are 33 ticks of the 32768 Hz timer apart (1.007 ms).
// Host-side app tests call on_tick once per simulated millisecond.
#[cfg(target_arch = "arm")]
pub(crate) const HOLD_TICKS: u16 = {
    use embassy_time::Duration;
    (Duration::from_millis(350).as_ticks() / Duration::from_millis(1).as_ticks()) as u16
};
#[cfg(not(target_arch = "arm"))]
pub(crate) const HOLD_TICKS: u16 = 350;

// The Pro MK3 sequencer checks a contact for three extra 5 ms scans,
// followed by the application tick. Account for that delay on press.
pub(crate) const SEQUENCER_TICKS: u16 = if cfg!(feature = "launchpad-pro-mk3") {
    HOLD_TICKS - 16
} else {
    HOLD_TICKS
};

/// A tap stays on the new page. A long press or a second control
/// visits it until release. Live and standalone sequencers share this.
pub struct Navigation<V> {
    visits: [Option<Visit<V>>; 6],
    remaining_ticks: u16,
}

impl<V: Copy> Navigation<V> {
    pub const NEW: Self = Self {
        visits: [None; 6],
        remaining_ticks: 0,
    };

    pub fn tick(&mut self) {
        self.remaining_ticks = self.remaining_ticks.saturating_sub(1);
    }

    pub fn use_page(&mut self) {
        self.remaining_ticks = 0;
    }

    pub fn enter(&mut self, button: u8, previous: V, hold_ticks: u16) {
        if let Some(slot) = self.visits.iter_mut().find(|v| v.is_none()) {
            *slot = Some(Visit { button, previous });
            self.remaining_ticks = hold_ticks;
        }
    }

    pub fn release(&mut self, button: u8) -> Option<V> {
        let i = self
            .visits
            .iter()
            .position(|v| v.is_some_and(|v| v.button == button))?;
        if self.remaining_ticks != 0 {
            *self = Self::NEW;
            return None;
        }
        let previous = self.visits[i].take()?.previous;
        if let Some(Some(next)) = self.visits.get_mut(i + 1) {
            next.previous = previous;
            for j in i + 1..self.visits.len() {
                self.visits[j - 1] = self.visits[j].take();
            }
            return None;
        }
        Some(previous)
    }
}
