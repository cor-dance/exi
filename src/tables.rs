// src/tables.rs
//
// Stream string tables
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! This module is written so the tables can be implemented from it
//! alone. It states every rule EXI sets for string tables. The EXI
//! section each rule comes from is named in brackets for reviewers; the
//! implementation does not need it.
//!
//! # What a session's tables are
//!
//! An EXI encoder and decoder each keep string tables for one stream.
//! Both add the same strings in the same order, so a number means the
//! same string on both sides. Every rule below exists for that: if this
//! code adds, skips or removes one entry differently from
//! another implementation, every later number differs and the stream
//! decodes as wrong data.
//!
//! [`SessionTables`] are those tables. Each entry is the id of a string
//! in the [`GlobalStrings`], so a string is stored once however
//! many sessions use it. The numbers are exactly EXI's; sharing changes
//! nothing a stream writes.
//!
//! The tables do not read or write EXI. The reader and writer call them
//! in the order the stream needs.
//!
//! # Partitions (R1) [EXI §7.3.1]
//!
//! | Partition | How many | Holds |
//! |---|---|---|
//! | URI | one | namespace URIs |
//! | Prefix | one per URI | prefixes declared for that URI |
//! | Local name | one per URI | local names of elements and attributes in that namespace |
//! | Global value | one | every value kept, in one numbering |
//! | Local value | one per name ([`NameId`]) | the values of that name, in a second numbering |
//!
//! Every partition numbers its entries from 0. The local value
//! partition of a name holds the values of attributes with that name
//! and the character content of elements with that name: an element and
//! an attribute with the same URI and local name share one partition.
//! (To be confirmed against a fixture from a second implementation
//! before this module is marked done.)
//!
//! # Initial entries (R2) [EXI App. D]
//!
//! Every stream starts with these entries, in this order. Value
//! partitions start empty.
//!
//! | URI number | URI | Prefixes | Local names |
//! |---|---|---|---|
//! | 0 | `""` (no namespace) | `""` | none |
//! | 1 | `http://www.w3.org/XML/1998/namespace` | `xml` | `base`, `id`, `lang`, `space` |
//! | 2 | `http://www.w3.org/2001/XMLSchema-instance` | `xsi` | `nil`, `type` |
//! | 3, only when a schema is used | `http://www.w3.org/2001/XMLSchema` | none | the 46 built-in type names, sorted: `ENTITIES`, `ENTITY`, `ID`, `IDREF`, `IDREFS`, `NCName`, `NMTOKEN`, `NMTOKENS`, `NOTATION`, `Name`, `QName`, `anySimpleType`, `anyType`, `anyURI`, `base64Binary`, `boolean`, `byte`, `date`, `dateTime`, `decimal`, `double`, `duration`, `float`, `gDay`, `gMonth`, `gMonthDay`, `gYear`, `gYearMonth`, `hexBinary`, `int`, `integer`, `language`, `long`, `negativeInteger`, `nonNegativeInteger`, `nonPositiveInteger`, `normalizedString`, `positiveInteger`, `short`, `string`, `time`, `token`, `unsignedByte`, `unsignedInt`, `unsignedLong`, `unsignedShort` |
//!
//! With a schema, its target namespaces that are not already listed
//! follow URI 3, sorted. Each URI's local-name partition then holds its
//! entries above plus every name the schema declares in that namespace,
//! the whole partition sorted, duplicates removed. A schema adds
//! no prefixes. "Sorted" means by Unicode code point, which for UTF-8
//! is byte order: Rust's `str` ordering. So `"Z"` sorts before `"a"`,
//! and `"é"` after `"z"`.
//!
//! # Names (R3) [EXI §7.3.2]
//!
//! A URI, prefix or local name sent as a literal is added after it,
//! with the next number in its partition. Names are never removed
//! during a stream.
//!
//! # Values (R4, R5, R6, R11) [EXI §7.3.3, Profile §4]
//!
//! **R4: which values are added.** A value sent as a literal is added
//! only when all three hold:
//!
//! 1. `valuePartitionCapacity` is not 0;
//! 2. the value has at least one character, so the empty value is never
//!    added;
//! 3. the value has at most `valueMaxLength` characters, when that
//!    option is set.
//!
//! Characters are Unicode code points, what `str::chars` yields, not
//! bytes.
//!
//! **R5: where.** An added value goes into the global value partition
//! and into the local value partition of its name, each with that
//! partition's next number.
//!
//! **R6: a full global partition.** When `valuePartitionCapacity` is
//! set and the global partition holds that many values, the next value
//! added takes the slot of the oldest. A slot counter goes 0, 1, …,
//! capacity − 1, then back to 0, and the slot it points at is the
//! global number of the value added. The value that was in that slot is
//! removed from the global partition and from its local partition. Its
//! local number is permanently unassigned: the local partition keeps
//! counting from where it was, and the number is never given to another
//! value. Names are never removed this way; only values.
//!
//! **R11: no local partitions.** With the EXI Profile parameter
//! `localValuePartitions` set to 0, values go only into the global
//! partition, and only global numbers exist.
//!
//! # Self-contained elements (R7) [EXI §8.4.3]
//!
//! Inside a self-contained element the tables are saved, reset to the
//! initial entries (R2), and restored when the element ends.
//! Self-contained elements can nest.
//! [`SessionTables::begin_self_contained`] and
//! [`SessionTables::end_self_contained`] do this, keeping the saved
//! partitions on a stack inside the session.
//!
//! # One stream (R8) [EXI §7.3]
//!
//! Tables last for one stream. The next stream starts again from R2
//! with a new `SessionTables`.
//!
//! # Order of additions (R9) [EXI §9.3]
//!
//! The tables add entries in the order they are called. With
//! compression or pre-compression the stream holds values in channel
//! order, not document order, and the reader and writer must call the
//! tables in channel order.
//!
//! # Finding values (R10) [C14N §4.5.6]
//!
//! A value may be sent by its local number or its global number.
//! [`SessionTables::find_value`] returns the local number when there is
//! one, then the global number. Canonical EXI requires that order, and
//! other writers lose nothing by it.
//!
//! # Duplicates
//!
//! The reader adds what the stream says. An encoder may send a literal
//! for a string the table already holds, and then the table holds it
//! twice, under two numbers, as the encoder does. Lookups find the most
//! recent number. A libexi writer always looks first, so it never
//! adds a duplicate.
//!
//! # Writer policy
//!
//! libexi writers leave `valuePartitionCapacity` unset, so their value
//! partitions only grow. When a session reaches
//! `Limits::max_string_table_bytes` it returns `ErrorKind::Limit`, and
//! the application starts a new stream. The tables do not decide this:
//! they apply the [`ValueRules`] they are given. R6 exists for streams
//! from other encoders.
//!
//! # References
//!
//! Every entry a session adds holds one reference to its global string
//! (one per value addition, for its global and local entry together).
//! Initial entries are held by [`Initial`], once for all its sessions.
//! Dropping a `SessionTables`, or ending a self-contained element,
//! releases the references of what it drops; strings no one references
//! are freed.
//!
//! # Counts, not widths
//!
//! The number of bits a number takes on the wire depends on how many
//! entries its partition has. The tables report the counts
//! ([`SessionTables::uri_count`] and the others) and the codec computes
//! the widths. [`SessionTables::local_value_count`] counts every number
//! ever assigned in that partition, permanently unassigned ones
//! included.
//!
//! # Representation
//!
//! | Part | Representation |
//! |---|---|
//! | Initial entries | Held by [`Initial`]: ids and a reverse map per partition, built once. A session refers to them and stores only what it adds, so creating a session copies nothing |
//! | URIs, prefixes, local names | Per partition: the initial part from `Initial`, then a `Vec` of added ids, and a reverse map (`hashbrown::HashMap`, `FxBuildHasher`) from id to its most recent number |
//! | Global values | `Vec<Slot>` with `Slot { id: ValueId, name: NameId }`, grown up to the capacity, then reused by the slot counter; a reverse map from id to its most recent slot |
//! | Local values | `HashMap<NameId, LocalPartition>`, with `LocalPartition { base: u32, live: VecDeque<ValueId>, reverse: HashMap<ValueId, u32> }`. Live numbers are `base .. base + live.len()`; numbers below `base` are permanently unassigned |
//! | Self-contained stack | `Vec` of saved partition sets, innermost last |
//! | Counts | names added, and bytes referenced (see Limits), over the current and saved partitions together |
//!
//! Why a queue is enough for local partitions: values enter the global
//! partition in time order and R6 removes them in the same order,
//! oldest first. Each local partition receives its values in time order
//! too. So the value R6 removes is always the oldest live value of
//! its own local partition: its front. Removing it is
//! `live.pop_front()` and `base += 1`. Memory is bounded by the live
//! values, not by every value ever added.
//!
//! On removal, drop a reverse-map entry only when it points at the
//! number or slot being removed; with duplicates it may point at a
//! newer one.
//!
//! # Limits
//!
//! | Limit | Counts | When exceeded |
//! |---|---|---|
//! | [`Limits::max_names`] | URIs, prefixes and local names this session added, all kinds together, saved partitions included. Initial entries do not count | `ErrorKind::Limit` |
//! | [`Limits::max_string_table_bytes`] | UTF-8 bytes of every name this session added, plus every value now in its global value partition, saved partitions included. Initial entries do not count. A removed value (R6) stops counting. The check is `bytes − removed + added ≤ limit`, so exactly the limit is allowed | `ErrorKind::Limit` |
//! | Numbers per partition | `0 ..= u32::MAX − 1` | `ErrorKind::Limit` |
//! | Global table limits | [`GlobalConfig`](crate::strings::GlobalConfig) | `ErrorKind::Limit` |
//!
//! On any error, nothing is changed, and the session stays usable.

use alloc::vec::Vec;

use self::partitions::Partitions;
use crate::{Error, ErrorKind, Limits, Result};

mod cache;
mod initial;
mod names;
mod partitions;
#[cfg(test)]
mod tests;
mod values;

pub(crate) use self::cache::NameCache;
pub use self::initial::{Initial, InitialEntries};

/// The stream options that govern value partitions (R4, R6, R11).
///
/// [`unbounded`](ValueRules::unbounded) is EXI's default: no capacity,
/// no maximum length, local partitions on.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ValueRules {
    capacity: Option<u32>,
    max_length: Option<u32>,
    local_partitions: bool,
}

impl ValueRules {
    pub const fn unbounded() -> Self {
        ValueRules { capacity: None, max_length: None, local_partitions: true }
    }
    /// `valuePartitionCapacity`: `None` for no limit.
    pub const fn capacity(self, n: Option<u32>) -> Self {
        ValueRules { capacity: n, ..self }
    }
    /// `valueMaxLength`, in characters: `None` for no limit.
    pub const fn max_length(self, n: Option<u32>) -> Self {
        ValueRules { max_length: n, ..self }
    }
    pub const fn get_local_partitions(&self) -> bool {
        self.local_partitions
    }
    pub const fn get_capacity(&self) -> Option<u32> {
        self.capacity
    }

    /// R4: is the literal `s` added to the tables?
    pub fn keeps(&self, s: &str) -> bool {
        let short = match self.max_length {
            // At most a character per byte: most need no count.
            Some(max) => {
                let max = max as usize;
                s.len() <= max || s.chars().count() <= max
            }
            None => true,
        };
        self.capacity != Some(0) && !s.is_empty() && short
    }
}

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

/// EXI's string tables for one stream (R1), as arrays of global ids.
///
/// Dropping a session releases its references.
pub struct SessionTables<'a> {
    initial: &'a Initial<'a>,
    rules: ValueRules,
    max_names: u32,
    max_bytes: u64,
    cur: Partitions,
    stack: Vec<Partitions>,
    names_total: u32,
    bytes_total: u64,
    /// Writers look up values by `ValueId` (`find_value`); readers only index
    /// forward by partition number and can skip maintaining `global_rev` /
    /// `lp.rev`.
    track_value_rev: bool,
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
        }
    }

    /// Tables for a reader: forward value lookup only, without reverse value
    /// hash maps.
    pub(crate) fn new_for_reader(
        initial: &'a Initial<'a>,
        rules: ValueRules,
        limits: &Limits,
    ) -> Self {
        let mut t = Self::new(initial, rules, limits);
        t.track_value_rev = false;
        t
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
    }
}
