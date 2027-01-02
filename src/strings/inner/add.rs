// src/strings/inner/add.rs
//
// Adding whole strings
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use super::super::arena::{NO_CHUNK, Slot};
use super::{Entry, Inner, NO_ID, limit};
use crate::Result;

impl Inner {
    pub(in crate::strings) fn intern(&mut self, s: &str) -> Result<u32> {
        let h = self.hash.of(s.as_bytes());
        if let Some(id) = self.find(s.as_bytes(), h) {
            self.retain(id);
            return Ok(id);
        }
        self.add_new(s, h)
    }

    /// Adds a string the table does not have. `h` is its hash.
    pub(in crate::strings) fn add_new(
        &mut self,
        s: &str,
        h: u32,
    ) -> Result<u32> {
        self.check_new(s.len())?;
        self.add(s.as_bytes(), h)
    }

    /// Stores a string that is new and within the limits.
    pub(super) fn add(&mut self, s: &[u8], h: u32) -> Result<u32> {
        let len = s.len() as u32;
        let (id, slot) = self.take_slot(len + 1)?;
        self.arena.write(slot, 0, s);
        self.commit(id, slot, len, h);
        Ok(id)
    }

    /// Checks the limits for one more string of `len` bytes.
    pub(super) fn check_new(&self, len: usize) -> Result<()> {
        if len as u64 >= u32::MAX as u64 - 1 {
            return Err(limit("string longer than u32::MAX - 2 bytes"));
        }
        if self.live_strings >= self.cfg.get_max_strings() {
            return Err(limit("global table: max_strings"));
        }
        self.check_bytes(len as u64 + 1)
    }

    pub(super) fn check_bytes(&self, more: u64) -> Result<()> {
        if self.live_bytes + more > self.cfg.get_max_bytes() {
            return Err(limit("global table: max_bytes"));
        }
        Ok(())
    }

    /// An id and space for a new string of `need` bytes, its NUL
    /// included.
    pub(super) fn take_slot(&mut self, need: u32) -> Result<(u32, Slot)> {
        if let Some(id) = self.freed.take(need) {
            return Ok((id, self.entries[id as usize].slot));
        }
        let id = self.new_id()?;
        Ok((id, self.alloc(need)))
    }

    /// An id with no slot: a freed one whose chunk is gone, or a new
    /// one. `ErrorKind::Limit` when ids up to `u32::MAX − 1` are all in
    /// use.
    pub(super) fn new_id(&mut self) -> Result<u32> {
        if let Some(id) = self.freed.slotless.pop() {
            return Ok(id);
        }
        if self.entries.len() as u64 >= u32::MAX as u64 {
            return Err(limit("global table: no id left"));
        }
        self.entries.push(Entry {
            slot: Slot { chunk: NO_CHUNK, start: 0, cap: 0 },
            len: 0,
            hash: 0,
            refs: 0,
            next: NO_ID,
        });
        Ok((self.entries.len() - 1) as u32)
    }

    pub(super) fn alloc(&mut self, need: u32) -> Slot {
        let mut idle = None;
        let slot = self.arena.alloc(need, |chunk| idle = Some(chunk));
        if let Some(chunk) = idle {
            self.forget_slots(|c| c == chunk);
        }
        slot
    }

    /// Makes `id` a live string whose bytes are in `slot`.
    pub(super) fn commit(&mut self, id: u32, slot: Slot, len: u32, hash: u32) {
        self.arena.write(slot, len, &[0]);
        let next = self.index.insert(self.key(hash), id).unwrap_or(NO_ID);
        self.entries[id as usize] = Entry { slot, len, hash, refs: 1, next };
        *self.arena.live(slot.chunk) += 1;
        self.live_strings += 1;
        self.live_bytes += len as u64 + 1;
    }
}
