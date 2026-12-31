// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister
mod abi;
mod loader;
mod protocol;
use super::{AftertouchEvent, App, AppId, MidiEvent, SurfaceEvent};
use crate::{storage, sys::driver::common::usb};

// The smallest /apps/a.capp catalog record takes 19 bytes. Even the largest
// catalog (4080 bytes) has fewer than 256 entries. Use the same filter for
// rendering and starting a mode. USB app mutations invalidate the selection.
enum Request<'a> {
    Colors(&'a mut [u32], &'a mut bool),
    Launch(&'a mut Option<loader::Instance>),
}

#[inline(never)]
fn visit(mut skip: u8, mut request: Request<'_>) -> storage::Result<()> {
    let mut result = Ok(());
    storage::visit_files("/apps", |name, reader| {
        let Some(id) = name
            .strip_suffix(b".capp")
            .filter(|id| loader::id_valid(id))
        else {
            return true;
        };
        if skip != 0 {
            skip -= 1;
            return true;
        }
        let color = match &mut request {
            Request::Launch(running) => {
                result = loader::load(id, reader).map(|app| **running = Some(app));
                return false;
            }
            Request::Colors(colors, more) => {
                let Some(slot) = colors.split_off_first_mut() else {
                    **more = true;
                    return false;
                };
                slot
            }
        };
        let mut h = [0; 28];
        *color = if reader.exact(&mut h).is_err() || &h[..4] != b"CAPP" {
            0xff0000
        } else {
            let rgb = u32::from_be_bytes(h[24..].try_into().unwrap()) & 0xffffff;
            if rgb == 0 { 0x00ffb0 } else { rgb }
        };
        true
    })?;
    result
}

pub(super) fn colors(first: u8, out: &mut [u32]) -> bool {
    out.fill(0);
    let mut more = false;
    let _ = visit(first, Request::Colors(out, &mut more));
    more
}

pub struct Apps {
    running: Option<loader::Instance>,
    exit: bool,
    pub service: protocol::Service,
}

impl Apps {
    pub const fn new() -> Self {
        Self {
            running: None,
            exit: false,
            service: protocol::Service::new(),
        }
    }

    #[inline(never)]
    fn event(&mut self, kind: u32, payload: u32) {
        if let Some(app) = &self.running {
            self.exit |= app.call(kind, payload) != 0;
        }
    }

    pub fn load(&mut self, index: u8) -> storage::Result<()> {
        if self.service.busy() {
            return Err(storage::Error::Busy);
        }
        visit(index, Request::Launch(&mut self.running))?;
        self.running
            .as_ref()
            .map(|_| ())
            .ok_or(storage::Error::NotFound)
    }

    pub fn receive(&mut self, data: &[u8]) -> Option<bool> {
        match data.strip_prefix(&[0xf0, 0, 0x20, 0x29, 2, 0x7f])? {
            [4, ..] => Some(self.service.receive(data, self.running.is_some())),
            [6, 1, seq, len, rest @ .., 0xf7] => {
                if data.len() <= usb::midi::STANDARD_SYSEX
                    && let Some((id, payload)) = rest.split_at_checked(*len as usize)
                    && loader::id_valid(id)
                {
                    self.receive_addressed(*seq, id, payload);
                }
                Some(false)
            }
            _ => None,
        }
    }

    // USB has already removed realtime bytes and rejected non-data bytes.
    // The sequence number correlates the reply with one outstanding request.
    fn receive_addressed(&mut self, seq: u8, id: &[u8], payload: &[u8]) {
        let mut status = 1; // No matching, opted-in receiver.
        if let Some(app) = &self.running
            && app.accepts(id)
        {
            let msg = abi::SysEx {
                ptr: payload.as_ptr(),
                len: payload.len() as u32,
            };
            let result = app.call(abi::EVENT_SYSEX, &raw const msg as u32);
            self.exit |= result & 1 != 0;
            status = (result & abi::REJECTED) as u8;
        }
        let reply = [0xf0, 0, 0x20, 0x29, 2, 0x7f, 7, 1, seq, status, 0xf7];
        let _ = usb::enqueue_tx_message(1, &reply);
    }
}

fn surface(e: SurfaceEvent) -> u32 {
    u32::from_le_bytes([e.index, e.value, e.pressed as u8, 0])
}

impl App for Apps {
    fn on_enter(&mut self) {
        self.event(0, 0);
    }
    fn on_exit(&mut self) {
        if let Some(app) = &self.running {
            app.finish();
            self.running = None;
        }
        self.exit = false;
    }
    fn on_tick(&mut self) {
        self.event(6, 0);
    }
    fn on_surface(&mut self, e: SurfaceEvent) {
        self.event(2, surface(e));
    }
    fn on_surface_raw(&mut self, e: SurfaceEvent) {
        self.event(3, surface(e));
    }
    fn on_aftertouch(&mut self, e: AftertouchEvent) {
        self.event(5, u32::from_le_bytes([e.index, e.value, 0, 0]));
    }
    fn on_midi(&mut self, e: MidiEvent) {
        self.event(
            4,
            u32::from_le_bytes([e.port as u8, e.status, e.data1, e.data2]),
        );
    }
    fn take_requested_app_switch(&mut self) -> Option<AppId> {
        self.exit.then_some(AppId::Performance)
    }
}
