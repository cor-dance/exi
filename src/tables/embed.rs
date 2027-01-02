// src/tables/embed.rs
//
// Tables of embedded fragments (EXI 2)
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! An embedded fragment has name tables of its own, from its grammar's
//! initial entries, and shares the document's value tables.
//!
//! Local value partitions go by the full name of the element or
//! attribute. A [`NameId`] is a pair of numbers in one set of name
//! tables, and names something else in another, so a document that may
//! embed fragments numbers the names that have values itself.

use alloc::vec::Vec;

use super::partitions::{Map, Partitions};
use super::{Initial, LocalPart, SessionTables};
use crate::exi2::Seed;
use crate::strings::{GlobalStrings, LocalId, UriId};
use crate::{Error, ErrorKind, NameId, Result};

#[derive(Default)]
pub(super) struct Embedding<'a> {
    /// The names around each open fragment, innermost last.
    outer: Vec<(Partitions, &'a Initial<'a>, u32)>,
    /// Names with values, by their global ids, which this holds
    /// references to. `None` in a document that embeds nothing.
    names: Option<Map<(UriId, LocalId), u32>>,
}

impl Embedding<'_> {
    pub(super) fn release(&mut self, g: &GlobalStrings) {
        for (p, ..) in &mut self.outer {
            p.release(g);
        }
        for ((uri, local), _) in self.names.iter_mut().flat_map(Map::drain) {
            g.uris().release(uri);
            g.locals().release(local);
        }
    }
}

impl<'a> SessionTables<'a> {
    /// The document may embed fragments. Call it before the first
    /// value.
    pub(crate) fn allow_embedded(&mut self) {
        self.embedding.names = Some(Map::default());
    }

    /// Enters a fragment coded with the grammar of `initial`, which has
    /// to be attached to the same global strings.
    pub(crate) fn begin_embedded(&mut self, initial: &'a Initial<'a>) {
        debug_assert!(core::ptr::eq(initial.global, self.initial.global));
        let names = Partitions {
            uris: core::mem::take(&mut self.cur.uris),
            per_uri: core::mem::take(&mut self.cur.per_uri),
            ..Partitions::default()
        };
        let outer = core::mem::replace(&mut self.initial, initial);
        self.embedding.outer.push((names, outer, self.cur.names));
    }

    /// Leaves the innermost fragment and drops its names.
    pub(crate) fn end_embedded(&mut self) -> Result<()> {
        let (names, initial, count) =
            self.embedding.outer.pop().ok_or_else(|| {
                Error::new(ErrorKind::Internal, "no embedded fragment")
            })?;
        let mut inner = Partitions {
            uris: core::mem::replace(&mut self.cur.uris, names.uris),
            per_uri: core::mem::replace(&mut self.cur.per_uri, names.per_uri),
            ..Partitions::default()
        };
        inner.release(self.initial.global);
        // max_string_table_bytes goes on counting their octets.
        self.names_total -= self.cur.names - count;
        self.cur.names = count;
        self.initial = initial;
        Ok(())
    }

    /// The URI with number `n` around the innermost fragment.
    pub(crate) fn uri_around(&self, n: u32) -> Option<&str> {
        let (names, initial, _) = self.embedding.outer.last()?;
        let id = super::partitions::Names {
            initial: Some(&initial.uris),
            added: Some(&names.uris),
        }
        .get(n)?;
        Some(self.global_ref().uris().resolve(id))
    }

    /// The key of the local value partition of `name`: its own number,
    /// or that of its full name.
    #[inline]
    pub(super) fn partition(&self, name: NameId) -> Option<NameId> {
        let Some(names) = &self.embedding.names else { return Some(name) };
        let (uri, _, local, _) = self.resolve_name_at(false, name);
        let n = *names.get(&(uri?, local?))?;
        Some(NameId { uri: 0, local: n })
    }

    /// Whether values are found by full name.
    pub(crate) fn embeds(&self) -> bool {
        self.embedding.names.is_some()
    }

    /// The local value partition of a name that may be missing in the
    /// name tables.
    pub(crate) fn local_values_of(
        &self,
        uri: &str,
        local: &str,
    ) -> Option<&LocalPart> {
        let g = self.global_ref();
        let key = (g.uris().get(uri)?, g.locals().get(local)?);
        let n = *self.embedding.names.as_ref()?.get(&key)?;
        self.cur.local.get(&NameId { uri: 0, local: n })
    }

    /// [`partition`](Self::partition), numbering a new name.
    pub(super) fn new_partition(&mut self, name: NameId) -> Result<NameId> {
        if let Some(key) = self.partition(name) {
            return Ok(key);
        }
        let (uri, _, local, _) = self.resolve_name_at(false, name);
        let g = self.initial.global;
        let uri = uri.map_or("", |id| g.uris().resolve(id));
        let local = local.map_or("", |id| g.locals().resolve(id));
        self.partition_of(uri, local)
    }

    /// The same for a name that may be missing in the name tables.
    fn partition_of(&mut self, uri: &str, local: &str) -> Result<NameId> {
        let g = self.initial.global;
        // References of its own: the name tables may go before the
        // values do.
        let uri = g.uris().intern_id(uri)?;
        let local = match g.locals().intern_id(local) {
            Ok(local) => local,
            Err(e) => {
                g.uris().release(uri);
                return Err(e);
            }
        };
        let names = self.embedding.names.get_or_insert_with(Map::default);
        if let Some(&n) = names.get(&(uri, local)) {
            g.uris().release(uri);
            g.locals().release(local);
            return Ok(NameId { uri: 0, local: n });
        }
        let n = names.len() as u32;
        names.insert((uri, local), n);
        Ok(NameId { uri: 0, local: n })
    }

    /// Adds what a document starts with. Call it on new tables, after
    /// [`allow_embedded`](Self::allow_embedded).
    ///
    /// Values are then found by full name, as with embedded fragments:
    /// the seed can hold a value without its name.
    pub(crate) fn seed(&mut self, seed: &Seed) -> Result<()> {
        for n in &seed.names {
            let uri = match self.find_uri_str(&n.uri) {
                Some(uri) => uri,
                None => self.add_uri(&n.uri)?,
            };
            self.find_or_add_local(uri, &n.local)?;
        }
        if !seed.values.is_empty() && !self.embeds() {
            self.allow_embedded();
        }
        for (n, text) in &seed.values {
            if self.rules.keeps(text) {
                let name = self.partition_of(&n.uri, &n.local)?;
                self.add_to(name, text)?;
            }
        }
        Ok(())
    }
}
