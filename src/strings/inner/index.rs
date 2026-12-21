// src/strings/inner/index.rs
//
// Finding strings by hash
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use super::{Entry, Inner, NO_ID};

impl Inner {
    /// The ids whose strings share an index key, newest first.
    pub(super) fn list(&self, head: u32) -> impl Iterator<Item = u32> {
        core::iter::successors(Some(head), |&id| {
            let next = self.entries[id as usize].next;
            (next != NO_ID).then_some(next)
        })
    }

    pub(in crate::strings) fn find(&self, s: &[u8], h: u32) -> Option<u32> {
        let head = *self.index.get(&self.key(h))?;
        self.list(head).find(|&id| {
            let e = &self.entries[id as usize];
            e.hash == h
                && e.len as usize == s.len()
                && self.arena.bytes(e.slot, e.len) == s
        })
    }

    pub(super) fn index_remove(&mut self, id: u32) {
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
}
