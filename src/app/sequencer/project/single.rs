// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

//! One CoreFW project on the original Pro, X, Mini MK3 and MK2.
use super::*;

// Keep the first CoreFW slot compatible with earlier builds. The device
// never reads, writes or deletes the other slots or their startup marker.
const FILE: &str = "/seq00";

#[derive(Clone, Copy)]
enum State {
    Unopened,
    Saved(u32),
    Protected,
}

pub(crate) struct Autosave {
    state: State,
}

impl Autosave {
    pub const NEW: Self = Self {
        state: State::Unopened,
    };

    fn checksum(&self, p: &Project) -> u32 {
        p.contents(&p.header(), &p.chains)
            .into_iter()
            .fold(!0, storage::update_crc)
    }

    /// The only load is into a fresh buffer on first entry. This avoids
    /// staging a second 1–6 KiB project on the small devices' stacks.
    pub fn open(&mut self, p: &mut Project) -> Result<bool> {
        match self.state {
            State::Unopened => {}
            State::Saved(_) => return Ok(false),
            State::Protected => return Err(Error::Corrupt),
        }
        match storage::read_stream(FILE, |r| p.read(r)) {
            Ok(()) | Err(Error::NotFound) => {}
            Err(e) => {
                // Never autosave a partial decode over a damaged file.
                *p = Project::ZERO;
                p.init();
                self.state = State::Protected;
                return Err(e);
            }
        }
        self.state = State::Saved(self.checksum(p));
        Ok(true)
    }

    #[cfg(test)]
    #[inline(never)]
    pub fn commit(&mut self, p: &Project) -> Result<bool> {
        let mut job = Transfer::NEW;
        self.transfer(p, &mut job);
        let result = job.run(&mut || {});
        self.complete(&job);
        result
    }

    pub fn transfer(&self, p: &Project, job: &mut Transfer) {
        job.state = self.state;
        job.len = 0;
        for block in p.contents(&p.header(), &p.chains) {
            let at = job.len;
            job.len += block.len();
            job.bytes[at..job.len].copy_from_slice(block);
        }
    }

    pub fn complete(&mut self, job: &Transfer) {
        // The user may have picked new chains during the write.
        self.state = job.state;
    }
}

// X and Mini MK3 can erase external NOR while processing a new Start.
// Snapshot exactly the bytes to save, and only while a transfer runs.
const FILE_SIZE: usize = 233 + CAPACITY * 6;
pub(crate) struct Transfer {
    state: State,
    len: usize,
    bytes: [u8; FILE_SIZE],
}

impl Transfer {
    pub const NEW: Self = Self {
        state: State::Unopened,
        len: 0,
        bytes: [0; FILE_SIZE],
    };

    pub fn run(&mut self, poll: &mut dyn FnMut()) -> Result<bool> {
        let State::Saved(previous) = self.state else {
            return Err(Error::Corrupt);
        };
        let data = &self.bytes[..self.len];
        let current = storage::update_crc(!0, data);
        if current == previous {
            return Ok(false);
        }
        // Keep the previous checksum on failure. The next Stop retries.
        storage::write_atomic_with(FILE, data, poll)?;
        self.state = State::Saved(current);
        Ok(true)
    }
}
