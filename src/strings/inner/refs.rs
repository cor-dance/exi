// src/strings/inner/refs.rs
//
// References and freeing
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use alloc::vec::Vec;

use super::super::arena::NO_CHUNK;
use super::{Entry, Inner};

impl Inner {
    pub(in crate::strings) fn retain(&mut self, id: u32) {
        let e = &mut self.entries[id as usize];
        assert!(e.refs > 0, "retain of a freed string id");
        assert!(e.refs < u32::MAX - 1, "string reference count overflow");
        e.refs += 1;
    }

    /// Drops a reference. Whether it was the last, with its entry.
    pub(super) fn unref(&mut self, id: u32) -> Option<Entry> {
        let e = &mut self.entries[id as usize];
        assert!(e.refs > 0, "release of a freed string id");
        e.refs -= 1;
        if e.refs > 0 {
            return None;
        }
        self.live_strings -= 1;
        self.live_bytes -= e.len as u64 + 1;
        Some(*e)
    }

    pub(in crate::strings) fn release(&mut self, id: u32) {
        let Some(e) = self.unref(id) else { return };
        self.index_remove(id);
        let last = *self.arena.live(e.slot.chunk) == 1;
        self.free(id, last);
        self.chunk_dec(e.slot.chunk);
    }

    pub(in crate::strings) fn release_all(
        &mut self,
        ids: impl IntoIterator<Item = u32>,
    ) {
        let mut freed = Vec::new();
        for id in ids {
            if let Some(e) = self.unref(id) {
                *self.arena.live(e.slot.chunk) -= 1;
                freed.push(id);
            }
        }
        if freed.is_empty() {
            return;
        }
        if self.live_strings == 0 {
            // Table is now empty: clear index and all dead chunks in
            // one pass. A chunk a pending reservation still counts in
            // keeps its bytes; it is released when the reservation
            // ends.
            self.index.clear();
            self.forget_slots(|_| true);
            for id in freed {
                self.free(id, true);
            }
            self.arena.empty_all();
            return;
        }
        let mut dead_chunks = Vec::new();
        for id in freed {
            self.index_remove(id);
            let chunk = self.entries[id as usize].slot.chunk;
            let dead = *self.arena.live(chunk) == 0;
            self.free(id, dead);
            if dead && !dead_chunks.contains(&chunk) {
                dead_chunks.push(chunk);
            }
        }
        for chunk in dead_chunks {
            self.empty_chunk(chunk);
        }
    }

    /// Lists a freed id, without its slot when the chunk goes too.
    pub(super) fn free(&mut self, id: u32, chunk_dead: bool) {
        let slot = &mut self.entries[id as usize].slot;
        if chunk_dead {
            slot.chunk = NO_CHUNK;
            self.freed.slotless.push(id);
        } else {
            self.freed.put(id, slot.cap);
        }
    }

    /// One fewer live item in `chunk`; releases or resets it at zero.
    pub(super) fn chunk_dec(&mut self, chunk: u32) {
        let live = self.arena.live(chunk);
        *live -= 1;
        if *live == 0 {
            self.empty_chunk(chunk);
        }
    }

    pub(super) fn empty_chunk(&mut self, chunk: u32) {
        self.forget_slots(|c| c == chunk);
        self.arena.empty(chunk);
    }

    /// Freed ids keep no space in the chunks `gone` says.
    pub(super) fn forget_slots(&mut self, gone: impl Fn(u32) -> bool) {
        self.freed.forget(|id| {
            let chunk = &mut self.entries[id as usize].slot.chunk;
            let gone = gone(*chunk);
            if gone {
                *chunk = NO_CHUNK;
            }
            gone
        });
    }
}
