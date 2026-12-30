// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

#![allow(dead_code)]

#[path = "../src/app/events.rs"]
pub mod events;
#[path = "../src/sys/midi.rs"]
pub mod transport;
mod app {
    pub use crate::events::*;
    pub use crate::transport::MidiPort;
}
mod sys {
    pub use crate::transport as midi;
}
#[path = "../src/sys/driver/common/usb/control.rs"]
mod control;
#[path = "../src/sys/driver/common/usb/descriptors.rs"]
mod descriptors;
#[cfg(components_keyboard)]
#[path = "../src/sys/driver/common/usb/keyboard.rs"]
mod keyboard;
#[path = "../src/sys/driver/common/usb/midi.rs"]
mod midi;
#[path = "../src/sys/driver/common/usb/queues.rs"]
mod queues;

#[derive(Copy, Clone)]
pub struct UsbDeviceConfig {
    pub vendor_id: u16,
    pub product_id: u16,
    pub bcd_device: u16,
    pub ep0_max_packet_size: u8,
    pub max_power_ma: u16,
    pub manufacturer: &'static str,
    pub product: &'static str,
    pub serial_number: &'static str,
    pub port1_name: &'static str,
    pub port2_name: &'static str,
    pub use_ep2_for_out: bool,
}

static CONFIG: UsbDeviceConfig = UsbDeviceConfig {
    vendor_id: 0x1235,
    product_id: 0x0103,
    bcd_device: 0x0200,
    ep0_max_packet_size: 64,
    max_power_ma: 500,
    manufacturer: "CoreFW",
    product: "USB regression",
    serial_number: "test",
    port1_name: "DAW",
    port2_name: "MIDI",
    use_ep2_for_out: false,
};
static CONFIG_EP0_8: UsbDeviceConfig = UsbDeviceConfig {
    ep0_max_packet_size: 8,
    ..CONFIG
};

fn assert_idle(state: &mut control::ControlState) {
    assert_eq!(state.pending_address, None);
    assert!(state.tx_data.is_null());
    assert_eq!(state.tx_len, 0);
    assert_eq!(state.tx_pos, 0);
    assert!(!state.tx_zlp);
    assert!(control::next_ep0_chunk(state).is_none());
}

#[test]
fn set_address_zero_and_127_remain_pending_until_status_completion() {
    let mut state = control::ControlState::new();
    assert_idle(&mut state);
    state.init(&CONFIG);
    for address in [0, 127] {
        assert!(matches!(
            control::handle_setup(&mut state, [0, 5, address, 0, 0, 0, 0, 0]),
            control::SetupAction::StatusIn
        ));
        assert_eq!(state.pending_address, Some(address));
        assert_eq!(state.pending_address.take(), Some(address));
        assert_eq!(state.pending_address.take(), None);
        assert_idle(&mut state);
    }
}

#[test]
fn set_address_rejects_128_and_malformed_fields() {
    let mut state = control::ControlState::new();
    state.init(&CONFIG);
    for setup in [
        [0, 5, 128, 0, 0, 0, 0, 0],
        [0, 5, 0, 1, 0, 0, 0, 0],
        [1, 5, 42, 0, 0, 0, 0, 0],
        [2, 5, 42, 0, 0, 0, 0, 0],
        [0x80, 5, 42, 0, 0, 0, 0, 0],
        [0x20, 5, 42, 0, 0, 0, 0, 0],
        [0x40, 5, 42, 0, 0, 0, 0, 0],
        [0, 5, 42, 0, 1, 0, 0, 0],
        [0, 5, 42, 0, 0, 1, 0, 0],
        [0, 5, 42, 0, 0, 0, 1, 0],
        [0, 5, 42, 0, 0, 0, 0, 1],
    ] {
        state.pending_address = Some(17);
        assert!(
            matches!(
                control::handle_setup(&mut state, setup),
                control::SetupAction::Stall
            ),
            "accepted malformed SET_ADDRESS: {setup:?}"
        );
        assert_idle(&mut state);
    }
    assert!(matches!(
        control::handle_setup(&mut state, [0, 9, 1, 0, 0, 0, 0, 0]),
        control::SetupAction::ConfigurationChanged(1)
    ));
    assert!(matches!(
        control::handle_setup(&mut state, [0, 5, 42, 0, 0, 0, 0, 0]),
        control::SetupAction::Stall
    ));
    assert_idle(&mut state);
}

#[test]
fn every_setup_discards_old_address_and_transfer_including_zlp() {
    let mut state = control::ControlState::new();
    state.init(&CONFIG);
    for setup in [
        [0, 1, 0, 0, 0, 0, 0, 0],
        [0, 0xff, 0, 0, 0, 0, 0, 0],
        [0x40, 1, 0, 0, 0, 0, 0, 0],
    ] {
        let data = state.config_desc.as_ptr();
        control::start_control_read(&mut state, data, 64, 128);
        assert!(state.tx_zlp);
        state.pending_address = Some(42);
        control::handle_setup(&mut state, setup);
        assert_idle(&mut state);
    }

    control::handle_setup(&mut state, [0x80, 6, 0, 2, 0, 0, 255, 0]);
    state.pending_address = Some(127);
    assert!(matches!(
        control::handle_setup(&mut state, [0x80, 8, 0, 0, 0, 0, 1, 0]),
        control::SetupAction::SendPacket { len: 1, .. }
    ));
    assert_eq!(state.pending_address, None);
    assert_eq!(state.tx_len, 1);
    assert!(control::next_ep0_chunk(&mut state).is_none());

    state.cfg = None;
    state.pending_address = Some(0);
    state.tx_zlp = true;
    assert!(matches!(
        control::handle_setup(&mut state, [0; 8]),
        control::SetupAction::Stall
    ));
    assert_idle(&mut state);
}

#[test]
fn enumeration_restarts_after_reset_with_runtime_descriptors() {
    for cfg in [&CONFIG, &CONFIG_EP0_8] {
        let mut state = control::ControlState::new();
        state.init(cfg);
        control::handle_setup(&mut state, [0, 5, 42, 0, 0, 0, 0, 0]);
        state.init(cfg);
        assert_idle(&mut state);
        control::handle_setup(&mut state, [0, 9, 1, 0, 0, 0, 0, 0]);
        control::handle_setup(&mut state, [0x80, 6, 0, 2, 0, 0, 255, 0]);
        assert!(state.tx_pos < state.tx_len);
        state.init(cfg);
        assert_eq!(state.configuration, 0);
        assert_idle(&mut state);

        let control::SetupAction::SendPacket { data, len } =
            control::handle_setup(&mut state, [0x80, 6, 0, 2, 0, 0, 255, 0])
        else {
            panic!("configuration descriptor unavailable after reset")
        };
        assert_eq!(data, state.config_desc.as_ptr());
        assert_eq!(len, cfg.ep0_max_packet_size as usize);
        let mut received = unsafe { core::slice::from_raw_parts(data, len) }.to_vec();
        while let Some((data, len)) = control::next_ep0_chunk(&mut state) {
            assert!(len <= cfg.ep0_max_packet_size as usize);
            received.extend_from_slice(unsafe { core::slice::from_raw_parts(data, len) });
        }
        assert_eq!(received.as_slice(), state.config_desc.as_slice());
        assert_eq!(received.len(), descriptors::CONFIG_DESCRIPTOR_LEN);
        assert!(matches!(
            control::handle_setup(&mut state, [0, 5, 0, 0, 0, 0, 0, 0]),
            control::SetupAction::StatusIn
        ));
        assert_eq!(state.pending_address.take(), Some(0));
        assert!(matches!(
            control::handle_setup(&mut state, [0, 9, 1, 0, 0, 0, 0, 0]),
            control::SetupAction::ConfigurationChanged(1)
        ));
    }
}

#[cfg(feature = "pma-raw-rx")]
#[test]
fn raw_out_reserves_a_whole_transfer_and_resumes_once_across_wrap() {
    let mut q = queues::UsbQueues::new();
    let mut receiver = midi::SysexReceiver::new();
    q.receive_packet([].into_iter());
    assert!(!q.rx_ready());
    for round in 0..3 {
        for i in 0..16 {
            assert!(q.can_receive_packet());
            q.receive_packet([[round * 16 + i; 4]; 16].into_iter());
        }
        assert!(!q.can_receive_packet());
        for i in 0..256 {
            let (packet, resume) = q.pop_rx(&mut receiver).unwrap();
            assert_eq!(packet.data, [round * 16 + (i / 16) as u8; 4]);
            assert_eq!(resume, i == 15);
            assert_eq!(q.can_receive_packet(), i >= 15);
        }
        assert!(!q.rx_ready());
    }

    // A short transfer may leave fewer than 16 free slots too.
    for _ in 0..15 {
        q.receive_packet([[0; 4]; 16].into_iter());
    }
    q.receive_packet([[9, 0x90, 60, 127]].into_iter());
    assert!(!q.can_receive_packet());
    assert!(q.pop_rx(&mut receiver).unwrap().1);
    q.receive_packet([[0; 4]; 16].into_iter());
    assert!(!q.can_receive_packet());
    q.clear();
    assert!(q.can_receive_packet());
    assert!(!q.rx_ready());
}

#[cfg(feature = "pma-raw-rx")]
#[test]
fn project_save_services_standalone_midi_without_bypassing_sysex_or_daw() {
    let mut q = queues::UsbQueues::new();
    let mut receiver = midi::SysexReceiver::new();
    let packets = [
        [0x1f, 0xfa, 0, 0],
        [0x1f, 0xf8, 0, 0],
        [0x19, 0x90, 60, 127],
        [0x14, 0xf0, 0, 32],
        [0x16, 41, 0xf7, 0],
        [0x0b, 0xb0, 93, 127],
        [0x18, 0x80, 60, 0],
    ];
    assert!(!q.performance_ready());
    q.receive_packet(packets.into_iter());
    for (i, packet) in packets.into_iter().enumerate() {
        assert_eq!(q.performance_ready(), i < 3 || i == 6);
        assert_eq!(q.pop_rx(&mut receiver).unwrap().0.data, packet);
    }
    assert!(!q.performance_ready());
}

#[cfg(feature = "pma-raw-rx")]
#[test]
fn raw_out_keeps_wire_order_and_discards_partial_frames_on_reset() {
    let mut q = queues::UsbQueues::new();
    let mut receiver = midi::SysexReceiver::new();
    let mut messages = Vec::new();
    let mut drain = |q: &mut queues::UsbQueues| {
        while let Some((packet, _)) = q.pop_rx(&mut receiver) {
            let mut note = None;
            midi::parse_usb_midi_packet(
                &packet.data,
                &mut receiver,
                &mut |event| {
                    note = Some(event);
                    true
                },
                &mut |port, data| {
                    messages.push((port, data.to_vec()));
                    true
                },
            );
            if let Some(event) = note {
                messages.push((event.port, vec![event.status, event.data1, event.data2]));
            }
        }
    };
    q.receive_packet([[4, 0xf0, 1, 2], [0x14, 0xf0, 3, 4]].into_iter());
    drain(&mut q);
    q.receive_packet([[9, 0x90, 60, 127]].into_iter());
    assert!(q.midi_tx.push(midi::UsbMidiPacket::empty()));
    q.clear();
    assert!(q.midi_tx.is_empty());
    q.receive_packet([[5, 0xf7, 0, 0], [0x15, 0xf7, 0, 0]].into_iter());
    q.receive_packet([[4, 0xf0, 0x7d, 1], [0x19, 0x90, 61, 127], [5, 0xf7, 0, 0]].into_iter());
    drain(&mut q);

    // One 600-byte frame per cable, interleaved over multiple ring wraps.
    for i in 0..200 {
        for cable in 0..3 {
            let cin = if i == 199 { 7 } else { 4 };
            let first = if i == 0 { 0xf0 } else { cable };
            let last = if i == 199 { 0xf7 } else { cable };
            q.receive_packet([[cable << 4 | cin, first, cable, last]].into_iter());
        }
        drain(&mut q);
    }
    assert_eq!(messages.len(), 5);
    assert_eq!(
        messages[0],
        (transport::MidiPort::Midi, vec![0x90, 61, 127])
    );
    assert_eq!(
        messages[1],
        (transport::MidiPort::Daw, vec![0xf0, 0x7d, 1, 0xf7])
    );
    for (cable, (port, data)) in messages[2..].iter().enumerate() {
        assert_eq!(*port as usize, cable);
        assert_eq!(data.len(), 600);
        assert_eq!((data[0], data[599]), (0xf0, 0xf7));
        assert_eq!(data[1..599], [cable as u8; 598]);
    }
}

#[cfg(not(feature = "pma-raw-rx"))]
#[test]
fn full_midi_queues_clear_and_accept_only_the_new_session() {
    let mut q = queues::UsbQueues::new();
    let mut event = app::MidiEvent {
        port: transport::MidiPort::Daw,
        status: 0x90,
        data1: 60,
        data2: 127,
    };
    for _ in 0..2 {
        while q.midi_rx.push(event) {}
        while q.sysex_rx.push_frame(transport::MidiPort::Daw, &[]) {}
        while q.midi_tx.push(midi::UsbMidiPacket::empty()) {}
        assert_eq!(q.midi_rx.free_space(), 0);
        assert_eq!(q.sysex_rx.free_space(), 0);
        assert_eq!(q.midi_tx.free_space(), 0);
        q.clear();
        q.clear();
        assert!(q.midi_rx.pop().is_none());
        assert!(q.sysex_rx.pop().is_none());
        assert!(q.midi_tx.pop().is_none());
        assert_eq!(q.midi_rx.free_space(), queues::MIDI_RX_QUEUE_SIZE - 1);
        assert_eq!(q.sysex_rx.free_space(), queues::SYSEX_RX_QUEUE_SIZE - 1);
        assert_eq!(q.midi_tx.free_space(), queues::MIDI_TX_QUEUE_SIZE - 1);

        event.data1 = 61;
        let mut message = midi::SysexMessage::empty();
        message.len = 3;
        message.data[..3].copy_from_slice(&[0xf0, 0x7d, 0xf7]);
        let packet = midi::UsbMidiPacket {
            data: [9, 0x90, 61, 127],
        };
        for _ in 0..queues::MIDI_RX_QUEUE_SIZE + 1 {
            assert!(q.midi_rx.push(event));
            assert_eq!(q.midi_rx.pop().unwrap().data1, 61);
            assert!(
                q.sysex_rx
                    .push_frame(message.port, &message.data[..message.len])
            );
            let received = q.sysex_rx.pop().unwrap();
            assert_eq!(&received.data[..received.len], &[0xf0, 0x7d, 0xf7]);
            assert!(q.midi_tx.push(packet));
            assert_eq!(q.midi_tx.pop().unwrap().data, packet.data);
        }
    }
}

#[cfg(not(feature = "pma-raw-rx"))]
#[test]
fn interrupted_sysex_cannot_cross_a_usb_reset() {
    let mut receiver = midi::SysexReceiver::new();
    let mut q = queues::UsbQueues::new();
    let mut messages = Vec::new();
    midi::parse_usb_midi_packet(
        &[0x14, 0xf0, 0x01, 0x02],
        &mut receiver,
        &mut |_| true,
        &mut |port, data| {
            messages.push((port, data.to_vec()));
            true
        },
    );
    assert!(q.midi_rx.push(app::MidiEvent {
        port: transport::MidiPort::Midi,
        status: 0x90,
        data1: 60,
        data2: 127,
    }));
    assert!(q.sysex_rx.push_frame(transport::MidiPort::Daw, &[]));
    assert!(q.midi_tx.push(midi::UsbMidiPacket::empty()));
    q.clear();
    receiver.reset();
    assert!(q.midi_rx.pop().is_none());
    assert!(q.sysex_rx.pop().is_none());
    assert!(q.midi_tx.pop().is_none());
    midi::parse_usb_midi_packet(
        &[0x16, 0x03, 0xf7, 0],
        &mut receiver,
        &mut |_| true,
        &mut |port, data| {
            messages.push((port, data.to_vec()));
            true
        },
    );
    assert!(messages.is_empty());
    midi::parse_usb_midi_packet(
        &[0x07, 0xf0, 0x7d, 0xf7],
        &mut receiver,
        &mut |_| true,
        &mut |port, data| {
            messages.push((port, data.to_vec()));
            true
        },
    );
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].0, transport::MidiPort::Daw);
    assert_eq!(&messages[0].1, &[0xf0, 0x7d, 0xf7]);
}

#[test]
fn reset_discards_partial_sysex_on_every_cable() {
    let mut receiver = midi::SysexReceiver::new();
    let mut messages = Vec::new();
    for cable in 0u8..3 {
        midi::parse_usb_midi_packet(
            &[cable << 4 | 0x04, 0xf0, 0x7d, cable],
            &mut receiver,
            &mut |_| true,
            &mut |port, data| {
                messages.push((port, data.to_vec()));
                true
            },
        );
    }
    receiver.reset();
    for cable in 0u8..3 {
        midi::parse_usb_midi_packet(
            &[cable << 4 | 0x06, 0x11, 0xf7, 0],
            &mut receiver,
            &mut |_| true,
            &mut |port, data| {
                messages.push((port, data.to_vec()));
                true
            },
        );
    }
    assert!(messages.is_empty());
    for cable in 0u8..3 {
        midi::parse_usb_midi_packet(
            &[cable << 4 | 0x04, 0xf0, 0x7d, cable],
            &mut receiver,
            &mut |_| true,
            &mut |port, data| {
                messages.push((port, data.to_vec()));
                true
            },
        );
    }
    for cable in 0u8..3 {
        midi::parse_usb_midi_packet(
            &[cable << 4 | 0x05, 0xf7, 0, 0],
            &mut receiver,
            &mut |_| true,
            &mut |port, data| {
                messages.push((port, data.to_vec()));
                true
            },
        );
    }
    assert_eq!(messages.len(), 3);
    for (index, port) in [
        transport::MidiPort::Daw,
        transport::MidiPort::Midi,
        transport::MidiPort::Din,
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(messages[index].0, port);
        assert_eq!(&messages[index].1, &[0xf0, 0x7d, index as u8, 0xf7]);
    }
}

#[test]
fn short_messages_fit_one_event_and_zero_unused_bytes() {
    let mut out = [midi::UsbMidiPacket::empty(); 1];
    for (status, cin, len) in [
        (0x8f, 8, 3),
        (0x90, 9, 3),
        (0xa3, 10, 3),
        (0xb4, 11, 3),
        (0xc1, 12, 2),
        (0xdf, 13, 2),
        (0xe0, 14, 3),
        (0xf1, 2, 2),
        (0xf2, 3, 3),
        (0xf3, 2, 2),
        (0xf6, 5, 1),
        (0xf8, 15, 1),
    ] {
        let data = [status, 45, 99];
        assert!(midi::encode_usb_midi_packets(1, &data[..len - 1], &mut out).is_err());
        assert_eq!(
            midi::encode_usb_midi_packets(1, &data[..len], &mut out),
            Ok(1)
        );
        let mut expected = [0x10 | cin, 0, 0, 0];
        expected[1..=len].copy_from_slice(&data[..len]);
        assert_eq!(out[0].data, expected);
    }
}

#[cfg(corefs)]
#[test]
fn palette_reply_fits_one_usb_queue_submission() {
    let mut reply = [23; 134];
    reply[..5].copy_from_slice(&[0xf0, 0x52, 0, 1, 0]);
    reply[133] = 0xf7;
    let mut out = [midi::UsbMidiPacket::empty(); midi::MIDI_TX_MAX_PACKET_COUNT];
    let count = midi::encode_usb_midi_packets(1, &reply, &mut out).unwrap();
    assert_eq!(count, 45);
    assert!(count < queues::MIDI_TX_QUEUE_SIZE);
    assert_eq!(out[44].data, [0x16, 23, 0xf7, 0]);
}

#[cfg(feature = "components")]
#[test]
fn midi_out_waits_for_a_full_packet_of_space_in_both_queues() {
    use queues::USB_EVENTS_PER_PACKET;
    let mut q = queues::UsbQueues::new();
    let event = app::MidiEvent {
        port: transport::MidiPort::Daw,
        status: 0x90,
        data1: 60,
        data2: 127,
    };
    while q.midi_rx.free_space() > USB_EVENTS_PER_PACKET {
        assert!(q.midi_rx.push(event));
    }
    // The second packet wraps the ring. SysEx pressure can outlast MIDI pressure.
    for block_sysex in [false, true] {
        assert!(q.can_receive_packet(0));
        for _ in 0..USB_EVENTS_PER_PACKET {
            assert!(q.midi_rx.push(event));
        }
        assert_eq!(q.midi_rx.free_space(), 0);
        if block_sysex {
            while q.sysex_rx.free_space() >= USB_EVENTS_PER_PACKET {
                assert!(q.sysex_rx.push_frame(event.port, &[0xf0, 0xf7]));
            }
        }
        for _ in 0..USB_EVENTS_PER_PACKET {
            assert!(!q.can_receive_packet(0));
            q.midi_rx.pop().unwrap();
        }
        if block_sysex {
            assert!(!q.can_receive_packet(0));
            q.sysex_rx.pop().unwrap();
        }
        assert!(q.can_receive_packet(0));
    }
}

#[cfg(feature = "components")]
#[test]
fn sysex_out_reserves_all_partial_cables_and_a_full_packet() {
    use transport::MidiPort::{Daw, Din, Midi};
    let mut q = queues::UsbQueues::new();
    let mut rx = midi::SysexReceiver::new();
    for (cable, len) in [(0, 597), (1, 957), (2, 597)] {
        for offset in 0..len / 3 {
            let start = if offset == 0 { 0xf0 } else { 1 };
            midi::parse_usb_midi_packet(
                &[cable * 16 + 4, start, 1, 1],
                &mut rx,
                &mut |_| false,
                &mut |_, _| panic!("unfinished frame"),
            );
        }
    }
    assert_eq!(rx.pending_bytes(), 2151);
    assert!(q.sysex_rx.push_frame(Daw, &[0; 202]));
    assert!(!q.can_receive_packet(rx.pending_bytes()));
    q.sysex_rx.pop().unwrap();
    assert!(q.sysex_rx.push_frame(Daw, &[0; 201]));
    assert!(q.can_receive_packet(rx.pending_bytes()));
    for i in 0..16 {
        let start = if i < 3 { 1 } else { 0xf0 };
        midi::parse_usb_midi_packet(
            &[i % 3 * 16 + 7, start, 1, 0xf7],
            &mut rx,
            &mut |_| false,
            &mut |port, frame| {
                assert!(q.sysex_rx.push_frame(port, frame));
                true
            },
        );
    }
    assert_eq!(rx.pending_bytes(), 0);
    assert!(!q.can_receive_packet(0));
    q.sysex_rx.pop().unwrap();
    assert!(!q.can_receive_packet(0));
    for i in 0..16 {
        let msg = q.sysex_rx.pop().unwrap();
        assert_eq!(msg.port, [Daw, Midi, Din][i % 3]);
        assert_eq!(msg.len, [600, 960, 600].get(i).copied().unwrap_or(3));
        assert_eq!(q.can_receive_packet(0), i >= 11);
    }
}

#[cfg(feature = "components")]
#[test]
fn sysex_queue_preserves_frames_across_wrap_overflow_and_reset() {
    use transport::MidiPort::{Daw, Midi};
    let mut q = queues::UsbQueues::new();
    for _ in 0..4 {
        assert!(q.sysex_rx.push_frame(Daw, &[9; 600]));
    }
    assert!(!q.sysex_rx.push_frame(Midi, &[1]));
    q.clear();
    assert!(q.sysex_rx.push_frame(Midi, &[1; 960]));
    assert!(q.sysex_rx.push_frame(Midi, &[2; 960]));
    assert!(!q.sysex_rx.push_frame(Daw, &[3; 481]));
    assert!(q.sysex_rx.push_frame(Daw, &[3; 400]));
    assert_eq!(q.sysex_rx.pop().unwrap().data, [1; 960]);
    assert!(q.sysex_rx.push_frame(Midi, &[4; 960]));
    for (port, n, byte) in [(Midi, 960, 2), (Daw, 400, 3), (Midi, 960, 4)] {
        let msg = q.sysex_rx.pop().unwrap();
        assert_eq!((msg.port, msg.len), (port, n));
        assert!(msg.data[..n].iter().all(|&b| b == byte));
    }
    assert!(q.sysex_rx.pop().is_none());
}

#[cfg(feature = "components")]
#[test]
fn long_sysex_uses_continuations_until_the_last_usb_packet() {
    for size in [176, 729, 958, 959, 960] {
        let mut frame = vec![37; size];
        frame[0] = 0xf0;
        frame[size - 1] = 0xf7;
        let mut rest = &frame[..];
        let mut batch = [midi::UsbMidiPacket::empty(); 16];
        let mut rx = midi::SysexReceiver::new();
        let mut count = 0;
        while !rest.is_empty() {
            let n = midi::sysex_batch(0x10, rest, &mut batch);
            for packet in &batch[..n] {
                let take = rest.len().min(3);
                let cin = if rest.len() > 3 { 4 } else { 4 + take as u8 };
                assert_eq!(packet.data[0], 0x10 | cin);
                midi::parse_usb_midi_packet(
                    &packet.data,
                    &mut rx,
                    &mut |_| false,
                    &mut |port, data| {
                        assert_eq!(port, transport::MidiPort::Midi);
                        assert_eq!(data, frame);
                        count += 1;
                        true
                    },
                );
                rest = &rest[take..];
            }
        }
        assert_eq!(count, 1);
    }
}

#[cfg(components_keyboard)]
#[test]
fn keyboard_enumerates_beside_midi_and_resets_held_keys() {
    use control::{SetupAction, handle_setup};
    let mut state = control::ControlState::new();
    state.init(&CONFIG);
    let config = &state.config_desc;
    assert_eq!(u16::from_le_bytes([config[2], config[3]]), 158);
    assert_eq!(config[4], 3);
    assert_eq!(config[105], 1);
    assert_eq!(config[120], 0x81);
    assert_eq!(&config[133..142], &[9, 4, 2, 0, 1, 3, 0, 0, 0]);
    assert_eq!(&config[151..], &[7, 5, 0x82, 3, 8, 0, 1]);
    let hid = config[142..151].to_vec();
    assert_eq!(hid[7] as usize, keyboard::REPORT_DESCRIPTOR.len());
    for (kind, expected) in [(0x21, hid.as_slice()), (0x22, keyboard::REPORT_DESCRIPTOR)] {
        for size in [4, 255] {
            let SetupAction::SendPacket { data, len } =
                handle_setup(&mut state, [0x81, 6, 0, kind, 2, 0, size, 0])
            else {
                panic!()
            };
            assert_eq!(
                unsafe { core::slice::from_raw_parts(data, len) },
                &expected[..expected.len().min(size as usize)]
            );
        }
        assert!(matches!(
            handle_setup(&mut state, [0x81, 6, 0, kind, 1, 0, 255, 0]),
            SetupAction::Stall
        ));
    }
    let idle = [0x21, 10, 0, 2, 2, 0, 0, 0];
    assert!(matches!(handle_setup(&mut state, idle), SetupAction::Stall));
    handle_setup(&mut state, [0, 9, 1, 0, 0, 0, 0, 0]);
    assert!(matches!(
        handle_setup(&mut state, idle),
        SetupAction::StatusIn
    ));
    assert!(matches!(
        handle_setup(&mut state, [0x21, 10, 1, 2, 2, 0, 0, 0]),
        SetupAction::Stall
    ));
    assert!(matches!(
        handle_setup(&mut state, [0xa1, 2, 0, 0, 2, 0, 1, 0]),
        SetupAction::SendPacket { len: 1, .. }
    ));
    assert_eq!(state.control_buf[0], 2);
    for _ in 0..7 {
        assert_eq!(state.keyboard.tick(true), None);
    }
    assert_eq!(state.keyboard.tick(true), Some([0; 8]));
    for reset in [false, true] {
        state.keyboard.key(0, 6, 8, true);
        assert!(matches!(
            handle_setup(&mut state, [0xa1, 1, 0, 1, 2, 0, 8, 0]),
            SetupAction::SendPacket { len: 8, .. }
        ));
        assert_eq!(&state.control_buf[..8], &[8, 0, 6, 0, 0, 0, 0, 0]);
        if reset {
            state.init(&CONFIG);
        } else {
            handle_setup(&mut state, [0, 9, 0, 0, 0, 0, 0, 0]);
        }
        assert_eq!(state.keyboard.report, [0; 8]);
        assert_eq!(state.keyboard.idle, 0);
        assert_eq!(state.keyboard.tick(true), None);
        handle_setup(&mut state, [0, 9, 1, 0, 0, 0, 0, 0]);
    }
}

#[cfg(components_keyboard)]
#[test]
fn keyboard_releases_shared_keys_modifiers_and_pending_taps() {
    let mut k = keyboard::Keyboard::new();
    k.key(0, 6, 8, true);
    k.key(1, 6, 8, true);
    k.key(2, 7, 2, true);
    k.key(0, 6, 8, false);
    k.key(2, 7, 2, false);
    k.key(1, 6, 8, false);
    assert_eq!(k.tick(false), None);
    assert_eq!(k.tick(true), Some([8, 0, 6, 0, 0, 0, 0, 0]));
    assert_eq!(k.tick(true), Some([10, 0, 6, 7, 0, 0, 0, 0]));
    assert_eq!(k.tick(true), Some([8, 0, 6, 0, 0, 0, 0, 0]));
    assert_eq!(k.tick(true), Some([0; 8]));
    assert_eq!(k.tick(true), None);
    for i in 0..7 {
        k.key(i, 4 + i, 1, true);
    }
    assert_eq!(k.report, [1, 0, 4, 5, 6, 7, 8, 9]);
    k.release_all();
    assert_eq!(k.tick(true), Some([0; 8]));
    assert_eq!(k.tick(true), None);
    k.key(1, 0xe5, 0, true);
    assert_eq!(k.tick(true), Some([32, 0, 0, 0, 0, 0, 0, 0]));
    k.key(1, 0xe5, 0, false);
    for _ in 0..12 {
        k.key(2, 42, 3, true);
        k.key(2, 42, 3, false);
    }
    let mut last = None;
    while let Some(report) = k.tick(true) {
        last = Some(report);
    }
    assert_eq!(last, Some([0; 8]));
}

#[cfg(feature = "components")]
#[test]
fn dump_batches_leave_a_full_grid_of_releases_and_retriggers() {
    let mut q = queues::UsbQueues::new();
    let batch = [midi::UsbMidiPacket::empty(); 16];
    q.midi_tx
        .push_batch(&batch, queues::MIDI_TX_RESERVE)
        .unwrap();
    assert!(
        q.midi_tx
            .push_batch(&batch[..1], queues::MIDI_TX_RESERVE)
            .is_err()
    );
    assert_eq!(q.midi_tx.len(), 16);
    for status in [0x80, 0x90] {
        for note in 0..64 {
            let packet = midi::UsbMidiPacket {
                data: [0x10 | status >> 4, status, note, 80],
            };
            q.midi_tx.push_batch(&[packet], 0).unwrap();
        }
    }
    assert_eq!(q.midi_tx.free_space(), 0);
}

#[cfg(components_keyboard)]
#[test]
fn bad_configuration_cannot_drop_keys_and_reopening_releases_them() {
    use control::{SetupAction, handle_setup};
    let mut s = control::ControlState::new();
    s.init(&CONFIG);
    let configure = [0, 9, 1, 0, 0, 0, 0, 0];
    handle_setup(&mut s, configure);
    s.keyboard.key(0, 6, 8, true);
    let held = [8, 0, 6, 0, 0, 0, 0, 0];
    assert_eq!(s.keyboard.tick(true), Some(held));
    for malformed in [
        [1, 9, 0, 0, 0, 0, 0, 0],
        [0, 9, 0, 0, 2, 0, 0, 0],
        [0, 9, 1, 0, 0, 0, 1, 0],
    ] {
        assert!(matches!(
            handle_setup(&mut s, malformed),
            SetupAction::Stall
        ));
        assert_eq!(s.configuration, 1);
        assert_eq!(s.keyboard.report, held);
    }
    handle_setup(&mut s, configure);
    assert_eq!(s.keyboard.tick(true), Some([0; 8]));
    assert_eq!(s.keyboard.tick(true), None);
}
