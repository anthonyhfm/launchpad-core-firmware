// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

#[path = "../src/sys/driver/launchpad-pro-mk3/map.rs"]
mod map;

#[path = "../src/sys/driver/launchpad-pro-mk3/led"]
mod led {
    pub const LED_COUNT: usize = 108;
    pub mod legacy;
}

mod runtime {
    #[derive(Default)]
    pub struct M0Link {
        pub ready: bool,
        pub led_tx_slots: u8,
        pub sent: Vec<(u8, u32)>,
        pub fail_at: Option<usize>,
    }

    impl M0Link {
        pub fn is_ready(&self) -> bool {
            self.ready
        }

        pub fn send_cmd_55(&mut self, index: u8, rgb: u32) -> bool {
            if self.fail_at == Some(self.sent.len()) {
                return false;
            }
            self.sent.push((index, rgb));
            true
        }
    }
}

use led::LED_COUNT;
use led::legacy::Leds;
use map::LED_REMAP;
use runtime::M0Link;

const COMMIT: (u8, u32) = (0xff, 0);
const RED: u32 = 0xfc0000;

fn assert_full_sync(leds: &mut Leds, link: &mut M0Link, expected: &[u32; LED_COUNT]) {
    link.ready = true;
    link.led_tx_slots = 10;
    let mut seen = [false; LED_COUNT];
    for remaining in (1..=LED_COUNT).rev().step_by(15) {
        leds.task(link);
        assert_eq!(link.sent.pop(), Some(COMMIT));
        assert_eq!(link.sent.len(), remaining.min(15));
        for (index, rgb) in link.sent.drain(..) {
            let i = index as usize;
            assert!(!seen[i]);
            seen[i] = true;
            assert_eq!(rgb, expected[i]);
        }
    }
    assert!(seen.into_iter().all(|sent| sent));
    assert_eq!(link.led_tx_slots, 2);
    leds.task(link);
    assert!(link.sent.is_empty());
}

#[test]
fn first_change_outranks_untouched_leds_on_startup() {
    let mut leds = Leds::new();
    let mut link = M0Link {
        ready: true,
        led_tx_slots: 2,
        ..Default::default()
    };
    leds.set_led(11, RED);
    leds.task(&mut link);
    assert_eq!(link.sent[0], (LED_REMAP[11], RED));
}

#[test]
fn reverted_changes_do_not_delay_a_pending_led() {
    let mut leds = Leds::new();
    let mut link = M0Link::default();
    assert_full_sync(&mut leds, &mut link, &[0; LED_COUNT]);

    leds.set_led(11, RED);
    for index in 12..=27 {
        leds.set_led(index, RED);
        leds.set_led(index, 0);
    }
    leds.task(&mut link);
    assert_eq!(link.sent, [(LED_REMAP[11], RED), COMMIT]);
}

#[test]
fn sends_newest_fifteen_first_and_defers_the_remainder() {
    let mut leds = Leds::new();
    let mut link = M0Link::default();
    assert_full_sync(&mut leds, &mut link, &[0; LED_COUNT]);

    for index in 11..=26 {
        leds.set_led(index, RED);
    }
    leds.task(&mut link);
    assert_eq!(link.sent.pop(), Some(COMMIT));
    assert!(
        link.sent
            .drain(..)
            .eq((12..=26).rev().map(|i| (LED_REMAP[i], RED)))
    );
    leds.task(&mut link);
    assert!(link.sent.is_empty());
    link.led_tx_slots = 2;
    leds.task(&mut link);
    assert_eq!(link.sent, [(LED_REMAP[11], RED), COMMIT]);
}

#[test]
fn failed_write_or_commit_and_disconnection_each_force_a_full_refresh() {
    let mut leds = Leds::new();
    let mut link = M0Link::default();
    let mut expected = [0; LED_COUNT];
    assert_full_sync(&mut leds, &mut link, &expected);

    for (fail_at, rgb) in [(1, RED), (2, 0)] {
        for index in [11, 12] {
            leds.set_led(index, rgb);
            expected[LED_REMAP[index as usize] as usize] = rgb;
        }
        link.fail_at = Some(fail_at);
        leds.task(&mut link);
        assert_eq!(link.sent.len(), fail_at);
        assert_eq!(link.led_tx_slots, 2);
        link.sent.clear();
        link.fail_at = None;
        assert_full_sync(&mut leds, &mut link, &expected);
    }

    link.ready = false;
    leds.set_led(13, RED);
    expected[LED_REMAP[13] as usize] = RED;
    leds.task(&mut link);
    assert!(link.sent.is_empty());
    assert_full_sync(&mut leds, &mut link, &expected);
}
