// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use super::*;

const MK3: bool = cfg!(feature = "launchpad-pro-mk3");
pub(super) const CLEAR: u8 = if MK3 { 60 } else { 89 };

impl NoteApp {
    #[inline(never)]
    pub(super) fn layout(&self) -> Layout<'static> {
        const BEBOP_DORIAN: usize = if PRO { 31 } else { 7 };
        let scale = if self.scale == BEBOP_DORIAN {
            &[0, 3, 4, 5, 7, 9, 10][..]
        } else {
            intervals(self.scale)
        };
        Layout {
            scale,
            base: 12 * self.chord_octave + self.root,
        }
    }

    #[inline(never)]
    pub(super) fn draw_chords(&self) {
        #[cfg(feature = "launchpad-pro")]
        self.chord_shift();
        if !MK3 {
            led::set_raw(BUTTONS[0], 0x50ff60);
        }
        for (button, limit) in [(BUTTONS[1], 8), (BUTTONS[2], 0)] {
            led::set_raw(
                button,
                if self.chord_octave == limit {
                    0xff5000
                } else {
                    0xff8848
                },
            );
        }
        self.paint_chords();
    }

    #[inline(never)]
    pub(super) fn paint_chords(&self) {
        let small = cfg!(feature = "launchpad-s-and-mini-common");
        led::set_raw(
            CLEAR,
            if self.grid.chord.clear {
                0xff0000
            } else if small {
                0x601000
            } else {
                0x003f4f
            },
        );
        self.grid.paint_chords(
            self.layout(),
            small,
            if MK3 { led::set_raw } else { led::set },
        );
    }

    pub(super) fn chord_controls(&mut self, event: SurfaceEvent) -> bool {
        let p = event.index;
        let down = event.pressed;
        if p == CLEAR {
            self.grid.chord.clear = down;
        } else if p == BUTTONS[1] || p == BUTTONS[2] {
            if down {
                self.chord_octave = if p == BUTTONS[1] {
                    (self.chord_octave + 1).min(8)
                } else {
                    self.chord_octave.saturating_sub(1)
                };
                self.draw_chords();
            }
            return true;
        } else {
            return BUTTONS[3..].contains(&p);
        }
        self.paint_chords();
        true
    }
}
