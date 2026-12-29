// src/strings/inner/mod.rs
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

use super::arena::{Arena, Slot};
use super::freed::Freed;
use super::hash::{TableHash, key16};
use super::{GlobalConfig, TableStats};
use crate::{Error, ErrorKind};

mod add;
mod index;
mod pieces;
mod refs;
#[cfg(test)]
mod tests;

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
    pub(super) hash: TableHash,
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
            hash: TableHash::default(),
            arena: Arena::new(cfg.get_chunk_bytes()),
            entries: Vec::new(),
            index: HashMap::with_hasher(FxBuildHasher),
            freed: Freed::default(),
            live_strings: 0,
            live_bytes: 0,
        }
    }

    fn key(&self, h: u32) -> u32 {
        if self.cfg.get_hash_bits() == 16 { key16(h) as u32 } else { h }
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
