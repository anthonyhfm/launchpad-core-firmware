// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister
mod abi;
mod loader;
mod protocol;
use super::{AftertouchEvent, App, AppId, MidiEvent, SurfaceEvent};
use crate::storage;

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
            self.exit |= app.call(kind, payload);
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
        data.starts_with(&[240, 0, 32, 41, 2, 127, 4])
            .then(|| self.service.receive(data, self.running.is_some()))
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
