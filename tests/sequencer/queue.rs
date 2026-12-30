// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

#[path = "../../src/sys/driver/common/din/queue.rs"]
mod queue;
use queue::{Rx, Tx};

#[test]
fn realtime_and_running_status() {
    let mut rx = Rx::NEW;
    for b in [0x93, 0xf8, 60, 0xfa, 62, 64, 0xfb, 0, 0xfc, 0xfe, 65, 123] {
        rx.ingest(b);
    }
    assert_eq!(
        std::iter::from_fn(|| rx.read()).collect::<Vec<_>>(),
        [
            [0xf8, 0, 0],
            [0xfa, 0, 0],
            [0x93, 60, 62],
            [0xfb, 0, 0],
            [0x93, 64, 0],
            [0xfc, 0, 0],
            [0x93, 65, 123]
        ]
    );
}

#[test]
fn controller_and_sysex_cancel_status() {
    let mut rx = Rx::NEW;
    for b in [
        0x91, 60, 0xb0, 123, 0, 120, 0, 0x92, 64, 0xf0, 100, 0xf8, 99, 0xf7, 1, 2, 0x83, 72, 1,
    ] {
        rx.ingest(b);
    }
    assert_eq!(rx.read(), Some([0xf8, 0, 0]));
    assert_eq!(rx.read(), Some([0x83, 72, 1]));
    assert_eq!(rx.read(), None);
}

#[test]
fn recover_from_lost_input() {
    let mut rx = Rx::NEW;
    for _ in 0..4 {
        rx.ingest(0x90);
        for n in 0..9 {
            rx.ingest(n);
            rx.ingest(80);
        }
        for n in 0..8 {
            assert_eq!(rx.read(), Some([0x90, n, 80]));
        }
        assert_eq!(rx.read(), Some([0xff, 0, 0]));
        rx.ingest(72);
        rx.ingest(64);
        assert_eq!(rx.read(), None);
        rx.ingest(0x90);
        rx.ingest(76);
        rx.reset();
        rx.ingest(90);
        assert_eq!(rx.read(), Some([0xff, 0, 0]));
        assert_eq!(rx.read(), None);
    }
}

#[test]
fn realtime_can_interrupt_tx() {
    let mut tx = Tx::NEW;
    for n in 0..512 {
        let n = (n & 127) as u8;
        tx.send(&[0x90, n, 83]);
        assert_eq!(tx.next(), Some(0x90));
        tx.send(&[0xfa]);
        tx.send(&[0xf8]);
        assert_eq!(tx.next(), Some(0xfa));
        assert_eq!(tx.next(), Some(0xf8));
        assert_eq!(tx.next(), Some(n));
        assert_eq!(tx.next(), Some(83));
        assert_eq!(tx.next(), None);
    }
    for _ in 0..16 {
        tx.send(&[0xf8]);
    }
    tx.send(&[0xfc]);
    assert_eq!(std::iter::from_fn(|| tx.next()).last(), Some(0xfc));
}

#[test]
fn tx_overload_preserves_complete_messages_and_releases() {
    let mut tx = Tx::NEW;
    for _ in 0..512 {
        tx.send(&[0x9f, 72, 127]);
    }
    tx.send(&[0x8f, 72, 0]);
    tx.send(&[0x82, 65, 0]);
    tx.send(&[0x92, 66, 0]);
    let bytes = std::iter::from_fn(|| tx.next()).collect::<Vec<_>>();
    let (burst, recovery) = bytes.split_at(bytes.len() - 6);
    assert_eq!(burst.len() % 3, 0);
    assert!(burst.len() >= 64 * 3);
    assert!(burst.chunks(3).all(|p| p == [0x9f, 72, 127]));
    assert_eq!(recovery, [0xb2, 123, 0, 0xbf, 123, 0]);
    tx.send(&[0x94, 63, 64]);
    assert_eq!(
        std::iter::from_fn(|| tx.next()).collect::<Vec<_>>(),
        [0x94, 63, 64]
    );
}

#[test]
#[cfg(feature = "launchpad-pro-mk3")]
fn mixed_channel_message_lengths() {
    let mut tx = Tx::NEW;
    tx.send(&[0xc0, 64]);
    tx.send(&[0xd7, 85]);
    tx.send(&[0xb2, 1, 45]);
    tx.send(&[0xa6, 48, 101]);
    tx.send(&[0xc1, 66]);
    tx.send(&[0x91, 40, 100]);
    tx.send(&[0xf0, 0, 0xf7]);
    assert_eq!(tx.next(), Some(0xc0));
    tx.send(&[0xf8]);
    assert_eq!(
        std::iter::from_fn(|| tx.next()).collect::<Vec<_>>(),
        [
            0xf8, 64, 0xd7, 85, 0xb2, 1, 45, 0xa6, 48, 101, 0xc1, 66, 0x91, 40, 100
        ]
    );
}
