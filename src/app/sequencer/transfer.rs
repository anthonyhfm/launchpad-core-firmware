// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

//! Pro MK3 project transfers. Work on a private image while flash is busy.
//! The regular application tick still owns the player, surface and MIDI.
use super::{NONE, Project, Sequencer, project};
use crate::storage::Result;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Request {
    Idle,
    Save(u8),
    Clear(u8),
    Open(u8),
    Queue(u8),
    Remember(u8),
}

use Request::*;

// Lives on the stack only during a transfer. In particular this is never
// a borrow of the player or of a project which can still record new notes.
pub(crate) struct Transfer {
    request: Request,
    source: u8,
    image: Project,
}

impl Transfer {
    pub const NEW: Self = Self {
        request: Idle,
        source: 0,
        image: Project::ZERO,
    };

    pub(crate) fn run(&mut self, poll: &mut dyn FnMut()) -> Result<()> {
        match self.request {
            Save(slot) => self.image.save_with(slot, poll),
            Clear(slot) => {
                self.image.init();
                project::remove_with(slot, poll)
            }
            Open(slot) | Queue(slot) => self.image.stage(slot, poll).map(|_| ()),
            Remember(slot) => project::remember_with(slot, poll),
            Idle => unreachable!(),
        }
    }
}

impl Sequencer {
    pub(crate) fn reading(&self) -> bool {
        matches!(self.slots.active, Open(_) | Queue(_))
    }

    pub(crate) fn pending_transfer(&self) -> bool {
        self.slots.request != Idle
    }

    pub(super) fn destination(&self) -> Option<u8> {
        [self.slots.request, self.slots.active]
            .into_iter()
            .find_map(|op| match op {
                Save(slot) => Some(slot),
                _ => None,
            })
    }

    pub(super) fn save(&mut self, slot: u8) {
        self.slots.saving = false;
        self.slots.request = Save(slot);
        // Feedback and the key guard start with the user's gesture, even
        // when there are more sectors to program than fit in the animation.
        self.feedback(true);
    }

    pub(crate) fn prepare_transfer(&mut self, job: &mut Transfer) {
        // Keep the request slot free for the next physical selection.
        // Long writes can outlast the 400 ms guard on a full project.
        let request = core::mem::replace(&mut self.slots.request, Idle);
        self.slots.active = request;
        job.request = request;
        job.source = self.slots.current;
        let image = &mut job.image;
        if matches!(request, Save(_)) {
            image.clone_from(&self.project);
            for (t, chain) in image.chains.iter_mut().enumerate() {
                *chain = self.selected_chain(t);
            }
            image.arrangement = [
                if self.player.queued_scene != NONE {
                    self.player.queued_scene
                } else {
                    self.player.scene
                },
                self.player.scene_start,
                self.player.scene_end,
                self.player.mute,
            ];
            image.color = self.slots.save_color;
        }
    }

    pub(crate) fn finish_transfer(&mut self, job: &Transfer, result: Result<()>) {
        if core::mem::replace(&mut self.slots.active, Idle) != job.request {
            // Stop during read-ahead cancels the queued launch.
            return;
        }
        if let Remember(slot) = job.request {
            if result.is_ok() {
                self.slots.remembered = slot;
            }
            return;
        }
        if result.is_err() {
            if matches!(job.request, Queue(_)) {
                self.player.queued_project = NONE;
                self.player.lead_in = None;
            }
            self.feedback(false);
            return;
        }
        match job.request {
            Save(slot) => {
                self.slots.colors[slot as usize] = job.image.color;
                if self.slots.current == job.source {
                    self.select_slot(slot);
                    self.project.color = job.image.color;
                }
                if self.player.queued_project == slot {
                    self.queued.clone_from(&job.image);
                }
            }
            Queue(_) => {
                self.queued.clone_from(&job.image);
                self.activate_if_ready();
            }
            Clear(slot) | Open(slot) => {
                if matches!(job.request, Clear(_)) {
                    self.slots.colors[slot as usize] = NONE;
                }
                self.queued.clone_from(&job.image);
                self.activate(slot);
            }
            _ => {}
        }
    }

    // 483 takes about 17 ms from the preload clock to releasing the
    // old gates on an occupied slot. Empty slots switch immediately.
    // The full image must also have passed all validation checks.
    pub(super) fn activate_if_ready(&mut self) -> bool {
        let slot = self.player.queued_project;
        if !self.player.load_due() || self.slots.delay != 0 {
            return false;
        }
        if self.slots.active == Queue(slot) || self.slots.request == Queue(slot) {
            // End the old gates even when a last-moment change is still
            // reading the new file. Never play partially decoded data.
            for t in 0..4 {
                self.player.silence(t);
            }
            if matches!(self.player.lead_in, Some(remaining) if remaining > 0) {
                self.slots.pending_downbeat = true;
            }
            return false;
        }
        // The switch was on time but the read can finish partway into
        // the first pulse. Deliver that attack only while it is current.
        let attack = self.slots.pending_downbeat && self.player.lead_in == Some(0);
        self.activate(slot);
        if attack {
            self.player.attack(&self.project);
        }
        true
    }

    // No flash operations on the downbeat. Only a fully validated image
    // can replace the working copy.
    pub(super) fn activate(&mut self, slot: u8) {
        let old_channel = self.channel();
        self.finish_take(NONE);
        self.release();
        for t in 0..4 {
            self.player.silence(t);
        }
        self.player.queued_project = NONE;
        self.project.clone_from(&self.queued);
        if self.channel() != old_channel {
            self.release_input(old_channel);
        }
        self.load_arrangement();
        self.player.load_project(&self.project, true);
        self.select_slot(slot);
        self.live_changed = true;
        self.lower_pads = 0;
        self.select_position();
    }
}
