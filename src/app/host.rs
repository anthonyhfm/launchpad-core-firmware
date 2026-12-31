// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use crate::app::boot::BootApp;
use crate::app::daw::DawApp;
use crate::app::palette_editor::PaletteEditorApp;
use crate::app::performance::PerformanceApp;
use crate::app::programmer::ProgrammerApp;
use crate::app::setup::SetupApp;
use crate::app::{AftertouchEvent, App, AppId, MidiEvent, SurfaceEvent};
use crate::sys::led;
use crate::sys::midi::MidiPort;
use crate::sys::rotation;
use crate::sys::settings;
use crate::sys::sysex;

const SETUP_HOLD_TICKS: u16 = 500;
#[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
const LIVE_APP: AppId = AppId::Daw;
#[cfg(all(
    corefs,
    not(any(feature = "launchpad-pro-mk3", feature = "launchpad-mk2"))
))]
const LIVE_APP: AppId = AppId::Sequencer;
#[cfg(feature = "no-setup-btn")]
const SETUP_HOLD_BUTTON_INDEX: u8 = 95;
#[cfg(not(feature = "no-setup-btn"))]
const SETUP_BUTTON_INDEX: u8 = 0;

// Keep the large instrument state last so that the dispatch fields
// remain reachable with small Thumb offsets.
#[cfg_attr(corefs, repr(C))]
pub struct AppHost {
    pub current: AppId,
    previous_app: AppId,
    #[cfg(corefs)]
    apps: super::apps::Apps,
    boot: BootApp,
    setup: SetupApp,
    performance: PerformanceApp,
    #[cfg(any(feature = "launchpad-pro", feature = "compact-note"))]
    note: super::note::NoteApp,
    programmer: ProgrammerApp,
    pending_host_switch: Option<AppId>,
    palette_editor: PaletteEditorApp,
    #[cfg(feature = "no-setup-btn")]
    setup_hold_ticks: u16,
    #[cfg(feature = "no-setup-btn")]
    setup_hold_active: bool,
    #[cfg(not(feature = "no-setup-btn"))]
    setup_button_ticks: u16,
    #[cfg(not(feature = "no-setup-btn"))]
    setup_button_active: bool,
    daw: DawApp,
    #[cfg(all(
        corefs,
        not(any(feature = "launchpad-pro-mk3", feature = "launchpad-mk2"))
    ))]
    sequencer: super::sequencer::Sequencer,
}

impl AppHost {
    #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
    pub(crate) fn sequencer_active(&self) -> bool {
        self.current == AppId::Daw && self.daw.seq_page()
    }

    #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
    pub(crate) fn reading_project(&self) -> bool {
        self.daw.seq.reading()
    }

    pub const fn new(current: AppId) -> Self {
        Self {
            current,
            #[cfg(corefs)]
            apps: super::apps::Apps::new(),
            boot: BootApp::new(),
            setup: SetupApp::new(),
            performance: PerformanceApp::new(),
            #[cfg(any(feature = "launchpad-pro", feature = "compact-note"))]
            note: super::note::NoteApp::new(),
            programmer: ProgrammerApp::new(),
            #[cfg(all(
                corefs,
                not(any(feature = "launchpad-pro-mk3", feature = "launchpad-mk2"))
            ))]
            sequencer: super::sequencer::Sequencer::NEW,
            daw: DawApp::new(),
            pending_host_switch: None,
            palette_editor: PaletteEditorApp::new(),
            previous_app: current,
            #[cfg(feature = "no-setup-btn")]
            setup_hold_ticks: 0,
            #[cfg(feature = "no-setup-btn")]
            setup_hold_active: false,
            #[cfg(not(feature = "no-setup-btn"))]
            setup_button_ticks: 0,
            #[cfg(not(feature = "no-setup-btn"))]
            setup_button_active: false,
        }
    }

    #[inline(never)]
    fn active_app_mut(&mut self) -> &mut dyn App {
        match self.current {
            #[cfg(any(feature = "launchpad-pro", feature = "compact-note"))]
            AppId::Note | AppId::Scale | AppId::Chord => &mut self.note,
            #[cfg(feature = "launchpad-x")]
            AppId::Chord => &mut self.daw.note,
            #[cfg(corefs)]
            AppId::Custom => &mut self.apps,
            AppId::Boot => &mut self.boot,
            AppId::Setup => &mut self.setup,
            AppId::Performance => &mut self.performance,
            AppId::Programmer => &mut self.programmer,
            #[cfg(all(
                corefs,
                not(any(feature = "launchpad-pro-mk3", feature = "launchpad-mk2"))
            ))]
            AppId::Sequencer => &mut self.sequencer,
            AppId::Daw => &mut self.daw,
            AppId::PaletteEditor => &mut self.palette_editor,
        }
    }

    fn enter_current(&mut self) {
        #[cfg(any(feature = "launchpad-pro", feature = "compact-note"))]
        {
            self.note.chord_mode = self.current == AppId::Chord;
            self.note.scale_only = self.current == AppId::Scale;
        }
        #[cfg(feature = "launchpad-x")]
        {
            self.daw.note.chord_mode = self.current == AppId::Chord;
        }
        self.active_app_mut().on_enter();
    }

    pub fn init(&mut self) {
        #[cfg(all(
            corefs,
            not(any(feature = "launchpad-pro-mk3", feature = "launchpad-mk2"))
        ))]
        self.sequencer.init();
        #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
        self.daw.seq.init();
        self.enter_current();
        self.apply_requested_app_switch();
    }

    // Only the Pro MK3 Live instrument may play under Setup.
    #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
    fn setup_over_live(&self) -> bool {
        self.previous_app == LIVE_APP && matches!(self.current, AppId::Setup | AppId::PaletteEditor)
    }

    #[cfg(all(corefs, feature = "components"))]
    fn sequence(&mut self) -> &mut super::sequencer::Sequencer {
        #[cfg(feature = "launchpad-pro-mk3")]
        {
            &mut self.daw.seq
        }
        #[cfg(not(feature = "launchpad-pro-mk3"))]
        {
            &mut self.sequencer
        }
    }

    #[inline(never)]
    pub fn switch(&mut self, app: AppId) {
        if app == self.current {
            return;
        }

        if app == AppId::Setup && self.current != AppId::PaletteEditor {
            self.previous_app = self.current;
        }

        #[cfg(feature = "launchpad-pro")]
        if self.current == AppId::Setup {
            self.note.config = self.setup.config.note;
        }
        #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
        if app == AppId::Setup && self.current == LIVE_APP {
            self.daw.open_setup();
        } else {
            if self.setup_over_live() && !matches!(app, AppId::Setup | AppId::PaletteEditor) {
                if app != LIVE_APP {
                    self.daw.seq.on_exit();
                } else {
                    self.daw.close_setup();
                }
            }
            self.active_app_mut().on_exit();
        }
        #[cfg(not(all(corefs, feature = "launchpad-pro-mk3")))]
        self.active_app_mut().on_exit();

        self.current = app;

        led::clear();

        if app == AppId::Setup {
            self.setup.set_current_mode(self.previous_app);
            #[cfg(feature = "launchpad-pro")]
            {
                self.setup.config.note = self.note.config;
            }
        }

        self.enter_current();
    }

    #[inline(never)]
    pub fn route_surface_event(&mut self, event: SurfaceEvent) {
        // On compact RGB models Session is reserved for the Setup hold gesture.
        // The Setup timer clears setup_hold_active before its synthetic release.
        #[cfg(all(corefs, feature = "no-setup-btn", not(feature = "launchpad-mk2")))]
        if self.current == AppId::Sequencer && event.index == SETUP_HOLD_BUTTON_INDEX {
            if !event.pressed && self.setup_hold_active {
                self.sequencer.on_surface(SurfaceEvent {
                    pressed: true,
                    ..event
                });
            }
            self.handle_setup_hold_button(&event);
            return;
        }

        if event.index != 0 {
            let mut canonical_event = event;
            canonical_event.index = self.to_canonical_index(event.index);

            let active = self.active_app_mut();
            active.on_surface(canonical_event);
            active.on_surface_raw(event);
        }

        #[cfg(feature = "no-setup-btn")]
        if self.handle_setup_hold_button(&event) {
            return;
        }

        #[cfg(not(feature = "no-setup-btn"))]
        if self.handle_setup_button(&event) {
            return;
        }

        self.apply_requested_app_switch();
    }

    // DAW follows physical labels; Setup rotates only its main grid.
    #[inline(never)]
    fn to_canonical_index(&self, raw_index: u8) -> u8 {
        #[cfg(all(
            corefs,
            not(any(feature = "launchpad-pro-mk3", feature = "launchpad-mk2"))
        ))]
        if self.current == AppId::Sequencer {
            return rotation::to_canonical_grid_only(raw_index);
        }
        #[cfg(not(feature = "launchpad-pro-mk3"))]
        if self.current == AppId::Chord {
            return rotation::to_canonical_grid_only(raw_index);
        }
        #[cfg(any(feature = "launchpad-pro", feature = "compact-note"))]
        if matches!(self.current, AppId::Note | AppId::Scale) {
            return rotation::to_canonical_grid_only(raw_index);
        }
        #[cfg(feature = "components")]
        if self.current == AppId::Daw && self.daw.custom_page() {
            return rotation::to_canonical_grid_only(raw_index);
        }
        if self.current == AppId::Daw {
            raw_index
        } else if self.current == AppId::Setup {
            rotation::to_canonical_grid_only(raw_index)
        } else {
            rotation::to_canonical(raw_index)
        }
    }

    #[inline(never)]
    pub fn route_midi_event(&mut self, event: MidiEvent) {
        #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
        if self.setup_over_live() {
            let keys = self.daw.seq_page();
            self.daw.seq.clock(event, keys, false);
        }
        // Only the two Pro sequencers own the physical MIDI input.
        #[cfg(all(corefs, any(feature = "launchpad-pro", feature = "launchpad-pro-mk3")))]
        if event.port == MidiPort::Din {
            #[cfg(feature = "launchpad-pro")]
            if self.current == AppId::Sequencer {
                self.sequencer.on_midi(event);
            }
            #[cfg(feature = "launchpad-pro-mk3")]
            if self.current == AppId::Daw {
                self.daw.on_midi(event);
            }
            return;
        }
        if event.port == MidiPort::Daw {
            #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
            if self.current == AppId::Daw && event.status >= 0xf8 {
                self.daw.on_midi(event);
            }
            if self.current == AppId::Daw && Self::handle_led_tempo_event(&event) {
                return;
            }
            self.daw.receive_midi(event);
            return;
        }

        if self.current == AppId::Daw {
            #[cfg(feature = "components")]
            {
                let led_clock = self.daw.custom_page() && Self::handle_led_tempo_event(&event);
                // Pro MK3's background sequencer also consumes the clock.
                if cfg!(feature = "launchpad-pro-mk3") || !led_clock {
                    self.daw.on_midi(event);
                }
            }
            return;
        }

        #[cfg(all(
            corefs,
            not(any(feature = "launchpad-pro-mk3", feature = "launchpad-mk2"))
        ))]
        if self.current == AppId::Sequencer {
            self.sequencer.on_midi(event);
            Self::handle_led_tempo_event(&event);
            return;
        }
        if Self::handle_led_tempo_event(&event) {
            return;
        }

        if self.current == AppId::Performance {
            self.performance.on_midi(event);
            return;
        }

        self.active_app_mut().on_midi(event);
        self.apply_requested_app_switch();
    }

    #[inline(never)]
    pub fn route_aftertouch_event(&mut self, event: AftertouchEvent) {
        let mut canonical_event = event;
        canonical_event.index = self.to_canonical_index(event.index);

        self.active_app_mut().on_aftertouch(canonical_event);
        self.apply_requested_app_switch();
    }

    /// Run one normal tick, then process at most one storage request.
    /// The flash driver can borrow the same tick during long erases. Advance
    /// the main ticker too so completed ticks are not replayed after commit.
    #[cfg(feature = "components")]
    #[inline(never)]
    pub fn service_usb(
        &mut self,
        ticker: &mut embassy_time::Ticker,
        mut tick: impl FnMut(&mut Self),
    ) {
        tick(self);
        #[cfg(corefs)]
        if self.sequence().pending_transfer() {
            self.service_project(ticker, &mut tick);
            return;
        }
        while let Some(message) = crate::driver::common::usb::dequeue_sysex_message() {
            if self.receive_sysex(
                message.port,
                &message.data[..message.len],
                &mut tick,
                ticker,
            ) {
                break;
            }
        }
    }

    // A project and catalog together use much of the F103 stack. Start
    // the write here after returning from USB, DIN and surface handlers.
    #[cfg(all(corefs, feature = "launchpad-pro"))]
    pub(crate) fn flush_project(
        &mut self,
        sysex: &mut crate::driver::common::usb::midi::SysexReceiver,
    ) -> bool {
        self.sequencer.pending_transfer() && self.commit_project(sysex)
    }

    #[cfg(all(corefs, feature = "launchpad-pro"))]
    #[inline(never)]
    fn commit_project(
        &mut self,
        sysex: &mut crate::driver::common::usb::midi::SysexReceiver,
    ) -> bool {
        use embassy_time::{Duration, Instant};
        let active = self.current == LIVE_APP;
        let mut last = Instant::now();
        let mut job = super::sequencer::Transfer::NEW;
        self.sequencer.prepare_transfer(&mut job);
        let result = job.run(&mut || {
            if !active {
                return;
            }
            let now = Instant::now();
            let period = Duration::from_millis(1);
            while now.duration_since(last) >= period {
                last += period;
                self.sequencer.tick_player(false);
            }
            crate::driver::common::usb::drain_performance(sysex, |event| {
                self.sequencer.clock(event, true, false)
            });
            #[cfg(feature = "launchpad-pro")]
            while let Some(event) = crate::driver::common::din::read() {
                self.sequencer.clock(event, true, false);
            }
        });
        self.sequencer.finish_transfer(&job, result);
        if self.current == LIVE_APP {
            self.sequencer.draw();
        }
        result != Ok(false)
    }

    // Keep the transfer's staging image off the ordinary tick stack.
    // As with Components transfers, run ticks between NOR operations and
    // advance the Embassy deadline so no clock is emitted twice.
    #[cfg(all(corefs, feature = "components"))]
    #[inline(never)]
    fn service_project(
        &mut self,
        ticker: &mut embassy_time::Ticker,
        tick: &mut impl FnMut(&mut Self),
    ) {
        use embassy_time::{Duration, Instant};
        let mut last = Instant::now();
        // Fill a single stack buffer in place. Returning the image by
        // value can cost a second 6 KiB on X and 49 KiB on Pro MK3.
        let mut job = super::sequencer::Transfer::NEW;
        self.sequence().prepare_transfer(&mut job);
        // A Custom Mode selected during a save must wait to read its file.
        self.daw.components.writing = true;
        let result = job.run(&mut || {
            let now = Instant::now();
            let period = Duration::from_millis(1);
            while now.duration_since(last) >= period {
                last += period;
                tick(self);
            }
        });
        ticker.reset_at(last);
        self.sequence().finish_transfer(&job, result);
        // Setup is accessible even while a long save owns the volume.
        // Retry any settings write and refresh the app list now that we
        // can access coreFS again. A Save As can finish after leaving Live.
        settings::retry_deferred();
        if self.current == AppId::Setup {
            self.setup.refresh_modes();
        }
        #[cfg(feature = "launchpad-pro-mk3")]
        if self.current != LIVE_APP && !self.setup_over_live() {
            self.daw.seq.remember(true);
        }
        let visible = self.current == AppId::Daw && self.daw.custom_page();
        self.daw
            .components
            .complete(super::components::Transfer::Handled, visible);
        #[cfg(feature = "launchpad-pro-mk3")]
        let visible = self.sequencer_active();
        #[cfg(not(feature = "launchpad-pro-mk3"))]
        let visible = self.current == LIVE_APP;
        if visible {
            self.sequence().draw();
        }
    }

    /// Return true after a file or Components transaction.
    #[inline(never)]
    pub fn receive_sysex(
        &mut self,
        port: MidiPort,
        data: &[u8],
        #[cfg(feature = "components")] tick: &mut impl FnMut(&mut Self),
        #[cfg(feature = "components")] ticker: &mut embassy_time::Ticker,
    ) -> bool {
        #[cfg(corefs)]
        if port == MidiPort::Midi
            && let Some(changed) = self.apps.receive(data)
        {
            if changed {
                // A removal or replacement can move a different app under the
                // same pad. Require a new selection before starting it.
                if matches!(self.previous_app, AppId::Custom) {
                    self.previous_app = AppId::Performance;
                }
                self.setup.apps_changed(self.current == AppId::Setup);
            }
            if self.current == AppId::Custom {
                self.apply_requested_app_switch();
            }
            return true;
        }
        if port == MidiPort::Daw
            && (sysex::device_inquiry::execute(self.current, port, data)
                || sysex::version_inquiry::execute(self.current, port, data))
        {
            return false;
        }

        #[cfg(feature = "components")]
        if port == MidiPort::Midi {
            let mut last = embassy_time::Instant::now();
            let transfer = super::components::transfer(self.daw.components.slot, data, &mut || {
                let now = embassy_time::Instant::now();
                if now.duration_since(last).as_millis() >= 1
                    && !matches!(
                        self.current,
                        AppId::Setup | AppId::PaletteEditor | AppId::Boot
                    )
                {
                    last += embassy_time::Duration::from_millis(1);
                    self.daw.components.writing = true;
                    tick(self);
                }
            });
            if let Some(transfer) = transfer {
                if self.daw.components.writing {
                    ticker.reset_at(last);
                }
                let visible = self.current == AppId::Daw && self.daw.custom_page();
                self.daw.components.complete(transfer, visible);
                return true;
            }
        }

        if matches!(port, MidiPort::Daw | MidiPort::Midi) {
            let (handled, requested) = self.daw.receive_sysex_for_app(port, data, self.current);
            if let Some(app) = requested {
                self.request_host_switch(app);
            }
            if handled || port == MidiPort::Daw {
                return false;
            }
        }

        sysex::execute(self.current, port, data);
        false
    }

    // Defer host requests until Boot or Setup finishes; the latest request wins.
    fn request_host_switch(&mut self, app: AppId) {
        if matches!(
            self.current,
            AppId::Boot | AppId::Setup | AppId::PaletteEditor
        ) {
            self.pending_host_switch = Some(app);
        } else {
            self.switch(app);
        }
    }

    #[inline(never)]
    pub fn route_tick_event(&mut self) {
        #[cfg(feature = "no-setup-btn")]
        self.tick_setup_hold_button();

        #[cfg(not(feature = "no-setup-btn"))]
        self.tick_setup_button();

        #[cfg(corefs)]
        self.apps.service.expire();
        led::tick();
        #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
        if self.setup_over_live() {
            self.daw.setup_tick();
        }
        self.active_app_mut().on_tick();
        self.apply_requested_app_switch();
    }

    #[inline(never)]
    fn apply_requested_app_switch(&mut self) {
        if let Some(app) = self.active_app_mut().take_requested_app_switch() {
            let app = if self.current == AppId::Boot {
                self.pending_host_switch.take().unwrap_or(app)
            } else {
                app
            };
            // Keep the instrument editor open when its layout toggle is pressed.
            #[cfg(any(feature = "launchpad-pro", feature = "compact-note"))]
            if matches!(self.current, AppId::Note | AppId::Scale)
                && matches!(app, AppId::Note | AppId::Scale)
            {
                self.current = app;
                return;
            }
            self.switch(app);
        }
    }

    fn handle_led_tempo_event(event: &MidiEvent) -> bool {
        match event.status {
            0xfa => {
                led::tempo_start();
                true
            }
            0xf8 => {
                led::tempo_midi_clock();
                true
            }
            0xfc => {
                led::tempo_stop();
                true
            }
            _ => false,
        }
    }

    fn exit_setup(&mut self) {
        let selected = self.setup.finish_setup();
        let pending = self.pending_host_switch.take();
        let app = selected.or(pending).unwrap_or(self.previous_app);
        #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
        let defer = app == LIVE_APP && self.setup_over_live() && self.daw.seq.defer_settings();
        #[cfg(not(all(corefs, feature = "launchpad-pro-mk3")))]
        let defer = false;
        if !defer {
            settings::save();
        }
        #[cfg(corefs)]
        if app == AppId::Custom && self.apps.load(self.setup.custom_index()).is_err() {
            self.previous_app = AppId::Performance;
            self.setup.set_current_mode(self.previous_app);
            self.setup.on_enter();
            return;
        }
        self.switch(app);
    }

    #[cfg(feature = "no-setup-btn")]
    fn handle_setup_hold_button(&mut self, event: &SurfaceEvent) -> bool {
        if event.index != SETUP_HOLD_BUTTON_INDEX {
            return false;
        }

        if self.current == AppId::PaletteEditor {
            return false;
        }

        if self.current == AppId::Boot {
            return true;
        }

        if self.current == AppId::Setup {
            if event.pressed {
                self.exit_setup();
            }

            return true;
        }

        if event.pressed {
            self.setup_hold_ticks = 0;
            self.setup_hold_active = true;
        } else {
            self.setup_hold_active = false;
            self.setup_hold_ticks = 0;
        }

        true
    }

    #[cfg(not(feature = "no-setup-btn"))]
    fn handle_setup_button(&mut self, event: &SurfaceEvent) -> bool {
        if event.index != SETUP_BUTTON_INDEX {
            return false;
        }

        if self.current == AppId::Boot {
            return true;
        }

        if event.pressed {
            if self.current == AppId::Setup {
                self.setup_button_active = false;
                self.setup_button_ticks = 0;
                self.exit_setup();
            } else if self.current == AppId::PaletteEditor {
                self.setup_button_active = false;
                self.setup_button_ticks = 0;
                led::clear();
                settings::save();
                self.switch(AppId::Setup);
            } else {
                self.setup_button_ticks = 0;
                self.setup_button_active = true;
                self.switch(AppId::Setup);
            }
        } else {
            let was_active = self.setup_button_active;
            self.setup_button_active = false;

            if was_active && self.setup_button_ticks >= SETUP_HOLD_TICKS {
                self.exit_setup();
            }
            self.setup_button_ticks = 0;
        }

        true
    }

    #[cfg(not(feature = "no-setup-btn"))]
    fn tick_setup_button(&mut self) {
        if self.setup_button_active {
            self.setup_button_ticks = self.setup_button_ticks.saturating_add(1);
        }
    }

    #[cfg(feature = "no-setup-btn")]
    fn tick_setup_hold_button(&mut self) {
        if !self.setup_hold_active {
            return;
        }

        self.setup_hold_ticks = self.setup_hold_ticks.saturating_add(1);

        if self.setup_hold_ticks >= SETUP_HOLD_TICKS {
            self.setup_hold_active = false;
            self.setup_hold_ticks = 0;

            self.route_surface_event(SurfaceEvent {
                pressed: false,
                index: 95,
                value: 0,
            });

            self.switch(AppId::Setup);
        }
    }
}
