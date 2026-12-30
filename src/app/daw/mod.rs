// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

pub(super) mod fader;
#[cfg(feature = "launchpad-mk2")]
mod mk2;
#[cfg(feature = "launchpad-pro-mk3")]
pub(super) mod navigation;
#[cfg(feature = "launchpad-mk2")]
pub(super) use mk2::channel as user_channel;
pub mod profile;
pub mod protocol;

use crate::app::{AftertouchEvent, App, AppId, MidiEvent, SurfaceEvent};
use crate::driver;
use crate::sys::midi::MidiPort;
use crate::sys::{led, settings};
use crate::utils::device::{Model, is_grid};
use fader::Bank;
use profile::Page;
use protocol::Command;

// Each binary targets one model, so the compiler can drop the other DAW paths.
const MODEL: Model = Model::current();
const SURFACE: usize = if cfg!(feature = "launchpad-pro-mk3") {
    109
} else {
    100
};
const BANKS: usize = profile::banks(MODEL);

#[derive(Clone, Copy)]
struct Light {
    base: [u8; 3],
    // Only the base colour accepts arbitrary RGB. Flash stores palette
    // index + 1 in a single byte. This also keeps index zero usable.
    flash: Option<core::num::NonZeroU8>,
    pulsing: bool,
}

impl Light {
    const OFF: Self = Self {
        base: [0; 3],
        flash: None,
        pulsing: false,
    };

    #[inline(never)]
    fn palette(&mut self, channel: u8, value: u8) {
        match channel {
            0 => {
                *self = Self {
                    base: led::novation_rgb(value),
                    ..Self::OFF
                };
            }
            1 => {
                self.flash = core::num::NonZeroU8::new((value & 127) + 1);
                if MODEL == Model::Mk2 {
                    self.pulsing = false;
                }
            }
            2 => {
                self.base = led::novation_rgb(value);
                self.pulsing = true;
                self.flash = None;
            }
            _ => {}
        }
    }
}

// Keep the dispatch fields ahead of the large instrument state, so
// the X can use short Thumb loads and stores for page navigation.
#[repr(C)]
pub struct DawApp {
    enabled: bool,
    legacy_live: bool,
    legacy_return_app: Option<AppId>,
    visible: bool,
    page: Page,
    layout: u8,
    subpage: u8,
    bank: Option<u8>,
    banks: [Bank; BANKS],
    session_framebuffer: [Light; SURFACE],
    cc_values: [u8; 128],
    held: [bool; SURFACE],
    session_colours: [u8; 2],
    #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
    local_buttons: u16,
    #[cfg(feature = "launchpad-pro-mk3")]
    navigation: navigation::Navigation<navigation::View>,
    #[cfg(feature = "launchpad-mk2")]
    scroll: mk2::Scroll,
    #[cfg(any(feature = "launchpad-x", feature = "launchpad-pro-mk3"))]
    pub(super) note: super::note::NoteApp,
    #[cfg(feature = "components")]
    pub(super) components: super::components::ComponentsApp,
    #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
    pub(super) seq: super::sequencer::Sequencer,
}

impl DawApp {
    pub const fn new() -> Self {
        Self {
            #[cfg(feature = "launchpad-pro-mk3")]
            navigation: navigation::Navigation::NEW,
            #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
            seq: super::sequencer::Sequencer::NEW,
            #[cfg(feature = "launchpad-mk2")]
            scroll: mk2::Scroll::new(),
            #[cfg(any(feature = "launchpad-x", feature = "launchpad-pro-mk3"))]
            note: super::note::NoteApp::new(),
            #[cfg(feature = "components")]
            components: super::components::ComponentsApp::new(),
            enabled: false,
            legacy_live: false,
            legacy_return_app: None,
            visible: false,
            page: profile::standalone_page(MODEL),
            layout: profile::standalone_layout(MODEL),
            subpage: 0,
            bank: None,
            banks: [Bank::new(); BANKS],
            session_framebuffer: [Light::OFF; SURFACE],
            cc_values: [0; 128],
            held: [false; SURFACE],
            session_colours: [0; 2],
            #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
            local_buttons: 0,
        }
    }

    fn reset(&mut self) {
        self.close_live();
        #[cfg(feature = "launchpad-mk2")]
        self.scroll.start(&[]);
        self.enabled = false;
        #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
        self.seq.enable_print(false);
        self.page = profile::standalone_page(MODEL);
        self.layout = profile::standalone_layout(MODEL);
        self.subpage = 0;
        self.bank = None;
        self.session_framebuffer = [Light::OFF; SURFACE];
        for bank in &mut self.banks {
            bank.reset();
        }
        self.cc_values = [0; 128];
        self.session_colours = [0; 2];
    }

    fn stop(&mut self) {
        for b in &mut self.banks {
            b.stop();
        }
    }

    fn surface_message(&self, index: u8) -> (u8, u8) {
        if MODEL == Model::Mk2 || self.legacy_live {
            return profile::legacy_surface_message(MODEL, self.layout, index);
        }
        (
            if MODEL.is_cc(index) { 0xb0 } else { 0x90 },
            MODEL.wire_index(index),
        )
    }

    #[inline(never)]
    fn send(&self, index: u8, value: u8) {
        let (status, address) = self.surface_message(index);
        driver::send_midi(MidiPort::Daw, &[status, address, value]);
    }

    // Pro MK3 sequencer navigation reports layouts, not Session CCs.
    // Remember where a key went so its release follows the same route
    // even if the press has taken us to a different page.
    fn send_button(&mut self, index: u8, value: u8) {
        #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
        if (90..=98).contains(&index) && !matches!(index, 91 | 92) {
            let bit = 1 << (index - 90);
            // Leave ordinary Session, Note, Chord and Custom switching
            // on the existing DAW button route. Shift in Custom belongs
            // to the project master-channel editor.
            if value != 0
                && (self.seq_page()
                    || matches!(index, 97 | 98)
                    || self.layout == 19
                    || self.page == Page::Custom && self.held[90])
            {
                self.local_buttons |= bit;
                return;
            }
            if value == 0 && self.local_buttons & bit != 0 {
                self.local_buttons &= !bit;
                return;
            }
        }
        self.send(index, value);
    }

    #[cfg(any(feature = "launchpad-x", feature = "launchpad-pro-mk3"))]
    fn instrument_page(&self) -> bool {
        self.page == Page::Note || (MODEL == Model::ProMk3 && self.page == Page::Chord)
    }

    #[cfg(feature = "components")]
    pub(super) fn custom_page(&self) -> bool {
        self.page == Page::Custom && (MODEL != Model::ProMk3 || self.layout == 3)
    }

    fn custom_layout(&self) -> (u8, u8) {
        #[cfg(feature = "components")]
        let slot = self.components.slot;
        #[cfg(not(feature = "components"))]
        let slot = 0;
        match MODEL {
            Model::ProMk3 => (3, slot),
            Model::MiniMk3 => (6, 0),
            _ => (4 + slot, 0),
        }
    }

    #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
    pub(super) fn open_setup(&mut self) {
        self.reply(0, &[18, 0, 0]);
        self.seq.leave_surface();
        self.release(false);
        self.visible = false;
    }

    #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
    pub(super) fn close_setup(&self) {
        self.query(0);
    }

    #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
    pub(super) fn setup_tick(&mut self) {
        self.seq.background_tick(self.note.root, self.note.scale);
        self.apply_pending_project();
    }

    fn close_live(&mut self) {
        #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
        self.seq.on_exit();
        self.release(false);
    }

    #[inline(never)]
    fn release(&mut self, keep_navigation: bool) {
        #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
        {
            if self.seq_page() {
                self.seq
                    .restore(&mut self.note, &mut self.components.masters);
            }
        }
        #[cfg(feature = "launchpad-pro-mk3")]
        if !keep_navigation {
            self.navigation = navigation::Navigation::NEW;
        }
        #[cfg(any(feature = "launchpad-x", feature = "launchpad-pro-mk3"))]
        if self.visible && self.instrument_page() {
            self.note.on_exit();
        }
        #[cfg(feature = "components")]
        if self.visible && self.custom_page() {
            self.components.on_exit();
        }
        for index in 0..SURFACE {
            if !self.held[index] {
                continue;
            }
            let pad = index as u8;
            if keep_navigation
                && (profile::page_button(MODEL, pad).is_some()
                    || (MODEL == Model::X && pad == 98)
                    || (MODEL == Model::ProMk3 && pad == 90))
            {
                continue;
            }
            self.send_button(pad, 0);
            self.held[index] = false;
        }
        self.stop();
    }

    #[inline(never)]
    fn change_view(&mut self, page: Page, layout: u8, subpage: u8, bank: Option<u8>) {
        if (self.page, self.layout, self.subpage, self.bank) == (page, layout, subpage, bank) {
            return;
        }

        #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
        if self.seq_page() && !matches!(page, Page::Sequencer | Page::Projects) {
            self.seq.blur();
        }
        self.release(true);
        self.page = page;
        self.layout = layout;
        self.subpage = subpage;
        self.bank = bank;
        #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
        if self.seq_page() {
            self.seq.capture(&self.note, &self.components.masters);
            self.seq.view(layout, subpage as usize);
        }

        #[cfg(feature = "components")]
        if self.page == Page::Custom {
            self.components.slot = match MODEL {
                Model::ProMk3 => subpage,
                Model::X => layout - 4,
                _ => self.components.slot,
            };
        }
        if MODEL == Model::ProMk3 {
            self.query(0);
        }

        self.enter_view();
    }

    fn select_page(&mut self, page: Page) {
        if page == Page::Custom {
            let (layout, subpage) = self.custom_layout();
            self.change_view(page, layout, subpage, None);
            return;
        }
        let layout = match (MODEL, page) {
            (_, Page::Session) => 0,
            (Model::ProMk3, Page::Note) => 4,
            (Model::ProMk3, Page::Chord) => 2,
            #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
            (Model::ProMk3, Page::Sequencer) => self.seq.last_page,
            #[cfg(not(all(corefs, feature = "launchpad-pro-mk3")))]
            (Model::ProMk3, Page::Sequencer) => 7,
            (Model::ProMk3, Page::Projects) => 0x0d,
            (_, Page::Note) => 1,
            (_, Page::Drums) => 4,
            (_, Page::Keys) => 5,
            _ => 0,
        };
        let subpage = 0;
        #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
        let subpage = if matches!(page, Page::Sequencer | Page::Projects) {
            self.seq.track as u8
        } else {
            subpage
        };
        self.change_view(page, layout, subpage, None);
    }

    #[inline(never)]
    fn reply(&self, command: u8, payload: &[u8]) {
        let Some(product) = MODEL.product() else {
            return;
        };
        let mut response = [0u8; 48];
        response[..7].copy_from_slice(&[0xf0, 0, 0x20, 0x29, 2, product, command]);
        response[7..7 + payload.len()].copy_from_slice(payload);
        response[7 + payload.len()] = 0xf7;
        driver::send_midi(MidiPort::Daw, &response[..8 + payload.len()]);
    }

    #[cfg_attr(feature = "components", inline(never))]
    fn query(&self, command: u8) {
        match command {
            0 if MODEL == Model::ProMk3 => {
                #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
                let layer = if self.seq_page() {
                    self.seq.mute_layer()
                } else {
                    0
                };
                #[cfg(not(all(corefs, feature = "launchpad-pro-mk3")))]
                let layer = 0;
                self.reply(0, &[self.layout, self.subpage, layer]);
            }
            0 => self.reply(0, &[self.layout]),
            0x10 => self.reply(command, &[self.enabled as u8]),
            0x0e => self.reply(command, &[0]),
            0x14 => self.reply(command, &self.session_colours),
            1 => {
                let Some(b) = self.banks.first() else {
                    return;
                };
                let mut p = [0; 34];
                p[1] = b.horizontal as u8;
                for (i, f) in b.faders.iter().enumerate() {
                    p[2 + i * 4..6 + i * 4].copy_from_slice(&f.descriptor(i as u8));
                }
                self.reply(1, &p);
            }
            _ => {}
        }
    }

    #[cfg_attr(feature = "components", inline(never))]
    pub fn receive_sysex_for_app(
        &mut self,
        port: MidiPort,
        data: &[u8],
        current: AppId,
    ) -> (bool, Option<AppId>) {
        let Some(command) = protocol::decode_for_port(MODEL, data, port, self.legacy_live) else {
            return (false, None);
        };

        // USB MIDI accepts mode selection, while DAW configuration and LED
        // feedback are handled on the DAW port.
        if port == MidiPort::Midi
            && !(MODEL == Model::Mk2 && matches!(command, Command::LegacyLiveLayout(_)))
            && !matches!(
                command,
                Command::Performance | Command::Layout(..) | Command::Live(_)
            )
        {
            return (false, None);
        }

        if current == AppId::Programmer {
            match command {
                Command::Query(0x0e) => {
                    self.reply(0x0e, &[1]);
                    return (true, None);
                }
                Command::Query(0) => {
                    if MODEL == Model::ProMk3 {
                        self.reply(0, &[0x11, 0, 0]);
                    } else {
                        self.reply(0, &[0x7f]);
                    }
                    return (true, None);
                }
                _ => {}
            }
        }

        let mut switch = None;

        match command {
            Command::Enable(true) => {
                self.enabled = true;
                switch = Some(AppId::Daw);
            }
            Command::Enable(false) => {
                self.reset();
                switch = Some(AppId::Daw);
            }
            #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
            Command::PrintEnabled(enabled) => {
                self.seq.enable_print(enabled);
                if self.visible && self.seq_page() {
                    self.seq.draw();
                }
            }
            #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
            Command::Query(0) if current == AppId::Setup => self.reply(0, &[18, 0, 0]),
            Command::Query(cmd) => self.query(cmd),
            Command::Performance => {
                self.close_live();
                switch = Some(AppId::Performance);
            }
            Command::Live(false) => {
                self.close_live();
                switch = Some(AppId::Programmer);
            }
            Command::Live(true) => {
                #[cfg(feature = "launchpad-pro-mk3")]
                {
                    self.navigation = navigation::Navigation::NEW;
                }
                if self.enabled {
                    self.select_page(Page::Session);
                    switch = Some(AppId::Daw);
                } else {
                    self.select_page(profile::standalone_page(MODEL));
                    switch = Some(AppId::Daw);
                }
            }
            Command::Layout(layout, subpage, _mute) => {
                if (MODEL == Model::ProMk3 && layout == 0x11)
                    || (profile::modern(MODEL) && layout == 0x7f)
                    || (MODEL == Model::Pro && layout == 3)
                {
                    self.close_live();
                    switch = Some(AppId::Programmer);
                } else if profile::modern(MODEL)
                    && !self.enabled
                    && (layout == 0
                        || (MODEL == Model::ProMk3 && layout == 1)
                        || (MODEL != Model::ProMk3 && layout == 0x0d))
                {
                    return (true, None);
                } else {
                    if !profile::modern(MODEL) {
                        self.enabled = true;
                    }
                    let (page, bank) = match (MODEL, layout) {
                        (Model::ProMk3, 1) => (Page::Session, Some(subpage)),
                        (Model::X | Model::MiniMk3, 0x0d) => (Page::Session, Some(0)),
                        (Model::Mk2, 4 | 5) | (Model::Pro, 2) => (Page::Session, Some(0)),
                        (_, 0) => (Page::Session, None),
                        (Model::ProMk3, 2) => (Page::Chord, None),
                        (Model::ProMk3, 3) => (Page::Custom, None),
                        (Model::ProMk3, 4 | 5) | (Model::X, 1) => (Page::Note, None),
                        (Model::ProMk3, 6..=12 | 14..=16) => (Page::Sequencer, None),
                        (Model::ProMk3, 0x0d) => (Page::Projects, None),
                        (Model::MiniMk3, 4) => (Page::Drums, None),
                        (Model::MiniMk3, 5) => (Page::Keys, None),
                        _ => (Page::Custom, None),
                    };
                    if MODEL == Model::Pro && layout == 2 {
                        if let Some(b) = self.banks.first_mut() {
                            for f in &mut b.faders {
                                f.colour = 0;
                            }
                        }
                    }
                    #[cfg(feature = "launchpad-pro-mk3")]
                    {
                        self.navigation = navigation::Navigation::NEW;
                    }
                    #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
                    if (6..=16).contains(&layout) {
                        if layout != 6 {
                            self.seq.set_mute_layer(_mute);
                        }
                        if (self.layout, self.subpage) == (layout, subpage) {
                            self.render();
                            self.query(0);
                        }
                    }
                    self.change_view(page, layout, subpage, bank);
                    switch = Some(AppId::Daw);
                }
            }
            Command::Faders(bank, horizontal, entries) => {
                let b = &mut self.banks[bank as usize];
                if b.horizontal != horizontal {
                    b.stop();
                }
                b.horizontal = horizontal;
                for e in entries.chunks_exact(4) {
                    let f = &mut b.faders[e[0] as usize];
                    f.stop();
                    f.bipolar = e[1] != 0;
                    f.cc = e[2];
                    f.colour = e[3];
                    f.value = self.cc_values[e[2] as usize];
                }
            }
            Command::Stop(bank) => self.banks[bank as usize].stop(),
            Command::SessionColours(a, b) => self.session_colours = [a, b],
            Command::Clear(notes, cc) => {
                for i in 0..SURFACE {
                    if if MODEL.is_cc(i as u8) { cc } else { notes } {
                        self.session_framebuffer[i] = Light::OFF;
                    }
                }
            }
            Command::Lights(mut p) => {
                while !p.is_empty() {
                    let len = match p[0] {
                        0 | 2 => 3,
                        1 => 4,
                        _ => 5,
                    };
                    if MODEL.valid_index(p[1]) {
                        let light = &mut self.session_framebuffer[p[1] as usize];
                        match p[0] {
                            0 => light.palette(0, p[2]),
                            1 => {
                                light.palette(0, p[3]);
                                light.palette(1, p[2]);
                            }
                            2 => light.palette(2, p[2]),
                            _ => {
                                *light = Light {
                                    base: [p[2] >> 1, p[3] >> 1, p[4] >> 1],
                                    ..Light::OFF
                                }
                            }
                        }
                    }
                    p = &p[len..];
                }
            }
            _ if profile::modern(MODEL) => return (false, None),
            Command::LegacyChallenge(challenge) => {
                self.reply(0x40, &protocol::legacy_challenge_reply(challenge));
                if MODEL == Model::Mk2 {
                    self.legacy_live = true;
                }
                return (true, None);
            }
            Command::ProLiveMode(true) => {
                if !self.legacy_live {
                    self.select_page(Page::Session);
                    self.legacy_live = true;
                    self.reply(0x2d, &[0]);
                }
                self.enter_legacy_live(current);
                switch = Some(AppId::Daw);
            }
            Command::LegacyQuit | Command::ProLiveMode(false) => {
                switch = self.legacy_return_app.take();
                if MODEL == Model::Mk2 && switch.is_none() && current == AppId::Daw {
                    switch = Some(AppId::Daw);
                }
                if switch.is_some() {
                    self.reset();
                    if !matches!(
                        current,
                        AppId::Daw | AppId::Boot | AppId::Setup | AppId::PaletteEditor
                    ) {
                        switch = None;
                    }
                    self.enabled = switch == Some(AppId::Daw);
                } else if matches!(command, Command::ProLiveMode(false)) && current == AppId::Daw {
                    self.reset();
                    switch = Some(AppId::Performance);
                }
                if MODEL == Model::Pro && self.legacy_live {
                    self.reply(0x2d, &[1]);
                }
                self.legacy_live = false;
            }
            Command::LegacyLiveLayout(layout) => {
                if MODEL != Model::Mk2 || self.legacy_live {
                    self.enter_legacy_live(current);
                } else {
                    self.enabled = true;
                }
                #[cfg(feature = "launchpad-mk2")]
                {
                    self.session_framebuffer.fill(Light::OFF);
                    self.banks[0] = Bank::new();
                    for (n, f) in self.banks[0].faders.iter_mut().enumerate() {
                        f.cc = 21 + n as u8;
                        f.bipolar = layout == 5;
                        f.value = if f.bipolar { 64 } else { 0 };
                    }
                }
                let faders = match MODEL {
                    Model::Mk2 => (4..=7).contains(&layout),
                    Model::Pro => matches!(layout, 5 | 0x0a..=0x0c),
                    _ => false,
                };
                if MODEL == Model::Pro
                    && faders
                    && let Some(bank) = self.banks.first_mut()
                {
                    for fader in &mut bank.faders {
                        fader.colour = 0;
                    }
                }
                self.change_view(Page::Session, layout, 0, faders.then_some(0));
                switch = Some(AppId::Daw);
            }
            Command::LegacyFaders(entries) => {
                if self.bank.is_none()
                    || MODEL == Model::Mk2
                        && entries
                            .chunks_exact(4)
                            .any(|e| (e[1] != 0) != (self.layout == 5))
                {
                    return (true, None);
                }
                for e in entries.chunks_exact(4) {
                    let Some(b) = self.banks.first_mut() else {
                        return (true, None);
                    };
                    let f = &mut b.faders[e[0] as usize];
                    f.stop();
                    f.bipolar = e[1] != 0;
                    f.cc = 21 + e[0];
                    f.colour = e[2];
                    f.value = e[3];
                }
            }
            #[cfg(feature = "launchpad-mk2")]
            Command::Scroll(p) => self.scroll.start(p),
            Command::LegacyLights(cmd, p) => self.legacy_lights(cmd, p),
        }
        if !matches!(command, Command::Query(_)) {
            self.render();
        }
        (true, switch)
    }

    fn enter_legacy_live(&mut self, current: AppId) {
        self.legacy_return_app.get_or_insert(match current {
            AppId::Programmer | AppId::Daw => current,
            _ => AppId::Performance,
        });
        self.enabled = true;
    }

    fn legacy_index(&self, index: u8) -> Option<u8> {
        let index = MODEL.legacy_top_cc_index(index).unwrap_or(index);
        MODEL.valid_index(index).then_some(index)
    }

    fn legacy_lights(&mut self, cmd: u8, p: &[u8]) {
        match cmd {
            0x0a | 0x0b | 0x23 | 0x28 => {
                let effect = MODEL == Model::Mk2 && matches!(cmd, 0x23 | 0x28);
                for e in p.chunks_exact(if cmd == 0x0b {
                    4
                } else if effect {
                    3
                } else {
                    2
                }) {
                    let e = &e[effect as usize..];
                    if let Some(index) = self.legacy_index(e[0]) {
                        if cmd != 0x0b {
                            self.session_framebuffer[index as usize].palette(
                                match cmd {
                                    0x23 => 1,
                                    0x28 => 2,
                                    _ => 0,
                                },
                                e[1],
                            );
                        } else {
                            self.session_framebuffer[index as usize] = Light {
                                base: [e[1], e[2], e[3]],
                                ..Light::OFF
                            };
                        }
                    }
                }
            }
            0x0e => {
                for i in 0..99 {
                    self.session_framebuffer[i].palette(0, p[0]);
                }
            }
            0x0f => {
                let width = if p[0] == 1 {
                    8
                } else if MODEL == Model::Mk2 {
                    9
                } else {
                    10
                };
                for (n, rgb) in p[1..].chunks_exact(3).enumerate() {
                    let (row, col) = ((n / width) as u8, (n % width) as u8);
                    let index = if p[0] == 1 {
                        (row + 1) * 10 + col + 1
                    } else if MODEL == Model::Mk2 {
                        if row < 8 {
                            (row + 1) * 10 + col + 1
                        } else if col < 8 {
                            91 + col
                        } else {
                            continue;
                        }
                    } else {
                        row * 10 + col
                    };
                    if index != 99 && MODEL.valid_index(index) {
                        self.session_framebuffer[index as usize] = Light {
                            base: [rgb[0], rgb[1], rgb[2]],
                            ..Light::OFF
                        };
                    }
                }
            }
            0x0c | 0x0d => {
                if MODEL == Model::Mk2 {
                    for pair in p.chunks_exact(2) {
                        for i in 0..9 {
                            let (row, col) = if cmd == 0x0c {
                                (i, pair[0])
                            } else {
                                (pair[0], i)
                            };
                            let index = 11 + row * 10 + col;
                            if index < 99 {
                                self.session_framebuffer[index as usize].palette(0, pair[1]);
                            }
                        }
                    }
                } else {
                    for (n, colour) in p[1..].iter().enumerate() {
                        let (row, col) = if cmd == 0x0c {
                            (n as u8, p[0])
                        } else {
                            (p[0], n as u8)
                        };
                        let index = row * 10 + col;
                        if MODEL.valid_index(index) {
                            self.session_framebuffer[index as usize].palette(0, *colour);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    #[inline(never)]
    fn update_fader(f: &mut fader::Fader, channel: u8, cc: u8, value: u8) {
        if f.cc == cc {
            if channel == 5 {
                f.colour = value;
                if f.colour == 0 {
                    f.stop();
                }
            } else if MODEL != Model::Pro || !f.moving() {
                f.stop();
                f.value = value;
            }
        }
    }

    pub fn receive_midi(&mut self, event: MidiEvent) {
        if event.port != MidiPort::Daw || event.data1 > 127 || event.data2 > 127 {
            return;
        }
        let channel = event.status & 15;
        let kind = event.status & 0xf0;
        if !matches!(kind, 0x80 | 0x90 | 0xb0) {
            return;
        }
        if kind == 0xb0
            && ((profile::modern(MODEL) && matches!(channel, 4 | 5))
                || (!profile::modern(MODEL)
                    && self.bank.is_some()
                    && channel == 0
                    && (21..=28).contains(&event.data1)))
        {
            if channel != 5 && MODEL != Model::Mk2 {
                self.cc_values[event.data1 as usize] = event.data2;
            }
            for b in &mut self.banks {
                for f in &mut b.faders {
                    Self::update_fader(f, channel, event.data1, event.data2);
                }
            }
            self.render_faders();
            return;
        }
        let colour = if kind == 0x80 { 0 } else { event.data2 };
        #[cfg(feature = "launchpad-mk2")]
        if matches!(self.layout, 1 | 2) {
            let Some(index) = mk2::user_led(self.layout, channel, kind == 0xb0, event.data1) else {
                return;
            };
            self.session_framebuffer[index as usize]
                .palette(if channel > 2 { 0 } else { channel }, colour);
            self.render_index(index);
            return;
        }
        #[cfg(feature = "launchpad-pro")]
        if self.legacy_live && matches!(self.layout, 1..=3) {
            self.receive_legacy_lights(channel, kind == 0xb0, event.data1, colour);
            return;
        }
        if channel > 2
            || (MODEL == Model::Mk2 && kind == 0xb0 && !(104..=111).contains(&event.data1))
        {
            return;
        }
        let Some(index) = MODEL.physical_index(event.data1, kind == 0xb0) else {
            return;
        };
        self.session_framebuffer[index as usize].palette(channel, colour);
        self.render_index(index);
    }

    #[cfg(feature = "launchpad-pro")]
    fn receive_legacy_lights(&mut self, channel: u8, cc: bool, address: u8, colour: u8) {
        if channel == 5
            && cc
            && self.layout == 3
            && let Some(index) = MODEL.legacy_top_cc_index(address)
        {
            self.session_framebuffer[index as usize].palette(0, colour);
            self.render_index(index);
            return;
        }

        let kind = if cc { 0xb0 } else { 0x90 };
        for index in (1..=99).filter(|&index| MODEL.valid_index(index)) {
            let (status, wire) = self.surface_message(index);
            if status & 0xf0 != kind || wire != address {
                continue;
            }
            let base_channel = status & 15;
            let effect = if channel == base_channel
                || (MODEL == Model::Pro && self.layout == 1 && channel == 9 && is_grid(index))
            {
                0
            } else if channel <= 2 && base_channel != 3 {
                channel
            } else {
                continue;
            };
            self.session_framebuffer[index as usize].palette(effect, colour);
            self.render_index(index);
        }
    }

    #[inline(never)]
    fn chord_control(&self, index: u8) -> bool {
        MODEL == Model::ProMk3
            && self.page == Page::Chord
            && matches!(index, 1..=8 | 10 | 20 | 30 | 40 | 50 | 90 | 99 | 101..=108)
    }

    #[inline(never)]
    fn render_index(&self, index: u8) {
        #[cfg(feature = "launchpad-mk2")]
        if self.scroll.active() && index < 90 {
            return;
        }
        if !self.visible {
            return;
        }
        #[cfg(feature = "launchpad-pro")]
        if index == 99 {
            led::set_raw(index, 0x00ff00); // Match the selected DAW mode in Setup.
            return;
        }
        #[cfg(feature = "launchpad-pro-mk3")]
        {
            #[cfg(corefs)]
            if self.seq_page() && index == 93 {
                led::set_raw(
                    index,
                    if self.enabled && !self.held[90] {
                        0x4d4d4d
                    } else {
                        0
                    },
                );
                return;
            }
            if self.layout == 19 {
                if self.held[90] {
                    led::set_raw(
                        index,
                        if matches!(index, 90 | 94..=97) {
                            0xffae2d
                        } else {
                            0
                        },
                    );
                } else if index == 96 {
                    led::pulse_raw(index, 0x82ff82);
                } else if matches!(index, 90 | 94..=98) || index == 93 && self.enabled {
                    led::set_raw(index, 0x4d4d4d);
                }
                return;
            }
            if self.held[90] && matches!(index, 90 | 93..=98) {
                led::set_raw(
                    index,
                    if matches!(index, 90 | 94..=97) {
                        0xffac2c
                    } else {
                        0
                    },
                );
                return;
            }
            if self.layout == 5 && matches!(index, 94 | 95) {
                led::pulse_raw(index, 0x80ff80);
                return;
            }
            if index == 90 && self.instrument_page() && self.session_framebuffer[90].base == [0; 3]
            {
                led::set_raw(90, 0x303030);
                return;
            }
        }
        if let Some(page) = profile::page_button(MODEL, index) {
            if MODEL == Model::X && self.page == Page::Note && page == Page::Note {
                return;
            }
            if page == Page::Session && !self.enabled {
                led::set_raw(index, 0);
            } else if page == Page::Session && self.session_colours[0] != 0 {
                led::novation_raw(
                    index,
                    self.session_colours[if self.page == page { 0 } else { 1 }],
                );
            } else {
                led::set_raw(
                    index,
                    if self.page == page {
                        0x80ff80
                    } else {
                        0x303030
                    },
                );
            }
        } else if self.page == Page::Session && !(self.bank.is_some() && is_grid(index))
            || self.chord_control(index)
            || (MODEL == Model::ProMk3 && index == 90)
            || MODEL == Model::X && index == 98
        {
            let l = self.session_framebuffer[index as usize];
            led::daw_raw(
                MODEL.led_index(index),
                l.base,
                l.flash.map(|v| led::novation_rgb(v.get() - 1)),
                l.pulsing,
            );
        }
    }

    fn render_faders(&self) {
        #[cfg(feature = "launchpad-mk2")]
        if self.scroll.active() {
            return;
        }
        if !self.visible || !self.enabled {
            return;
        }
        let Some(bank) = self.bank else {
            return;
        };
        let b = &self.banks[bank as usize];
        b.render(0xff, core::convert::identity);
    }

    #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
    pub(super) fn seq_page(&self) -> bool {
        matches!(self.page, Page::Sequencer | Page::Projects)
    }

    // A project scheduled in Projects may reach its boundary while
    // Note, Chord or Custom is in the foreground. Release the old MIDI
    // assignments before applying the new channels and grid.
    #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
    fn apply_pending_project(&mut self) {
        if self.seq.live_changed {
            if self.instrument_page() {
                self.note.on_exit();
            } else if self.custom_page() {
                self.components.on_exit();
            }
            self.seq
                .restore(&mut self.note, &mut self.components.masters);
            self.enter_view();
        }
    }

    #[cfg(all(feature = "launchpad-pro-mk3", feature = "components"))]
    fn render_masters(&self) {
        led::clear();
        for ch in 0..16 {
            let colour = if self.components.masters[self.subpage as usize] == ch {
                0x4dff4d
            } else if self.components.masters.contains(&ch) {
                0x3d1810
            } else {
                0x4d4d4d
            };
            led::set_raw(if ch < 8 { 21 + ch } else { 3 + ch }, colour);
        }
        if !self.held[90] {
            for i in 0..8 {
                led::set_raw(
                    101 + i,
                    if i == self.subpage {
                        0x82ff82
                    } else {
                        0x4d4d4d
                    },
                );
            }
        }
        for i in 90..=98 {
            self.render_index(i);
        }
    }

    fn enter_view(&mut self) {
        #[cfg(feature = "components")]
        if self.visible && self.custom_page() {
            led::clear();
            self.components.on_enter();
        }
        self.render();
    }

    #[inline(never)]
    fn render(&mut self) {
        if !self.visible {
            return;
        }
        #[cfg(all(feature = "launchpad-pro-mk3", feature = "components"))]
        if self.layout == 19 {
            self.render_masters();
            return;
        }
        // Session updates must preserve Custom feedback and held controls.
        #[cfg(feature = "components")]
        if self.custom_page() {
            for i in 90..=98 {
                self.render_index(i);
            }
            return;
        }
        led::clear();
        for i in 0..128 {
            if MODEL.valid_index(i) {
                self.render_index(i);
            }
        }
        #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
        if self.seq_page() {
            self.seq.shift(self.held[90]);
            return;
        }
        self.render_faders();
        #[cfg(feature = "launchpad-mk2")]
        if self.scroll.active() {
            self.scroll.draw();
        }
        #[cfg(any(feature = "launchpad-x", feature = "launchpad-pro-mk3"))]
        if self.instrument_page() {
            #[cfg(feature = "launchpad-pro-mk3")]
            {
                self.note.chord_mode = self.page == Page::Chord;
                self.note.set_editing(self.layout == 5);
            }
            self.note.on_enter();
        }
    }
}

impl App for DawApp {
    fn on_enter(&mut self) {
        if !profile::modern(MODEL) {
            self.enabled = true;
        }
        #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
        {
            self.seq.recall();
            if self.seq.live_changed {
                self.seq
                    .restore(&mut self.note, &mut self.components.masters);
            }
        }
        self.visible = true;
        self.enter_view();
    }

    fn on_exit(&mut self) {
        self.close_live();
        #[cfg(feature = "launchpad-mk2")]
        self.scroll.start(&[]);
        self.visible = false;
    }

    fn on_surface(&mut self, event: SurfaceEvent) {
        let index = event.index;
        if !MODEL.valid_index(index) {
            return;
        }

        // Continue processing releases while the write animation runs.
        #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
        if event.pressed && self.seq_page() && self.seq.busy() {
            return;
        }
        #[cfg(feature = "launchpad-pro-mk3")]
        if event.pressed && !self.held[index as usize] {
            self.navigation.use_page();
        }

        #[cfg(feature = "launchpad-pro-mk3")]
        if index == 90 {
            if self.held[90] != event.pressed {
                self.held[90] = event.pressed;
                self.send_button(90, if event.pressed { 127 } else { 0 });
                #[cfg(feature = "components")]
                if self.layout == 19 {
                    self.render_masters();
                    return;
                }
                self.render_index(90);
                for button in 93..=98 {
                    self.render_index(button);
                }
                #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
                if self.seq_page() {
                    self.seq.shift(event.pressed);
                }
            }
            return;
        }

        #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
        if self.seq_page()
            && (profile::page_button(MODEL, index).is_none()
                || (matches!(index, 97 | 98) && !self.held[index as usize]))
        {
            // The right-hand pages and Track Select buttons behave like the
            // top navigation keys. A tap latches, holding or editing visits.
            let previous = navigation::View {
                page: self.page,
                layout: self.layout,
                subpage: self.subpage,
                bank: self.bank,
            };
            let mute = self.seq.mute_layer();
            self.seq.on_surface(event);
            if !event.pressed
                && let Some(view) = self.navigation.release(index)
            {
                if (self.layout, self.subpage) == (view.layout, view.subpage) {
                    self.query(0);
                } else {
                    self.change_view(view.page, view.layout, view.subpage, view.bank);
                }
                return;
            }
            let next = (self.seq.layout, self.seq.track as u8);
            if (self.layout, self.subpage) != next {
                if event.pressed {
                    self.navigation
                        .enter(index, previous, navigation::SEQUENCER_TICKS);
                }
                (self.layout, self.subpage) = next;
                self.page = if self.layout == 13 {
                    Page::Projects
                } else {
                    Page::Sequencer
                };
                self.query(0);
            } else if mute != self.seq.mute_layer() || self.seq.repeat_layout {
                if self.seq.repeat_layout {
                    self.navigation
                        .enter(index, previous, navigation::SEQUENCER_TICKS);
                }
                self.query(0);
            }
            return;
        }
        #[cfg(all(feature = "launchpad-pro-mk3", feature = "components"))]
        if self.page == Page::Custom
            && (self.layout == 19 && profile::page_button(MODEL, index).is_none()
                || (101..=108).contains(&index))
        {
            if !event.pressed {
                if let Some(view) = self.navigation.release(index) {
                    self.change_view(view.page, view.layout, view.subpage, view.bank);
                }
            } else if matches!(index, 11..=18 | 21..=28) {
                self.components.masters[self.subpage as usize] =
                    if index < 20 { index - 3 } else { index - 21 };
                self.render_masters();
            } else if (101..=108).contains(&index) && !self.held[90] && index - 101 != self.subpage
            {
                self.navigation.enter(
                    index,
                    navigation::View {
                        page: self.page,
                        layout: self.layout,
                        subpage: self.subpage,
                        bank: None,
                    },
                    navigation::HOLD_TICKS,
                );
                self.change_view(Page::Custom, self.layout, index - 101, None);
            }
            return;
        }
        #[cfg(feature = "components")]
        if self.custom_page()
            && profile::page_button(MODEL, index).is_none()
            && !(MODEL == Model::X && index == 98)
        {
            let before = self.components.slot;
            self.components.on_surface(event);
            if before != self.components.slot {
                (self.layout, self.subpage) = self.custom_layout();
                if MODEL == Model::ProMk3 {
                    self.reply(0, &[self.layout, self.subpage, 0]);
                }
            }
            return;
        }

        #[cfg(any(feature = "launchpad-x", feature = "launchpad-pro-mk3"))]
        if self.instrument_page() {
            let instrument_key = if MODEL == Model::ProMk3 && self.page == Page::Chord {
                matches!(index, 60 | 70 | 80)
            } else {
                super::note::BUTTONS[1..].contains(&index)
            };
            if is_grid(index) || instrument_key {
                self.note.on_surface(event);
                return;
            }
            #[cfg(feature = "launchpad-x")]
            if !event.pressed && profile::page_button(MODEL, index) == Some(Page::Note) {
                self.note.on_surface(event);
            }
        }

        if !event.pressed {
            if self.held[index as usize] {
                self.send_button(index, 0);
                self.held[index as usize] = false;
                #[cfg(feature = "launchpad-pro-mk3")]
                if let Some(view) = self.navigation.release(index) {
                    self.change_view(view.page, view.layout, view.subpage, view.bank);
                }
            }
            return;
        }

        if self.held[index as usize] {
            return;
        }

        if let Some(page) = profile::page_button(MODEL, index) {
            #[cfg(feature = "launchpad-pro-mk3")]
            if self.held[90] && matches!(page, Page::Session | Page::Projects) {
                return;
            }
            if page == Page::Session && !self.enabled {
                return;
            }
            self.send_button(index, 127);
            self.held[index as usize] = true;

            #[cfg(feature = "launchpad-pro-mk3")]
            let previous = navigation::View {
                page: self.page,
                layout: self.layout,
                subpage: self.subpage,
                bank: self.bank,
            };
            if MODEL == Model::ProMk3 && self.held[90] && matches!(page, Page::Note | Page::Chord) {
                self.change_view(Page::Note, 5, 0, None);
            } else if MODEL == Model::ProMk3 && self.held[90] && page == Page::Custom {
                #[cfg(all(feature = "launchpad-pro-mk3", feature = "components"))]
                self.change_view(Page::Custom, 19, self.components.slot, None);
            } else if MODEL == Model::ProMk3 && self.held[90] && page == Page::Sequencer {
                #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
                let track = self.seq.track as u8;
                #[cfg(not(all(corefs, feature = "launchpad-pro-mk3")))]
                let track = 0;
                self.change_view(page, 6, track, None);
            } else if self.page != page
                || (MODEL == Model::ProMk3
                    && (matches!(self.layout, 5 | 19)
                        || (page == Page::Sequencer && self.layout != 7)))
            {
                self.select_page(page);
            }
            #[cfg(feature = "launchpad-pro-mk3")]
            if self.layout != previous.layout {
                // In Live the driver only debounces the two sequencer
                // entry keys. A press originating on a sequencer page
                // has already been debounced, regardless of destination.
                let ticks = if matches!(previous.page, Page::Sequencer | Page::Projects)
                    || matches!(index, 97 | 98)
                {
                    navigation::SEQUENCER_TICKS
                } else {
                    navigation::HOLD_TICKS
                };
                self.navigation.enter(index, previous, ticks);
            }
            #[cfg(feature = "launchpad-x")]
            if page == Page::Note {
                self.note.on_surface(event);
            }
            return;
        }

        if !self.enabled {
            return;
        }

        if self.legacy_live && MODEL == Model::Pro && self.layout == 4 && is_grid(index) {
            return;
        }

        #[cfg(feature = "launchpad-pro-mk3")]
        if self.page == Page::Chord && (self.chord_control(index) || matches!(index, 91 | 92)) {
            self.send_button(index, 127);
            self.held[index as usize] = true;
            return;
        }

        if self.page != Page::Session && !(MODEL == Model::X && index == 98) {
            return;
        }

        if let Some(bank) = self.bank {
            if is_grid(index) {
                let b = &mut self.banks[bank as usize];
                let (fader, step) = if b.horizontal {
                    (8 - index / 10, index % 10 - 1)
                } else {
                    (index % 10 - 1, index / 10 - 1)
                };
                let f = &mut b.faders[fader as usize];

                // DAW banks use black as the disabled marker. Custom faders
                // have an explicit assignment and can operate unlit.
                if (MODEL == Model::Mk2 || f.colour != 0) && f.press(step as usize, event.value) {
                    driver::send_midi(
                        MidiPort::Daw,
                        &[
                            if profile::modern(MODEL) { 0xb4 } else { 0xb0 },
                            f.cc,
                            f.value,
                        ],
                    );
                }
                return;
            }
        }

        let velocity = settings::with(|s| {
            if s.velocity_enabled != 0 {
                crate::app::performance::apply_velocity_curve(s.velocity_curve, event.value)
                    .clamp(1, 127)
            } else {
                127
            }
        });

        self.send(
            index,
            if MODEL == Model::Mk2 || MODEL.is_cc(index) {
                127
            } else {
                velocity
            },
        );
        self.held[index as usize] = true;
    }

    fn on_midi(&mut self, event: MidiEvent) {
        #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
        if self.seq_page() {
            self.seq.on_midi(event);
            return;
        } else {
            self.seq.background_midi(event);
            self.apply_pending_project();
            if event.port == MidiPort::Din {
                return;
            }
        }
        #[cfg(feature = "components")]
        if self.custom_page() && event.port == MidiPort::Midi {
            self.components.on_midi(event);
            return;
        }
        // LPX Programmer's Reference, MIDI interfaces: Live navigation uses
        // DAW, while the instrument uses the regular MIDI port.
        #[cfg(any(feature = "launchpad-x", feature = "launchpad-pro-mk3"))]
        if self.instrument_page() && event.port == MidiPort::Midi {
            self.note.on_midi(event);
            return;
        }
        self.receive_midi(event);
    }

    fn on_aftertouch(&mut self, event: AftertouchEvent) {
        #[cfg(feature = "components")]
        if self.custom_page() {
            self.components.on_aftertouch(event);
            return;
        }
        #[cfg(any(feature = "launchpad-x", feature = "launchpad-pro-mk3"))]
        if self.instrument_page() {
            self.note.on_aftertouch(event);
            return;
        }
        if self.page != Page::Session
            || self.bank.is_some()
            || !is_grid(event.index)
            || !self.held[event.index as usize]
        {
            return;
        }
        let (status, note) = self.surface_message(event.index);
        let channel = status & 15;
        match settings::with(|s| s.aftertouch_mode) {
            1 => driver::send_midi(MidiPort::Daw, &[0xa0 | channel, note, event.value.min(127)]),
            2 => driver::send_midi(MidiPort::Daw, &[0xd0 | channel, event.value.min(127)]),
            _ => {}
        }
    }

    fn on_tick(&mut self) {
        if !self.visible {
            return;
        }

        #[cfg(feature = "launchpad-pro-mk3")]
        self.navigation.tick();
        #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
        if self.seq_page() {
            self.seq.on_tick();
            return;
        } else {
            self.seq.background_tick(self.note.root, self.note.scale);
            self.apply_pending_project();
        }

        #[cfg(feature = "components")]
        if self.custom_page() {
            self.components.on_tick();
            return;
        }

        #[cfg(feature = "launchpad-x")]
        if self.page == Page::Note {
            self.note.on_tick();
            return;
        }
        #[cfg(feature = "launchpad-mk2")]
        if self.scroll.active() {
            if self.scroll.tick() {
                self.reply(0x15, &[]);
                if !self.scroll.active() {
                    self.render();
                }
            }
            return;
        }
        let Some(bank) = self.bank else {
            return;
        };

        let b = &mut self.banks[bank as usize];
        for (i, f) in b.faders.iter_mut().enumerate() {
            let moving = f.moving();
            if f.tick() {
                driver::send_midi(
                    MidiPort::Daw,
                    &[
                        if profile::modern(MODEL) { 0xb4 } else { 0xb0 },
                        f.cc,
                        f.value,
                    ],
                );
                if MODEL != Model::Mk2 {
                    self.cc_values[f.cc as usize] = f.value;
                }
            }

            if moving && f.animation_frame() {
                f.render(b.horizontal, i, core::convert::identity);
            }
        }
    }
}
