// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

pub mod control;
pub mod descriptors;
pub mod hardware;
#[cfg(components_keyboard)]
mod keyboard;

pub mod midi;
pub mod queues;

#[cfg(not(feature = "pma-raw-rx"))]
use crate::app::MidiEvent;
pub use midi::{SYSEX_MAX_LEN, SysexMessage, UsbMidiPacket};
use queues::queues;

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

#[cfg(components_keyboard)]
pub fn keyboard_pad(pad: u8, usage: u8, modifiers: u8, pressed: bool) {
    cortex_m::interrupt::free(|_| {
        let ctrl = control::control();
        if ctrl.configuration != 0 {
            ctrl.keyboard.key(pad, usage, modifiers, pressed);
        }
    });
}

#[cfg(components_keyboard)]
pub use hardware::otg_fs::release_keyboard;

pub fn init_event_queues() {
    // Queues are statically initialized.
}

pub fn init(cfg: &'static UsbDeviceConfig) {
    hardware::init(cfg);
}

pub fn poll() {
    hardware::poll();
}

// Bound each pass to one USB transfer's worth of events. The parser belongs
// to thread mode, so a completed frame can be borrowed across the app call.
#[cfg(feature = "pma-raw-rx")]
#[inline(never)]
pub fn drain_rx(app_host: &mut crate::app::AppHost, sysex: &mut midi::SysexReceiver) {
    for _ in 0..queues::USB_EVENTS_PER_PACKET {
        let Some(packet) = hardware::pma::pop_rx(sysex, false) else {
            break;
        };
        let mut event = None;
        midi::parse_usb_midi_packet(
            &packet.data,
            sysex,
            &mut |midi| {
                event = Some(midi);
                true
            },
            &mut |port, data| app_host.receive_sysex(port, data),
        );
        if let Some(event) = event {
            app_host.route_midi_event(event);
        }
    }
}

#[cfg(all(corefs, feature = "pma-raw-rx"))]
pub fn drain_performance(
    sysex: &mut midi::SysexReceiver,
    mut play: impl FnMut(crate::app::MidiEvent),
) {
    for _ in 0..queues::USB_EVENTS_PER_PACKET {
        let Some(packet) = hardware::pma::pop_rx(sysex, true) else {
            break;
        };
        midi::parse_usb_midi_packet(
            &packet.data,
            sysex,
            &mut |event| {
                play(event);
                true
            },
            &mut |_, _| unreachable!(),
        );
    }
}

#[cfg(not(feature = "pma-raw-rx"))]
pub fn dequeue_midi_event() -> Option<MidiEvent> {
    cortex_m::interrupt::free(|_| {
        let q = queues();
        let event = q.midi_rx.pop()?;
        // Only the pop that frees a full packet can lift MIDI backpressure.
        #[cfg(feature = "components")]
        if q.midi_rx.free_space() == queues::USB_EVENTS_PER_PACKET {
            hardware::otg_fs::resume_paused_rx();
        }
        Some(event)
    })
}

#[cfg(not(feature = "pma-raw-rx"))]
pub fn dequeue_sysex_message() -> Option<SysexMessage> {
    cortex_m::interrupt::free(|_| {
        let message = queues().sysex_rx.pop();
        #[cfg(feature = "components")]
        if message.is_some() {
            hardware::otg_fs::resume_paused_rx();
        }
        message
    })
}

pub fn enqueue_tx_message(port: u8, data: &[u8]) -> Result<(), ()> {
    #[cfg(feature = "components")]
    if data.len() > midi::MIDI_TX_MAX_PACKET_COUNT * 3 {
        return enqueue_dump(port, data);
    }
    // Notes, CCs and realtime messages need just one USB event. Avoid
    // clearing a whole SysEx batch for every pad and fader step.
    if data.first() != Some(&0xf0) {
        let mut packet = [UsbMidiPacket::empty(); 1];
        midi::encode_usb_midi_packets(port, data, &mut packet)?;
        return cortex_m::interrupt::free(|_| enqueue(&packet, 0));
    }
    let mut packets = [UsbMidiPacket::empty(); midi::MIDI_TX_MAX_PACKET_COUNT];
    let count = midi::encode_usb_midi_packets(port, data, &mut packets)?;
    cortex_m::interrupt::free(|_| enqueue(&packets[..count], 0))
}

// A readback is the only long reply. Feed one endpoint packet at a time
// from thread mode. The USB IRQ drains the usual TX queue between batches.
// Bound the wait if the host stops polling and never resume after a reset.
#[cfg(feature = "components")]
#[cold]
#[inline(never)]
fn enqueue_dump(port: u8, mut data: &[u8]) -> Result<(), ()> {
    if data.first() != Some(&0xf0) || data.len() > SYSEX_MAX_LEN {
        return Err(());
    }
    let mut packets = [UsbMidiPacket::empty(); 16];
    let session = cortex_m::interrupt::free(|_| queues().session);
    let start = embassy_time::Instant::now();
    while !data.is_empty() {
        let count = midi::sysex_batch(port << 4, data, &mut packets);
        let batch = &packets[..count];
        loop {
            let sent = cortex_m::interrupt::free(|_| {
                if queues().session != session {
                    return Err(());
                }
                Ok(enqueue(batch, queues::MIDI_TX_RESERVE).is_ok())
            })?;
            if sent {
                break;
            }
            if start.elapsed() >= embassy_time::Duration::from_millis(40) {
                return Err(());
            }
        }
        data = &data[(count * 3).min(data.len())..];
    }
    Ok(())
}

// The whole batch must fit. Call with USB interrupts masked.
#[inline(never)]
fn enqueue(packets: &[UsbMidiPacket], reserve: usize) -> Result<(), ()> {
    queues().midi_tx.push_batch(packets, reserve)?;
    hardware::pump_tx();
    Ok(())
}
