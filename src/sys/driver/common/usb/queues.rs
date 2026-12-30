// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

#[cfg(not(feature = "pma-raw-rx"))]
use super::midi::SysexMessage;
use super::midi::UsbMidiPacket;
#[cfg(not(feature = "pma-raw-rx"))]
use crate::app::{MidiEvent, MidiPort};
use core::cell::UnsafeCell;

#[cfg(not(feature = "pma-raw-rx"))]
pub const MIDI_RX_QUEUE_SIZE: usize = 1025;
pub const USB_EVENTS_PER_PACKET: usize = 64 / 4;
#[cfg(not(feature = "pma-raw-rx"))]
pub const SYSEX_RX_QUEUE_SIZE: usize = if cfg!(feature = "components") {
    5 + USB_EVENTS_PER_PACKET
} else {
    5
};
// A readback may queue at most one USB packet ahead of the hardware.
// Keep room for a full grid of releases and a second burst of pad events.
pub const MIDI_TX_RESERVE: usize = 2 * 64;
pub const MIDI_TX_QUEUE_SIZE: usize = MIDI_TX_RESERVE + USB_EVENTS_PER_PACKET + 1;

pub struct Ring<T, const N: usize> {
    buffer: [T; N],
    head: usize,
    tail: usize,
}

impl<T: Copy, const N: usize> Ring<T, N> {
    pub const fn new(init: T) -> Self {
        Self {
            buffer: [init; N],
            head: 0,
            tail: 0,
        }
    }

    #[inline(always)]
    fn next_index(index: usize) -> usize {
        let next = index + 1;
        if next == N { 0 } else { next }
    }

    #[inline(always)]
    pub fn push(&mut self, item: T) -> bool {
        let next = Self::next_index(self.head);
        if next == self.tail {
            return false;
        }
        self.buffer[self.head] = item;
        self.head = next;
        true
    }

    pub fn pop(&mut self) -> Option<T> {
        if self.head == self.tail {
            return None;
        }
        let item = self.buffer[self.tail];
        self.tail = Self::next_index(self.tail);
        Some(item)
    }

    pub fn is_empty(&self) -> bool {
        self.head == self.tail
    }

    pub fn clear(&mut self) {
        self.head = 0;
        self.tail = 0;
    }

    pub fn len(&self) -> usize {
        if self.head >= self.tail {
            self.head - self.tail
        } else {
            N - self.tail + self.head
        }
    }

    pub fn free_space(&self) -> usize {
        (N - 1) - self.len()
    }
}

impl Ring<UsbMidiPacket, MIDI_TX_QUEUE_SIZE> {
    pub fn push_batch(&mut self, packets: &[UsbMidiPacket], reserve: usize) -> Result<(), ()> {
        if self.free_space() < packets.len() + reserve {
            return Err(());
        }
        for &packet in packets {
            self.push(packet);
        }
        Ok(())
    }
}

#[cfg(not(any(feature = "components", feature = "pma-raw-rx")))]
impl Ring<SysexMessage, SYSEX_RX_QUEUE_SIZE> {
    pub fn push_frame(&mut self, port: MidiPort, data: &[u8]) -> bool {
        let mut msg = SysexMessage::empty();
        msg.port = port;
        msg.len = data.len();
        msg.data[..msg.len].copy_from_slice(data);
        self.push(msg)
    }
}

// Keep the original 2400-byte payload pool. An empty queue must always
// accommodate all three partial frames plus one full USB OUT packet.
#[cfg(feature = "components")]
const SYSEX_POOL: usize = 4 * super::midi::STANDARD_SYSEX;
#[cfg(feature = "components")]
const _: () = assert!(
    SYSEX_POOL
        >= super::midi::SYSEX_MAX_LEN + 2 * super::midi::STANDARD_SYSEX + 3 * USB_EVENTS_PER_PACKET
);

#[cfg(feature = "components")]
pub struct SysexQueue {
    // Low two bits hold the cable, remaining bits hold the byte count.
    frames: Ring<u16, SYSEX_RX_QUEUE_SIZE>,
    bytes: [u8; SYSEX_POOL],
    head: usize,
    used: usize,
}

#[cfg(feature = "components")]
impl SysexQueue {
    const fn new() -> Self {
        Self {
            frames: Ring::new(0),
            bytes: [0; SYSEX_POOL],
            head: 0,
            used: 0,
        }
    }

    fn clear(&mut self) {
        self.frames.clear();
        self.used = 0;
        self.head = 0;
    }

    pub fn free_space(&self) -> usize {
        self.frames.free_space()
    }

    // Each event can complete one frame, including a partial frame
    // accumulated on any cable before this packet.
    fn can_receive_packet(&self, partial: usize) -> bool {
        self.free_space() >= USB_EVENTS_PER_PACKET
            && SYSEX_POOL - self.used >= partial + 3 * USB_EVENTS_PER_PACKET
    }

    pub fn push_frame(&mut self, port: MidiPort, data: &[u8]) -> bool {
        let n = data.len();
        let size = self.bytes.len();
        if n > super::midi::SYSEX_MAX_LEN
            || n > size - self.used
            || !self.frames.push((n as u16) << 2 | port as u16)
        {
            return false;
        }
        let start = (self.head + self.used) % size;
        let first = n.min(size - start);
        self.bytes[start..start + first].copy_from_slice(&data[..first]);
        self.bytes[..n - first].copy_from_slice(&data[first..n]);
        self.used += n;
        true
    }

    pub fn pop(&mut self) -> Option<SysexMessage> {
        let frame = self.frames.pop()?;
        let port = MidiPort::from_cable((frame & 3) as u8);
        let n = usize::from(frame >> 2);
        let mut msg = SysexMessage::empty();
        msg.port = port;
        msg.len = n;
        let size = self.bytes.len();
        let first = n.min(size - self.head);
        msg.data[..first].copy_from_slice(&self.bytes[self.head..self.head + first]);
        msg.data[first..n].copy_from_slice(&self.bytes[..n - first]);
        self.used -= n;
        self.head = (self.head + n) % size;
        Some(msg)
    }
}

// Put the largest ring last to keep the smaller queues within a Thumb load offset.
#[cfg(not(feature = "pma-raw-rx"))]
#[repr(C)]
pub struct UsbQueues {
    #[cfg(feature = "components")]
    pub sysex_rx: SysexQueue,
    #[cfg(not(feature = "components"))]
    pub sysex_rx: Ring<SysexMessage, SYSEX_RX_QUEUE_SIZE>,
    #[cfg(feature = "components")]
    pub session: u32,
    pub midi_tx: Ring<UsbMidiPacket, MIDI_TX_QUEUE_SIZE>,
    pub midi_rx: Ring<MidiEvent, MIDI_RX_QUEUE_SIZE>,
}

#[cfg(not(feature = "pma-raw-rx"))]
impl UsbQueues {
    // The next OUT packet can contain only channel events, only SysEx,
    // or a mix. Reserve for both extremes before enabling the endpoint.
    #[cfg(feature = "components")]
    pub fn can_receive_packet(&self, partial: usize) -> bool {
        self.midi_rx.free_space() >= USB_EVENTS_PER_PACKET
            && self.sysex_rx.can_receive_packet(partial)
    }

    pub fn clear(&mut self) {
        self.midi_rx.clear();
        self.sysex_rx.clear();
        self.midi_tx.clear();
        #[cfg(feature = "components")]
        {
            self.session = self.session.wrapping_add(1);
        }
    }

    pub const fn new() -> Self {
        Self {
            midi_rx: Ring::new(MidiEvent {
                port: MidiPort::Daw,
                status: 0,
                data1: 0,
                data2: 0,
            }),
            #[cfg(feature = "components")]
            sysex_rx: SysexQueue::new(),
            #[cfg(not(feature = "components"))]
            sysex_rx: Ring::new(SysexMessage::empty()),
            #[cfg(feature = "components")]
            session: 0,
            midi_tx: Ring::new(UsbMidiPacket::empty()),
        }
    }
}

// Reserve a complete transfer before arming the MIDI OUT endpoint.
// The extra slot distinguishes a full ring from an empty one.
#[cfg(feature = "pma-raw-rx")]
#[repr(C)]
pub struct UsbQueues {
    pub midi_tx: Ring<UsbMidiPacket, MIDI_TX_QUEUE_SIZE>,
    raw_rx: Ring<UsbMidiPacket, { 16 * USB_EVENTS_PER_PACKET + 1 }>,
    reset_pending: bool,
    #[cfg(corefs)]
    pub session: u32,
}

#[cfg(feature = "pma-raw-rx")]
impl UsbQueues {
    pub const fn new() -> Self {
        Self {
            midi_tx: Ring::new(UsbMidiPacket::empty()),
            raw_rx: Ring::new(UsbMidiPacket::empty()),
            reset_pending: false,
            #[cfg(corefs)]
            session: 0,
        }
    }

    pub fn clear(&mut self) {
        self.clear_rx();
        self.midi_tx.clear();
    }

    pub fn clear_rx(&mut self) {
        self.raw_rx.clear();
        // The app may still be reading a completed frame. Only thread mode
        // may touch the parser, before consuming the next session's data.
        self.reset_pending = true;
        #[cfg(corefs)]
        {
            self.session = self.session.wrapping_add(1);
        }
    }

    pub fn rx_ready(&self) -> bool {
        !self.raw_rx.is_empty()
    }

    pub fn can_receive_packet(&self) -> bool {
        self.raw_rx.free_space() >= USB_EVENTS_PER_PACKET
    }

    pub fn receive_packet(&mut self, events: impl ExactSizeIterator<Item = [u8; 4]>) {
        debug_assert!(events.len() <= USB_EVENTS_PER_PACKET && self.can_receive_packet());
        for data in events {
            let pushed = self.raw_rx.push(UsbMidiPacket { data });
            debug_assert!(pushed);
        }
    }

    // A project save can service the standalone performance port, but a
    // SysEx request may need the same volume. Leave it and everything
    // after it queued in the original order until the save finishes.
    pub fn performance_ready(&self) -> bool {
        self.rx_ready() && matches!(self.raw_rx.buffer[self.raw_rx.tail].data[0], 0x18..=0x1f)
    }

    // Signal resume only on the transition from NAK to a full packet of space.
    pub fn pop_rx(
        &mut self,
        receiver: &mut super::midi::SysexReceiver,
    ) -> Option<(UsbMidiPacket, bool)> {
        let packet = self.raw_rx.pop()?;
        if core::mem::take(&mut self.reset_pending) {
            receiver.reset();
        }
        Some((packet, self.raw_rx.free_space() == USB_EVENTS_PER_PACKET))
    }
}

pub struct UsbQueuesCell(UnsafeCell<UsbQueues>);
unsafe impl Sync for UsbQueuesCell {}

pub static QUEUES: UsbQueuesCell = UsbQueuesCell(UnsafeCell::new(UsbQueues::new()));

#[inline(always)]
pub fn queues() -> &'static mut UsbQueues {
    unsafe { &mut *QUEUES.0.get() }
}
