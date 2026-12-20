// src/strings/freed.rs
//
// Free lists of a global table
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Ids of freed strings, to be used again (see "Free lists" in
//! [`strings`](crate::strings)).

use alloc::vec::Vec;

#[derive(Default)]
pub(super) struct Freed {
    /// Ids with space, by size class, and the classes in use.
    slots: [Vec<u32>; 32],
    classes: u32,
    /// Ids whose space went with its chunk.
    pub(super) slotless: Vec<u32>,
}

impl Freed {
    /// Adds an id that has `cap` bytes of space.
    pub(super) fn put(&mut self, id: u32, cap: u32) {
        let class = cap.ilog2();
        self.slots[class as usize].push(id);
        self.classes |= 1 << class;
    }

    /// Takes an id with space for `need` bytes.
    pub(super) fn take(&mut self, need: u32) -> Option<u32> {
        // Every slot of class k has 2^k bytes or more.
        let first = u32::BITS - (need - 1).leading_zeros();
        let classes = self.classes & u32::MAX.checked_shl(first)?;
        if classes == 0 {
            return None;
        }
        let class = classes.trailing_zeros();
        let ids = &mut self.slots[class as usize];
        let id = ids.swap_remove(0);
        if ids.is_empty() {
            self.classes &= !(1 << class);
        }
        Some(id)
    }

    /// Moves the ids `gone` says to `slotless`.
    pub(super) fn forget(&mut self, mut gone: impl FnMut(u32) -> bool) {
        let mut classes = self.classes;
        while classes != 0 {
            let class = classes.trailing_zeros();
            classes &= classes - 1;
            let ids = &mut self.slots[class as usize];
            ids.retain(|&id| {
                let gone = gone(id);
                if gone {
                    self.slotless.push(id);
                }
                !gone
            });
            if ids.is_empty() {
                self.classes &= !(1 << class);
            }
        }
    }
}
