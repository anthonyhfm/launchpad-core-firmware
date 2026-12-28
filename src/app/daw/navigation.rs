// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use super::Page;

#[derive(Clone, Copy)]
pub(super) struct View {
    pub page: Page,
    pub layout: u8,
    pub subpage: u8,
    pub bank: Option<u8>,
}

#[derive(Clone, Copy)]
struct Visit {
    button: u8,
    previous: View,
}

pub(super) struct Navigation {
    visits: [Option<Visit>; 6],
    remaining_ms: u16,
}

impl Navigation {
    pub const NEW: Self = Self {
        visits: [None; 6],
        remaining_ms: 0,
    };

    pub fn tick(&mut self) {
        self.remaining_ms = self.remaining_ms.saturating_sub(1);
    }

    pub fn use_page(&mut self) {
        self.remaining_ms = 0;
    }

    pub fn enter(&mut self, button: u8, previous: View) {
        if let Some(slot) = self.visits.iter_mut().find(|v| v.is_none()) {
            *slot = Some(Visit { button, previous });
            self.remaining_ms = 350;
        }
    }

    pub fn release(&mut self, button: u8) -> Option<View> {
        let i = self
            .visits
            .iter()
            .position(|v| v.is_some_and(|v| v.button == button))?;
        if self.remaining_ms != 0 {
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
