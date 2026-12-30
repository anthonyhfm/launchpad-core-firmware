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
fn visit(
    mut skip: u8,
    f: &mut dyn FnMut(&[u8], &mut storage::Reader<'_>) -> bool,
) -> storage::Result<()> {
    storage::visit_files("/apps", |name, reader| {
        if !name.strip_suffix(b".capp").is_some_and(loader::id_valid) {
            return true;
        }
        if skip != 0 {
            skip -= 1;
            return true;
        }
        f(name, reader)
    })
}

pub(super) fn colors(first: u8, out: &mut [u32]) -> bool {
    out.fill(0);
    let mut colors = out.iter_mut();
    let mut more = false;
    let _ = visit(first, &mut |_, reader| {
        let Some(color) = colors.next() else {
            more = true;
            return false;
        };
        let mut h = [0; 28];
        *color = if reader.exact(&mut h).is_err() || &h[..4] != b"CAPP" {
            0xff0000
        } else if h[25..28] == [0; 3] {
            0x00ffb0 // Packages built before the optional RGB field.
        } else {
            u32::from_be_bytes([0, h[25], h[26], h[27]])
        };
        true
    });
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

    fn event(&mut self, kind: u32, payload: u32) {
        if let Some(app) = &self.running {
            self.exit |= app.call(kind, payload);
        }
    }

    pub fn load(&mut self, index: u8) -> storage::Result<()> {
        if self.service.busy() {
            return Err(storage::Error::Busy);
        }
        let mut result = Err(storage::Error::NotFound);
        visit(index, &mut |name, reader| {
            let mut path = [0; 6 + 32 + 5];
            let path = &mut path[..6 + name.len()];
            path[..6].copy_from_slice(b"/apps/");
            path[6..].copy_from_slice(name);
            result = loader::load(core::str::from_utf8(path).unwrap(), reader);
            false
        })?;
        self.running = Some(result?);
        Ok(())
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
        if let Some(app) = self.running.take() {
            app.finish();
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
