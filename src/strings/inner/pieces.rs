// src/strings/inner/pieces.rs
//
// Strings built in pieces
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use super::super::arena::Slot;
use super::super::hash;
use super::{Inner, limit};
use crate::Result;

impl Inner {
    /// Space for a string of at most `max_len` bytes, counted as live.
    pub(in crate::strings) fn reserve(
        &mut self,
        max_len: u32,
    ) -> Result<Slot> {
        if max_len >= u32::MAX - 1 {
            return Err(limit("reservation longer than u32::MAX - 2 bytes"));
        }
        let cap = max_len + 1;
        self.check_bytes(cap as u64)?;
        let slot = self.alloc(cap);
        *self.arena.live(slot.chunk) += 1;
        self.live_bytes += cap as u64;
        Ok(slot)
    }

    /// Ends a reservation without keeping its bytes.
    pub(in crate::strings) fn give_back(&mut self, slot: Slot) {
        self.live_bytes -= slot.cap as u64;
        self.arena.shrink(slot, 0);
        self.chunk_dec(slot.chunk);
    }

    /// Ends a reservation holding a string of `len` bytes: keeps it, or
    /// adds a reference to the equal string the table has.
    pub(in crate::strings) fn finish(
        &mut self,
        slot: Slot,
        len: u32,
    ) -> Result<u32> {
        let bytes = self.arena.bytes(slot, len);
        let h = hash::hash32(bytes);
        if let Some(id) = self.find(bytes, h) {
            self.retain(id);
            self.give_back(slot);
            return Ok(id);
        }
        // The string takes the place of its reservation in the counts.
        self.live_bytes -= slot.cap as u64;
        let id = self.check_new(len as usize).and_then(|()| self.new_id());
        match id {
            Ok(id) => {
                *self.arena.live(slot.chunk) -= 1;
                let slot = self.arena.shrink(slot, len + 1);
                self.commit(id, slot, len, h);
            }
            Err(_) => {
                self.live_bytes += slot.cap as u64;
                self.give_back(slot);
            }
        }
        id
    }
}
