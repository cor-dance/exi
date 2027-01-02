// src/tables/values.rs
//
// Value partitions of a stream
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Values (R4, R5, R6, R10, R11).

use alloc::collections::VecDeque;

use super::SessionTables;
use super::names::Found;
use super::partitions::{Map, check_count, limit};
use crate::strings::{Value, ValueId};
use crate::{Error, ErrorKind, NameId, Result};

/// Where a value was found (R10).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ValueHit {
    /// Its number in the name's local value partition.
    Local(u32),
    /// Its number in the global value partition.
    Global(u32),
    /// Not in this session's tables: send it as a literal.
    Miss,
}

/// A value of the global partition, and the local one it is also in.
#[derive(Copy, Clone)]
pub(super) struct Slot {
    pub(super) id: ValueId,
    name: NameId,
    len: u32,
}

/// The local value partition of one name.
#[derive(Default)]
pub(crate) struct LocalPart {
    base: u32,
    live: VecDeque<ValueId>,
    rev: Map<ValueId, u32>,
}

impl LocalPart {
    pub(crate) fn count(&self) -> u32 {
        self.base + self.live.len() as u32
    }

    pub(super) fn clear(&mut self) {
        self.base = 0;
        self.live.clear();
        self.rev.clear();
    }

    pub(crate) fn get(&self, n: u32) -> Option<ValueId> {
        self.live.get(n.checked_sub(self.base)? as usize).copied()
    }
}

impl SessionTables<'_> {
    /// The text of a value this session's tables hold.
    pub(crate) fn global_value_text(&self, id: ValueId) -> &str {
        self.initial.global.values().resolve(id)
    }

    /// Values now in the global value partition: at most the capacity.
    pub fn global_value_count(&self) -> u32 {
        self.cur.slots.len() as u32
    }
    /// Numbers ever assigned in the local value partition of `name`,
    /// permanently unassigned ones included (R6). 0 without local
    /// partitions (R11).
    pub fn local_value_count(&self, name: NameId) -> u32 {
        self.local_values(name).map_or(0, LocalPart::count)
    }
    pub fn global_value(&self, n: u32) -> Option<ValueId> {
        self.cur.slots.get(n as usize).map(|s| s.id)
    }
    pub(crate) fn local_values(&self, name: NameId) -> Option<&LocalPart> {
        self.cur.local.get(&self.partition(name)?)
    }
    /// The value's local number if it has one, else its global number
    /// (R10).
    pub fn find_value(&self, name: NameId, id: ValueId) -> ValueHit {
        if self.rules.local_partitions {
            if let Some(&n) =
                self.local_values(name).and_then(|lp| lp.rev.get(&id))
            {
                return ValueHit::Local(n);
            }
        }
        let slot = self.cur.global_rev.get(&id);
        slot.map_or(ValueHit::Miss, |&slot| ValueHit::Global(slot))
    }

    /// Adds a value sent as a literal for `name`. Returns its global
    /// id, or `None` when R4 does not keep it, in which case nothing
    /// changes. When the global partition is full, the oldest value is
    /// removed first (R6).
    ///
    /// # Errors
    ///
    /// - `ErrorKind::Arg` when `name` is not a name this session has.
    /// - `ErrorKind::Limit` for [`Limits::max_string_table_bytes`], a
    ///   full partition or a full global table.
    ///
    /// Nothing is changed on error.
    ///
    /// R4 and R5: the empty value is skipped; a kept value has both
    /// numbers.
    ///
    /// `valueMaxLength` counts characters, not bytes.
    ///
    /// Capacity 0 keeps nothing; without local partitions only global
    /// numbers exist (R11).
    ///
    /// Duplicates: lookups find the most recent; removing the older
    /// copy leaves the newer.
    ///
    /// The byte limit: names and values count, exactly the limit is
    /// allowed, and a removed value makes room (R6).
    pub fn add_value(
        &mut self,
        name: NameId,
        s: &str,
    ) -> Result<Option<ValueId>> {
        self.check_name_id(name)?;
        if !self.rules.keeps(s) {
            return Ok(None);
        }
        self.check_value(s.len())?;
        let name = self.new_partition(name)?;
        let found = self.initial.global.values().find_id(s);
        self.add_to(name, s, found).map(Some)
    }

    /// Adds a value to the local partition with the key `name`. `found`
    /// is what a search for it gave.
    pub(super) fn add_to(
        &mut self,
        name: NameId,
        s: &str,
        found: Found<Value>,
    ) -> Result<ValueId> {
        self.check_value(s.len())?;
        let id = self.initial.global.values().intern_found(s, found)?;
        self.place_value(name, id, s.len() as u32);
        Ok(id)
    }

    /// What a writer does with a value: [`find_value`], and
    /// [`add_value`] on a miss, with one search of the global table.
    ///
    /// [`find_value`]: Self::find_value
    /// [`add_value`]: Self::add_value
    pub(crate) fn find_or_add_value(
        &mut self,
        name: NameId,
        s: &str,
    ) -> Result<ValueHit> {
        self.check_name_id(name)?;
        // R4: never added, so never found.
        if !self.rules.keeps(s) {
            return Ok(ValueHit::Miss);
        }
        let values = self.initial.global.values();
        let found = values.find_id(s);
        if let Ok(id) = found {
            let hit = self.find_value(name, id);
            if hit != ValueHit::Miss {
                return Ok(hit);
            }
        }
        self.check_value(s.len())?;
        let name = self.new_partition(name)?;
        let id = values.intern_found(s, found)?;
        self.place_value(name, id, s.len() as u32);
        Ok(ValueHit::Miss)
    }

    /// The global value count after `added` more values: it stops at
    /// the capacity (R6).
    pub(crate) fn global_value_count_after(&self, added: u32) -> u32 {
        let n = self.global_value_count().saturating_add(added);
        self.rules.capacity.map_or(n, |cap| n.min(cap))
    }

    fn check_name_id(&self, name: NameId) -> Result<()> {
        if name.uri >= self.uri_count()
            || name.local >= self.local_count(name.uri)
        {
            return Err(Error::new(
                ErrorKind::Arg,
                "name not in the session's tables",
            ));
        }
        Ok(())
    }

    /// The key of the local value partition of `name`. Only a document
    /// with embedded fragments (EXI 2) has other keys.
    #[cfg(not(feature = "exi2"))]
    #[inline]
    fn partition(&self, name: NameId) -> Option<NameId> {
        Some(name)
    }
    #[cfg(not(feature = "exi2"))]
    #[inline]
    fn new_partition(&mut self, name: NameId) -> Result<NameId> {
        Ok(name)
    }

    /// Checks the value limits for adding `len` bytes; the bytes of the
    /// value R6 would remove are taken off first.
    fn check_value(&self, len: usize) -> Result<()> {
        let oldest = self.cur.slots.get(self.cur.next_slot as usize);
        let removed = oldest.map_or(0, |v| v.len as u64);
        if self.bytes_total - removed + len as u64 > self.max_bytes {
            return Err(limit("max_string_table_bytes"));
        }
        match oldest {
            Some(_) => Ok(()),
            None => check_count(self.cur.slots.len()),
        }
    }

    /// Adds `id` (whose reference the session now owns) as a value of
    /// `name` with `len` bytes.
    fn place_value(&mut self, name: NameId, id: ValueId, len: u32) {
        let new = Slot { id, name, len };
        let slot = self.cur.next_slot;
        if let Some(&oldest) = self.cur.slots.get(slot as usize) {
            self.remove_value(slot, oldest);
            self.cur.slots[slot as usize] = new;
        } else {
            self.cur.slots.push(new);
        }
        self.cur.next_slot = slot + 1;
        if self.rules.capacity == Some(slot + 1) {
            self.cur.next_slot = 0;
        }
        if self.track_value_rev {
            self.cur.global_rev.insert(id, slot);
        }
        if self.rules.local_partitions {
            let lp = self.cur.local.entry(name).or_default();
            if self.track_value_rev {
                lp.rev.insert(id, lp.count());
            }
            lp.live.push_back(id);
        }
        self.bytes_total += len as u64;
        self.cur.bytes += len as u64;
    }

    /// Removes the oldest value, which is in `slot` (R6).
    fn remove_value(&mut self, slot: u32, oldest: Slot) {
        let Slot { id, name, len } = oldest;
        if self.cur.global_rev.get(&id) == Some(&slot) {
            self.cur.global_rev.remove(&id);
        }
        if let Some(lp) = self.cur.local.get_mut(&name) {
            let front = lp
                .live
                .pop_front()
                .expect("the evicted value is its partition's oldest");
            debug_assert_eq!(front, id);
            if lp.rev.get(&id) == Some(&lp.base) {
                lp.rev.remove(&id);
            }
            lp.base += 1;
        }
        self.initial.global.values().release(id);
        self.bytes_total -= len as u64;
        self.cur.bytes -= len as u64;
    }
}
