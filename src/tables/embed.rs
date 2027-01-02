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
use crate::strings::{GlobalStrings, LocalId, UriId, ValueId};
use crate::{Error, ErrorKind, NameId, OwnedName, Result};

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
        if self.embedding.names.is_none() {
            return Ok(name);
        }
        let (Some(uri), _, Some(local), _) = self.resolve_name_at(false, name)
        else {
            return Err(Error::new(ErrorKind::Internal, "a name without ids"));
        };
        Ok(self.partition_of(uri, local))
    }

    /// The same for a name that may be missing in the name tables.
    fn partition_of(&mut self, uri: UriId, local: LocalId) -> NameId {
        let names = self.embedding.names.get_or_insert_with(Map::default);
        let next = names.len() as u32;
        let g = self.initial.global;
        let n = *names.entry((uri, local)).or_insert_with(|| {
            // References of its own: the name tables may go before the
            // values do.
            g.uris().retain(uri);
            g.locals().retain(local);
            next
        });
        NameId { uri: 0, local: n }
    }

    /// Adds what a document starts with. Call it on new tables, after
    /// [`allow_embedded`](Self::allow_embedded).
    ///
    /// Values are then found by full name, as with embedded fragments:
    /// the seed can hold a value without its name.
    pub(crate) fn seed(&mut self, seed: &Seed) -> Result<()> {
        let mut held = core::mem::take(&mut self.cur.seeded);
        let r = held
            .follow(seed, self.initial.global)
            .and_then(|()| self.add_seeded(&held));
        self.cur.seeded = held;
        r
    }

    fn add_seeded(&mut self, held: &Seeded) -> Result<()> {
        let g = self.initial.global;
        for &(uri, local) in &held.names {
            let uri = match self.uris(false).find(uri) {
                Some(n) => n,
                None => self.add_uri(g.uris().resolve(uri))?,
            };
            if self.find_local(uri, local).is_none() {
                let s = g.locals().resolve(local);
                self.add_local_found(uri, s, Some(Ok(local)))?;
            }
        }
        if !held.values.is_empty() && !self.embeds() {
            self.allow_embedded();
        }
        for &((uri, local), value) in &held.values {
            let text = g.values().resolve(value);
            if self.rules.keeps(text) {
                let name = self.partition_of(uri, local);
                self.add_to(name, text, Ok(value))?;
            }
        }
        Ok(())
    }
}

/// The strings of a [`Seed`], by their global ids, which this holds
/// references to. It lasts from one document to the next: little
/// changes between them.
#[derive(Default)]
pub(super) struct Seeded {
    names: Vec<(UriId, LocalId)>,
    values: Vec<((UriId, LocalId), ValueId)>,
}

impl Seeded {
    pub(super) fn len(&self) -> usize {
        self.names.len().max(self.values.len())
    }

    /// Makes this the same as `seed`.
    fn follow(&mut self, seed: &Seed, g: &GlobalStrings) -> Result<()> {
        let same = |&(uri, local): &(UriId, LocalId), n: &OwnedName| {
            g.locals().resolve(local) == &*n.local
                && g.uris().resolve(uri) == &*n.uri
        };
        let add = |n: &OwnedName| {
            let uri = g.uris().intern(&n.uri)?;
            let local = g.locals().intern(&n.local)?;
            Ok((uri.into_id(), local.into_id()))
        };
        follow(
            &mut self.names,
            &seed.names,
            same,
            |n| release_name(g, n),
            add,
        )?;
        follow(
            &mut self.values,
            &seed.values,
            |(name, value), (n, text)| {
                g.values().resolve(*value) == text && same(name, n)
            },
            |value| release_value(g, value),
            |(n, text)| {
                let value = g.values().intern(text)?;
                Ok((add(n)?, value.into_id()))
            },
        )
    }

    pub(super) fn release(&mut self, g: &GlobalStrings) {
        self.names.drain(..).for_each(|n| release_name(g, &n));
        self.values.drain(..).for_each(|v| release_value(g, &v));
    }
}

fn release_name(g: &GlobalStrings, &(uri, local): &(UriId, LocalId)) {
    g.uris().release(uri);
    g.locals().release(local);
}

fn release_value(
    g: &GlobalStrings,
    (name, value): &((UriId, LocalId), ValueId),
) {
    release_name(g, name);
    g.values().release(*value);
}

/// Makes `held` the same list as `seed`. What was used again or is new
/// is last there, so the rest of `held` stays in place.
fn follow<T, E>(
    held: &mut Vec<T>,
    seed: &[E],
    same: impl Fn(&T, &E) -> bool,
    release: impl Fn(&T),
    add: impl Fn(&E) -> Result<T>,
) -> Result<()> {
    let mut kept = 0;
    held.retain(|h| {
        let stays = seed.get(kept).is_some_and(|e| same(h, e));
        match stays {
            true => kept += 1,
            false => release(h),
        }
        stays
    });
    for e in &seed[kept..] {
        held.push(add(e)?);
    }
    Ok(())
}
