// src/tables/session.rs
//
// The string tables of one stream
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use alloc::vec::Vec;
use core::cell::Cell;

use super::partitions::Partitions;
use super::{Initial, ValueRules};
use crate::{Error, ErrorKind, Limits, Result};

/// EXI's string tables for one stream (R1), as arrays of global ids.
///
/// Dropping a session releases its references.
pub struct SessionTables<'a> {
    pub(super) initial: &'a Initial<'a>,
    pub(super) rules: ValueRules,
    pub(super) max_names: u32,
    pub(super) max_bytes: u64,
    pub(super) cur: Partitions,
    pub(super) stack: Vec<Partitions>,
    pub(super) names_total: u32,
    pub(super) bytes_total: u64,
    /// Writers look up values by `ValueId` (`find_value`); readers only
    /// index forward by partition number and can skip maintaining
    /// `global_rev` / `lp.rev`.
    pub(super) track_value_rev: bool,
    /// The URI found or added last: most names share it with the one
    /// before.
    pub(super) last_uri: Cell<u32>,
    #[cfg(feature = "exi2")]
    pub(super) embedding: super::embed::Embedding<'a>,
    /// What masks the next sensitive value.
    #[cfg(feature = "exi2")]
    pub(crate) masks: Option<crate::exi2::sensitive::Masks>,
}

impl<'a> SessionTables<'a> {
    /// Tables holding only the initial entries.
    pub fn new(
        initial: &'a Initial<'a>,
        rules: ValueRules,
        limits: &Limits,
    ) -> Self {
        SessionTables {
            initial,
            rules,
            max_names: limits.get_max_names(),
            max_bytes: limits.get_max_string_table_bytes(),
            cur: Partitions::default(),
            stack: Vec::new(),
            names_total: 0,
            bytes_total: 0,
            track_value_rev: true,
            last_uri: Cell::new(0),
            #[cfg(feature = "exi2")]
            embedding: Default::default(),
            #[cfg(feature = "exi2")]
            masks: None,
        }
    }

    /// Tables for a reader: forward value lookup only, without reverse
    /// value hash maps.
    pub(crate) fn new_for_reader(
        initial: &'a Initial<'a>,
        rules: ValueRules,
        limits: &Limits,
    ) -> Self {
        let mut t = Self::new(initial, rules, limits);
        t.track_value_rev = false;
        t
    }

    /// Empties the current partitions and takes their memory, for the
    /// tables of the next stream.
    pub(crate) fn take_spare(&mut self) -> Partitions {
        core::mem::take(&mut self.cur).recycle(self.initial.global)
    }

    /// Uses the memory of an earlier stream's tables. Call it on new
    /// tables.
    pub(crate) fn use_spare(&mut self, spare: Partitions) {
        debug_assert_eq!((self.cur.names, self.cur.slots.len()), (0, 0));
        self.cur = spare;
    }

    pub fn rules(&self) -> ValueRules {
        self.rules
    }

    // ----- Self-contained elements (R7) -----

    /// Enters a self-contained element: moves the current partitions
    /// onto an internal stack and starts again from the initial
    /// entries, with empty value partitions and the slot counter at 0
    /// (R7). The limits keep counting what was moved aside.
    pub fn begin_self_contained(&mut self) {
        self.stack.push(core::mem::take(&mut self.cur));
    }

    /// Leaves the innermost self-contained element: drops the
    /// partitions used inside it, releasing their references, and puts
    /// back the ones moved aside by the matching [`begin_self_contained`](Self::begin_self_contained).
    ///
    /// # Errors
    ///
    /// `ErrorKind::State` when no self-contained element is open.
    /// Nothing is changed.
    pub fn end_self_contained(&mut self) -> Result<()> {
        let saved = self.stack.pop().ok_or_else(|| {
            Error::new(ErrorKind::State, "no self-contained element is open")
        })?;
        let mut inner = core::mem::replace(&mut self.cur, saved);
        self.names_total -= inner.names;
        self.bytes_total -= inner.bytes;
        inner.release(self.initial.global);
        Ok(())
    }

    /// Self-contained elements now open.
    pub fn depth(&self) -> u32 {
        self.stack.len() as u32
    }
}

impl core::fmt::Debug for SessionTables<'_> {
    /// Shows the partition counts, the depth and the limit counters,
    /// not the strings.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SessionTables")
            .field("uris", &self.uri_count())
            .field("values", &self.global_value_count())
            .field("depth", &self.depth())
            .field("names_added", &self.names_total)
            .field("bytes", &self.bytes_total)
            .finish()
    }
}

impl Drop for SessionTables<'_> {
    fn drop(&mut self) {
        let g = self.initial.global;
        self.cur.release(g);
        for p in &mut self.stack {
            p.release(g);
        }
        #[cfg(feature = "exi2")]
        self.embedding.release(g);
    }
}
