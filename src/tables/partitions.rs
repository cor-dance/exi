// src/tables/partitions.rs
//
// Partitions of one stream
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! The partitions a session adds to (R1), and what they share with the
//! initial entries.

use alloc::boxed::Box;
use alloc::vec::Vec;

use hashbrown::HashMap;
use rustc_hash::FxBuildHasher;

use super::values::{LocalPart, Slot};
use crate::strings::{
    GlobalStrings, GlobalTable, Kind, Local, Prefix, StrId, Uri, ValueId,
};
use crate::{Error, ErrorKind, NameId, Result};

pub(super) type Map<K, V> = HashMap<K, V, FxBuildHasher>;

pub(super) fn limit(detail: &'static str) -> Error {
    Error::new(ErrorKind::Limit, detail)
}

/// Checks that a partition of `count` entries has a number for one
/// more.
pub(super) fn check_count(count: usize) -> Result<()> {
    if count as u64 >= u32::MAX as u64 - 1 {
        return Err(limit("partition has u32::MAX - 1 entries"));
    }
    Ok(())
}

/// A run of numbered names, and the most recent number of each.
pub(super) struct NamePart<K: Kind> {
    pub(super) ids: Vec<StrId<K>>,
    pub(super) rev: Map<StrId<K>, u32>,
}

impl<K: Kind> Default for NamePart<K> {
    fn default() -> Self {
        NamePart { ids: Vec::new(), rev: Map::default() }
    }
}

impl<K: Kind> NamePart<K> {
    /// Adds a name after `before` others of another run. Returns its
    /// number.
    pub(super) fn push(&mut self, id: StrId<K>, before: usize) -> u32 {
        let n = (before + self.ids.len()) as u32;
        self.ids.push(id);
        self.rev.insert(id, n);
        n
    }

    /// Interns and adds every one of `names`.
    pub(super) fn fill(
        &mut self,
        table: &GlobalTable<K>,
        names: &[alloc::borrow::Cow<'static, str>],
    ) -> Result<()> {
        self.ids.reserve_exact(names.len());
        self.rev.reserve(names.len());
        for name in names {
            self.push(table.intern_id(name)?, 0);
        }
        Ok(())
    }

    pub(super) fn release(&mut self, table: &GlobalTable<K>) {
        if !self.ids.is_empty() {
            table.release_all(self.ids.drain(..));
        }
        self.rev.clear();
    }
}

/// The names of one URI.
#[derive(Default)]
pub(super) struct UriPart {
    pub(super) prefixes: NamePart<Prefix>,
    pub(super) locals: NamePart<Local>,
}

impl UriPart {
    pub(super) fn release(&mut self, g: &GlobalStrings) {
        self.prefixes.release(g.prefixes());
        self.locals.release(g.locals());
    }
}

/// One name partition: the initial entries, then the added ones.
pub(super) struct Names<'p, K: Kind> {
    pub(super) initial: Option<&'p NamePart<K>>,
    pub(super) added: Option<&'p NamePart<K>>,
}

impl<K: Kind> Names<'_, K> {
    #[inline]
    pub(super) fn count(&self) -> u32 {
        let len = |p: Option<&NamePart<K>>| p.map_or(0, |p| p.ids.len());
        (len(self.initial) + len(self.added)) as u32
    }

    #[inline]
    pub(super) fn get(&self, n: u32) -> Option<StrId<K>> {
        let n = n as usize;
        let initial = self.initial.map_or(&[][..], |p| &p.ids);
        match initial.get(n) {
            Some(id) => Some(*id),
            None => self.added?.ids.get(n - initial.len()).copied(),
        }
    }

    /// The most recent number of a name.
    #[inline]
    pub(super) fn find(&self, id: StrId<K>) -> Option<u32> {
        let find = |p: Option<&NamePart<K>>| p?.rev.get(&id).copied();
        find(self.added).or_else(|| find(self.initial))
    }
}

/// The most values and names whose memory the next stream uses again.
const SPARE_VALUES: usize = 256;
const SPARE_NAMES: usize = 64;

/// The partitions of one stream, or of one self-contained element.
#[derive(Default)]
pub(crate) struct Partitions {
    pub(super) uris: NamePart<Uri>,
    /// Indexed by URI number; only populated for URIs with a
    /// session-added prefix or local name.
    pub(super) per_uri: Vec<Option<Box<UriPart>>>,
    pub(super) slots: Vec<Slot>,
    pub(super) next_slot: u32,
    pub(super) global_rev: Map<ValueId, u32>,
    pub(super) local: Map<NameId, LocalPart>,
    pub(super) names: u32,
    pub(super) bytes: u64,
    /// What the next document starts with, kept between streams.
    #[cfg(feature = "exi2")]
    pub(super) seeded: super::embed::Seeded,
}

impl Partitions {
    #[inline]
    pub(super) fn uri_part(&self, uri: u32) -> Option<&UriPart> {
        self.per_uri.get(uri as usize).and_then(|p| p.as_deref())
    }

    pub(super) fn uri_part_mut(&mut self, uri: u32) -> &mut UriPart {
        let idx = uri as usize;
        if idx >= self.per_uri.len() {
            self.per_uri.resize_with(idx + 1, || None);
        }
        self.per_uri[idx].get_or_insert_default()
    }

    pub(super) fn release(&mut self, g: &GlobalStrings) {
        self.uris.release(g.uris());
        for p in self.per_uri.iter_mut().flatten() {
            p.release(g);
        }
        if !self.slots.is_empty() {
            g.values().release_all(self.slots.drain(..).map(|s| s.id));
        }
        self.global_rev.clear();
        self.local.clear();
        #[cfg(feature = "exi2")]
        self.seeded.release(g);
    }

    /// Releases every entry and returns the empty partitions, which
    /// keep their memory for the next stream. Partitions that grew
    /// large give it back.
    pub(super) fn recycle(mut self, g: &GlobalStrings) -> Self {
        #[cfg(feature = "exi2")]
        let seeded = core::mem::take(&mut self.seeded);
        #[cfg(feature = "exi2")]
        let more = seeded.len();
        #[cfg(not(feature = "exi2"))]
        let more = 0;
        let small = self.slots.len() <= SPARE_VALUES + more
            && self.local.len() <= SPARE_NAMES
            && self.names as usize <= SPARE_NAMES + more;
        let mut local = core::mem::take(&mut self.local);
        self.release(g);
        if !small {
            return Partitions {
                #[cfg(feature = "exi2")]
                seeded,
                ..Partitions::default()
            };
        }
        // An empty local partition is the same as none.
        local.values_mut().for_each(LocalPart::clear);
        Partitions {
            local,
            next_slot: 0,
            names: 0,
            bytes: 0,
            #[cfg(feature = "exi2")]
            seeded,
            ..self
        }
    }
}
