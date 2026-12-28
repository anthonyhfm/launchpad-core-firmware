// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister
pub const UNIPOLAR: [u8; 8] = [0, 17, 34, 52, 70, 89, 108, 127];
pub const BIPOLAR: [u8; 8] = [0, 21, 42, 63, 64, 85, 106, 127];

#[derive(Clone, Copy)]
pub struct Fader {
    pub bipolar: bool,
    pub cc: u8,
    pub colour: u8,
    pub value: u8,
    start: u16,
    target: u8,
    elapsed: u16,
    duration: u16,
}

impl Fader {
    pub const fn new() -> Self {
        Self {
            bipolar: false,
            cc: 0,
            colour: 0,
            value: 0,
            start: 0,
            target: 0,
            elapsed: 0,
            duration: 0,
        }
    }

    #[inline(never)]
    pub(super) fn descriptor(&self, index: u8) -> [u8; 4] {
        [index, self.bipolar as u8, self.cc, self.colour]
    }

    pub fn moving(&self) -> bool {
        self.duration != 0
    }

    pub fn stop(&mut self) {
        self.duration = 0;
    }

    #[cfg_attr(feature = "components", inline(never))]
    pub fn press(&mut self, step: usize, velocity: u8) -> bool {
        let values = if self.bipolar { BIPOLAR } else { UNIPOLAR };
        self.start = self.position();
        self.target = values[step];
        self.elapsed = 0;
        if self.start == (self.target as u16) << 8 {
            // Between CC ticks the interpolated position can be ahead of
            // the last value. Finish that step on the next two-tick frame.
            self.duration = if self.value == self.target { 0 } else { 2 };
            return !self.moving();
        }

        // MK2 171 steps every 2 ms by max(1, floor(distance/10)).
        if cfg!(feature = "launchpad-mk2") {
            self.duration = (self.value.abs_diff(self.target) / 10).max(1) as u16;
        } else {
            self.duration = (20 + (127 - velocity.clamp(1, 127)) as u32 * 1980 / 126) as u16;
        }

        false
    }

    #[cfg(feature = "components")]
    pub fn press_custom(&mut self, step: usize, velocity: u8) -> bool {
        let immediate = self.press(step, velocity);
        // Keep the final CC on the same two-tick cadence as the rest of
        // the sweep so it cannot overwrite the previous CC's echo slot.
        self.duration = self.duration.next_multiple_of(2);
        immediate
    }

    #[cfg_attr(feature = "components", inline(never))]
    pub fn tick(&mut self) -> bool {
        if !self.moving() {
            return false;
        }

        if cfg!(feature = "launchpad-mk2") {
            self.elapsed ^= 1;
            if self.elapsed != 0 {
                return false;
            }
            let delta = self.duration as u8;
            self.value = if self.value < self.target {
                self.value.saturating_add(delta).min(self.target)
            } else {
                self.value.saturating_sub(delta).max(self.target)
            };
            if self.value == self.target {
                self.stop();
            }
            return true;
        }
        self.elapsed = self.elapsed.saturating_add(1);
        if self.elapsed < self.duration && self.elapsed % 2 != 0 {
            return false;
        }

        let next = (self.position() >> 8) as u8;
        if self.elapsed >= self.duration {
            self.stop();
        }

        let changed = next != self.value;
        self.value = next;
        changed
    }

    #[inline(never)]
    pub(super) fn position(&self) -> u16 {
        if cfg!(feature = "launchpad-mk2") || !self.moving() {
            return (self.value as u16) << 8;
        }

        (self.start as i32
            + (((self.target as i32) << 8) - self.start as i32)
                * self.elapsed.min(self.duration) as i32
                / self.duration as i32) as u16
    }

    pub fn animation_frame(&self) -> bool {
        self.elapsed % 2 == 0 || !self.moving()
    }

    #[inline(never)]
    pub fn render(&self, horizontal: bool, i: usize, physical: fn(u8) -> u8) {
        use crate::sys::led;
        let colour = led::novation_rgb(self.colour);
        let position = i32::from(self.position());
        for step in 0..8 {
            let index = if horizontal {
                (8 - i as u8) * 10 + step as u8 + 1
            } else {
                (step as u8 + 1) * 10 + i as u8 + 1
            };
            let brightness = self.brightness(position, step) as u16;
            let rgb = if cfg!(feature = "launchpad-mk2") {
                if brightness == 0 { [0; 3] } else { colour }
            } else {
                colour.map(|c| (c as u16 * brightness / 255) as u8)
            };
            led::daw_raw(physical(index), rgb, None, false);
        }
    }

    #[inline(never)]
    pub fn brightness(&self, position: i32, step: usize) -> u8 {
        if self.colour == 0 {
            return 0;
        }

        if cfg!(feature = "launchpad-mk2") {
            let lit = if !self.bipolar {
                self.value != 0 && self.value >= UNIPOLAR[step]
            } else if (63..=64).contains(&self.value) {
                matches!(step, 3 | 4)
            } else if self.value < 63 {
                step <= 3 && self.value <= BIPOLAR[step]
            } else {
                step >= 4 && self.value >= BIPOLAR[step]
            };
            return if lit { 255 } else { 0 };
        }
        let (low, high) = if self.bipolar {
            const LOWER_STOP: [usize; 8] = [0, 1, 2, 4, 2, 4, 5, 6];
            let i = LOWER_STOP[step];
            (BIPOLAR[i], BIPOLAR[i + 1])
        } else if step == 0 {
            (0, 1)
        } else {
            (UNIPOLAR[step - 1], UNIPOLAR[step])
        };
        let level = ((position - ((low as i32) << 8)) * 255 / (((high - low) as i32) << 8))
            .clamp(0, 255) as u8;
        if self.bipolar && step < 4 {
            255 - level
        } else {
            level
        }
    }
}

#[derive(Clone, Copy)]
pub struct Bank {
    pub horizontal: bool,
    pub faders: [Fader; 8],
}

pub fn indices(mut mask: u8) -> impl Iterator<Item = usize> {
    core::iter::from_fn(move || {
        if mask == 0 {
            return None;
        }
        let i = mask.trailing_zeros() as usize;
        mask &= mask - 1;
        Some(i)
    })
}

impl Bank {
    #[inline(never)]
    pub fn render(&self, mask: u8, physical: fn(u8) -> u8) {
        for i in indices(mask) {
            self.faders[i].render(self.horizontal, i, physical);
        }
    }

    pub const fn new() -> Self {
        Self {
            horizontal: false,
            faders: [Fader::new(); 8],
        }
    }

    #[inline(never)]
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    #[inline(never)]
    pub fn stop(&mut self) {
        for f in &mut self.faders {
            f.stop();
        }
    }
}

#[cfg(all(test, not(feature = "launchpad-mk2")))]
#[test]
fn bipolar_brightness_matches_interpolation_between_stops() {
    let lit = [0x0f, 0x0e, 0x0c, 0x18, 0x18, 0x30, 0x70, 0xf0];
    let mut fader = Fader::new();
    fader.bipolar = true;
    fader.colour = 1;
    for (i, pair) in BIPOLAR.windows(2).enumerate() {
        let start = i32::from(pair[0]) << 8;
        let end = i32::from(pair[1]) << 8;
        for step in 0..8 {
            let at = |stop: usize| if lit[stop] & (1 << step) == 0 { 0 } else { 255 };
            for position in start..=end {
                let expected = at(i) + (at(i + 1) - at(i)) * (position - start) / (end - start);
                assert_eq!(
                    fader.brightness(position, step),
                    expected as u8,
                    "{position}, {step}"
                );
            }
        }
    }
}
