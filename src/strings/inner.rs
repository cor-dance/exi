// src/strings/inner.rs
//
// Entries, index and free lists of a global table
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! The entries of a table and the index that finds them (see "Representation" in [`strings`](crate::strings)).

use alloc::vec::Vec;

use hashbrown::HashMap;
use rustc_hash::FxBuildHasher;

use super::arena::{Arena, NO_CHUNK, Slot};
use super::freed::Freed;
use super::{GlobalConfig, TableStats, hash};
use crate::{Error, ErrorKind, Result};

const NO_ID: u32 = u32::MAX;

#[derive(Copy, Clone)]
struct Entry {
    slot: Slot,
    len: u32,
    hash: u32,
    refs: u32,
    next: u32,
}

pub(super) struct Inner {
    cfg: GlobalConfig,
    pub(super) arena: Arena,
    entries: Vec<Entry>,
    index: HashMap<u32, u32, FxBuildHasher>,
    freed: Freed,
    live_strings: u32,
    live_bytes: u64,
}

fn limit(detail: &'static str) -> Error {
    Error::new(ErrorKind::Limit, detail)
}

impl Inner {
    pub(super) fn new(cfg: GlobalConfig) -> Inner {
        Inner {
            cfg,
            arena: Arena::new(cfg.get_chunk_bytes()),
            entries: Vec::new(),
            index: HashMap::with_hasher(FxBuildHasher),
            freed: Freed::default(),
            live_strings: 0,
            live_bytes: 0,
        }
    }

    fn key(&self, h: u32) -> u32 {
        if self.cfg.get_hash_bits() == 16 { hash::key16(h) as u32 } else { h }
    }

    fn live_entry(&self, id: u32) -> &Entry {
        let e = &self.entries[id as usize];
        debug_assert!(e.refs > 0, "resolve of a freed string id");
        e
    }

    pub(super) fn bytes(&self, id: u32) -> &[u8] {
        let e = self.live_entry(id);
        self.arena.bytes(e.slot, e.len)
    }

    /// A pointer to the string's bytes and the NUL after them.
    #[cfg(feature = "dom")]
    pub(super) fn cptr(&self, id: u32) -> *const u8 {
        self.arena.ptr(self.live_entry(id).slot)
    }

    pub(super) fn refs(&self, id: u32) -> u32 {
        self.entries.get(id as usize).map_or(0, |e| e.refs)
    }

    /// The ids whose strings share an index key, newest first.
    fn list(&self, head: u32) -> impl Iterator<Item = u32> {
        core::iter::successors(Some(head), |&id| {
            let next = self.entries[id as usize].next;
            (next != NO_ID).then_some(next)
        })
    }

    pub(super) fn find(&self, s: &[u8], h: u32) -> Option<u32> {
        let head = *self.index.get(&self.key(h))?;
        self.list(head).find(|&id| {
            let e = &self.entries[id as usize];
            e.hash == h
                && e.len as usize == s.len()
                && self.arena.bytes(e.slot, e.len) == s
        })
    }

    fn index_remove(&mut self, id: u32) {
        let Entry { hash, next, .. } = self.entries[id as usize];
        let key = self.key(hash);
        let head = self.index.get_mut(&key).expect("live string");
        if *head == id {
            if next == NO_ID {
                self.index.remove(&key);
            } else {
                *head = next;
            }
            return;
        }
        let mut prev = *head as usize;
        while self.entries[prev].next != id {
            prev = self.entries[prev].next as usize;
        }
        self.entries[prev].next = next;
    }

    // ----- adding -----

    pub(super) fn intern(&mut self, s: &str) -> Result<u32> {
        let h = hash::hash32(s.as_bytes());
        if let Some(id) = self.find(s.as_bytes(), h) {
            self.retain(id);
            return Ok(id);
        }
        self.check_new(s.len())?;
        self.add(s.as_bytes(), h)
    }

    /// Stores a string that is new and within the limits.
    fn add(&mut self, s: &[u8], h: u32) -> Result<u32> {
        let len = s.len() as u32;
        let (id, slot) = self.take_slot(len + 1)?;
        self.arena.write(slot, 0, s);
        self.commit(id, slot, len, h);
        Ok(id)
    }

    /// Checks the limits for one more string of `len` bytes.
    fn check_new(&self, len: usize) -> Result<()> {
        if len as u64 >= u32::MAX as u64 - 1 {
            return Err(limit("string longer than u32::MAX - 2 bytes"));
        }
        if self.live_strings >= self.cfg.get_max_strings() {
            return Err(limit("global table: max_strings"));
        }
        self.check_bytes(len as u64 + 1)
    }

    fn check_bytes(&self, more: u64) -> Result<()> {
        if self.live_bytes + more > self.cfg.get_max_bytes() {
            return Err(limit("global table: max_bytes"));
        }
        Ok(())
    }

    /// An id and space for a new string of `need` bytes, its NUL
    /// included.
    fn take_slot(&mut self, need: u32) -> Result<(u32, Slot)> {
        if let Some(id) = self.freed.take(need) {
            return Ok((id, self.entries[id as usize].slot));
        }
        let id = self.new_id()?;
        Ok((id, self.alloc(need)))
    }

    /// An id with no slot: a freed one whose chunk is gone, or a new
    /// one. `ErrorKind::Limit` when ids up to `u32::MAX − 1` are all in
    /// use.
    fn new_id(&mut self) -> Result<u32> {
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

    fn alloc(&mut self, need: u32) -> Slot {
        let mut idle = None;
        let slot = self.arena.alloc(need, |chunk| idle = Some(chunk));
        if let Some(chunk) = idle {
            self.forget_slots(|c| c == chunk);
        }
        slot
    }

    /// Makes `id` a live string whose bytes are in `slot`.
    fn commit(&mut self, id: u32, slot: Slot, len: u32, hash: u32) {
        self.arena.write(slot, len, &[0]);
        let next = self.index.insert(self.key(hash), id).unwrap_or(NO_ID);
        self.entries[id as usize] = Entry { slot, len, hash, refs: 1, next };
        *self.arena.live(slot.chunk) += 1;
        self.live_strings += 1;
        self.live_bytes += len as u64 + 1;
    }

    // ----- strings in pieces -----

    /// Space for a string of at most `max_len` bytes, counted as live.
    pub(super) fn reserve(&mut self, max_len: u32) -> Result<Slot> {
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
    pub(super) fn give_back(&mut self, slot: Slot) {
        self.live_bytes -= slot.cap as u64;
        self.arena.shrink(slot, 0);
        self.chunk_dec(slot.chunk);
    }

    /// Ends a reservation holding a string of `len` bytes: keeps it, or
    /// adds a reference to the equal string the table has.
    pub(super) fn finish(&mut self, slot: Slot, len: u32) -> Result<u32> {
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

    // ----- references -----

    pub(super) fn retain(&mut self, id: u32) {
        let e = &mut self.entries[id as usize];
        assert!(e.refs > 0, "retain of a freed string id");
        assert!(e.refs < u32::MAX - 1, "string reference count overflow");
        e.refs += 1;
    }

    /// Drops a reference. Whether it was the last, with its entry.
    fn unref(&mut self, id: u32) -> Option<Entry> {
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

    pub(super) fn release(&mut self, id: u32) {
        let Some(e) = self.unref(id) else { return };
        self.index_remove(id);
        let last = *self.arena.live(e.slot.chunk) == 1;
        self.free(id, last);
        self.chunk_dec(e.slot.chunk);
    }

    pub(super) fn release_all(&mut self, ids: impl IntoIterator<Item = u32>) {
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
    fn free(&mut self, id: u32, chunk_dead: bool) {
        let slot = &mut self.entries[id as usize].slot;
        if chunk_dead {
            slot.chunk = NO_CHUNK;
            self.freed.slotless.push(id);
        } else {
            self.freed.put(id, slot.cap);
        }
    }

    /// One fewer live item in `chunk`; releases or resets it at zero.
    fn chunk_dec(&mut self, chunk: u32) {
        let live = self.arena.live(chunk);
        *live -= 1;
        if *live == 0 {
            self.empty_chunk(chunk);
        }
    }

    fn empty_chunk(&mut self, chunk: u32) {
        self.forget_slots(|c| c == chunk);
        self.arena.empty(chunk);
    }

    /// Freed ids keep no space in the chunks `gone` says.
    fn forget_slots(&mut self, gone: impl Fn(u32) -> bool) {
        self.freed.forget(|id| {
            let chunk = &mut self.entries[id as usize].slot.chunk;
            let gone = gone(*chunk);
            if gone {
                *chunk = NO_CHUNK;
            }
            gone
        });
    }

    pub(super) fn stats(&self) -> TableStats {
        let (chunks, allocated) = self.arena.size();
        let lists = self.index.values().map(|&id| self.list(id).count());
        TableStats {
            strings: self.live_strings,
            bytes: self.live_bytes,
            free_bytes: allocated - self.live_bytes,
            chunks,
            longest_list: lists.max().unwrap_or(0) as u32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::GlobalStrings;

    #[test]
    fn identical_hashes_survive_batch_removal() -> crate::Result<()> {
        let mut table = Inner::new(GlobalConfig::new().hash_bits(32));
        // Force the same full hash and length for three different
        // strings.
        for byte in b"abc" {
            table.add(&[*byte], 42)?;
        }
        let find = |s| table.find(s, 42).unwrap();
        let (a, b, c) = (find(b"a"), find(b"b"), find(b"c"));
        table.release_all([b, a]);
        assert_eq!(table.find(b"b", 42), None);
        assert_eq!(table.find(b"c", 42), Some(c));
        assert_eq!(table.stats().longest_list, 1);
        Ok(())
    }

    #[test]
    fn colliding_strings_stay_distinct() -> crate::Result<()> {
        let mut seen = alloc::collections::BTreeMap::new();
        let (x, y) = (0..)
            .map(|i| alloc::format!("s{i}"))
            .find_map(|s| {
                seen.insert(hash::key16(hash::hash32(s.as_bytes())), s.clone())
                    .map(|o| (o, s))
            })
            .unwrap();
        let g = GlobalStrings::new(GlobalConfig::new())?; // 16-bit keys
        let (hx, hy) = (g.values().intern(&x)?, g.values().intern(&y)?);
        assert_ne!(hx.id(), hy.id());
        assert_eq!(
            (g.values().get(&x), g.values().get(&y)),
            (Some(hx.id()), Some(hy.id()))
        );
        assert_eq!(g.values().stats().longest_list, 2);
        drop(hx);
        assert_eq!(g.values().get(&x), None);
        assert_eq!(g.values().get(&y), Some(hy.id()));
        let hx = g.values().intern(&x)?;
        drop(hx);
        assert_eq!(g.values().get(&y), Some(hy.id()));
        assert_eq!(g.values().stats().longest_list, 1);
        drop(hy);
        assert_eq!(g.values().stats().longest_list, 0);
        Ok(())
    }
}
