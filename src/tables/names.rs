// src/tables/names.rs
//
// URIs, prefixes and local names of a stream
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! URIs, prefixes and local names (R2, R3).
//!
//! Methods ending in `_at` take `outer`: whether to read the tables of
//! the element around the innermost self-contained one.

use super::SessionTables;
use super::partitions::{NamePart, Names, Partitions, check_count, limit};
use crate::strings::{
    GlobalStrings, GlobalTable, Kind, Local, LocalId, Prefix, PrefixId, StrId,
    Uri, UriId,
};
use crate::{Error, ErrorKind, NameId, Result};

/// What `GlobalTable::find_id` returns.
pub(super) type Found<K> = core::result::Result<StrId<K>, u32>;

impl<'a> SessionTables<'a> {
    #[inline]
    fn active(&self, outer: bool) -> &Partitions {
        if outer { self.stack.last().unwrap_or(&self.cur) } else { &self.cur }
    }

    #[inline]
    pub(super) fn uris(&self, outer: bool) -> Names<'_, Uri> {
        Names {
            initial: Some(&self.initial.uris),
            added: Some(&self.active(outer).uris),
        }
    }

    #[inline]
    fn prefixes(&self, outer: bool, uri: u32) -> Names<'_, Prefix> {
        Names {
            initial: self
                .initial
                .per_uri
                .get(uri as usize)
                .map(|p| &p.prefixes),
            added: self.active(outer).uri_part(uri).map(|p| &p.prefixes),
        }
    }

    #[inline]
    fn locals(&self, outer: bool, uri: u32) -> Names<'_, Local> {
        Names {
            initial: self.initial.per_uri.get(uri as usize).map(|p| &p.locals),
            added: self.active(outer).uri_part(uri).map(|p| &p.locals),
        }
    }

    // ----- URIs -----

    pub fn uri_count(&self) -> u32 {
        self.uris(false).count()
    }
    pub(crate) fn uri_at(&self, outer: bool, n: u32) -> Option<UriId> {
        self.uris(outer).get(n)
    }
    pub(crate) fn uri_str_at(&self, outer: bool, n: u32) -> Option<&str> {
        self.uri_at(outer, n).map(|id| self.global_ref().uris().resolve(id))
    }
    pub fn uri_str(&self, n: u32) -> Option<&str> {
        self.uri_str_at(false, n)
    }
    /// The most recent number of a URI.
    pub fn find_uri_str(&self, s: &str) -> Option<u32> {
        let uris = self.uris(false);
        if s.is_empty() && !self.initial.uris.ids.is_empty() {
            if self.cur.uris.ids.is_empty() {
                return Some(0);
            }
            return uris.find(self.initial.uris.ids[0]);
        }
        let last = self.last_uri.get();
        if self.uri_str(last) == Some(s) {
            return Some(last);
        }
        let n = uris.find(self.global_ref().uris().get(s)?)?;
        self.last_uri.set(n);
        Some(n)
    }

    /// Adds a URI sent as a literal, with the next number, even when
    /// the URI is already present (see "Duplicates").
    ///
    /// # Errors
    ///
    /// `ErrorKind::Limit` for [`Limits::max_names`],
    /// [`Limits::max_string_table_bytes`], a full partition or a full
    /// global table. Nothing is changed.
    ///
    /// [`Limits::max_names`] counts the names this session added;
    /// initial entries are free.
    pub fn add_uri(&mut self, s: &str) -> Result<u32> {
        let before = self.initial.uris.ids.len();
        let table = self.initial.global.uris();
        let count = self.uri_count();
        let n = self.add(s, None, count, table, before, |c| &mut c.uris)?;
        self.last_uri.set(n);
        Ok(n)
    }

    // ----- Prefixes -----

    /// Prefixes in the partition of URI number `uri`; 0 when out of
    /// range.
    pub fn prefix_count(&self, uri: u32) -> u32 {
        self.prefixes(false, uri).count()
    }
    pub(crate) fn prefix_str_at(
        &self,
        outer: bool,
        uri: u32,
        n: u32,
    ) -> Option<&str> {
        let id = self.prefixes(outer, uri).get(n)?;
        Some(self.global_ref().prefixes().resolve(id))
    }
    pub fn prefix_str(&self, uri: u32, n: u32) -> Option<&str> {
        self.prefix_str_at(false, uri, n)
    }
    pub fn find_prefix(&self, uri: u32, id: PrefixId) -> Option<u32> {
        self.prefixes(false, uri).find(id)
    }
    /// Adds a prefix to the partition of URI number `uri`, as
    /// [`add_uri`](Self::add_uri).
    ///
    /// # Errors
    ///
    /// `ErrorKind::Arg` when `uri` is not a number this session has;
    /// otherwise as `add_uri`.
    pub fn add_prefix(&mut self, uri: u32, s: &str) -> Result<u32> {
        self.check_uri_number(uri)?;
        let count = self.prefix_count(uri);
        let initial = self.initial.per_uri.get(uri as usize);
        let before = initial.map_or(0, |p| p.prefixes.ids.len());
        self.add(
            s,
            None,
            count,
            self.initial.global.prefixes(),
            before,
            |cur| &mut cur.uri_part_mut(uri).prefixes,
        )
    }

    // ----- Local names -----

    /// Local names in the partition of URI number `uri`; 0 when out of
    /// range.
    pub fn local_count(&self, uri: u32) -> u32 {
        self.locals(false, uri).count()
    }
    pub(crate) fn local_at(
        &self,
        outer: bool,
        uri: u32,
        n: u32,
    ) -> Option<LocalId> {
        self.locals(outer, uri).get(n)
    }
    pub(crate) fn local_str_at(
        &self,
        outer: bool,
        uri: u32,
        n: u32,
    ) -> Option<&str> {
        self.local_at(outer, uri, n)
            .map(|id| self.global_ref().locals().resolve(id))
    }
    pub fn local_str(&self, uri: u32, n: u32) -> Option<&str> {
        self.local_str_at(false, uri, n)
    }
    pub fn find_local(&self, uri: u32, id: LocalId) -> Option<u32> {
        self.locals(false, uri).find(id)
    }
    /// Adds a local name to the partition of URI number `uri`, as
    /// [`add_uri`](Self::add_uri).
    ///
    /// # Errors
    ///
    /// `ErrorKind::Arg` when `uri` is not a number this session has;
    /// otherwise as `add_uri`.
    pub fn add_local(&mut self, uri: u32, s: &str) -> Result<u32> {
        self.add_local_found(uri, s, None)
    }

    /// The number of a local name, added when absent, with one search
    /// of the global table. A new one has the number
    /// [`local_count`](Self::local_count) gave before.
    pub(crate) fn find_or_add_local(
        &mut self,
        uri: u32,
        s: &str,
    ) -> Result<u32> {
        let found = self.global_ref().locals().find_id(s);
        match found.ok().and_then(|id| self.find_local(uri, id)) {
            Some(n) => Ok(n),
            None => self.add_local_found(uri, s, Some(found)),
        }
    }

    pub(super) fn add_local_found(
        &mut self,
        uri: u32,
        s: &str,
        found: Option<Found<Local>>,
    ) -> Result<u32> {
        self.check_uri_number(uri)?;
        let count = self.local_count(uri);
        let initial = self.initial.per_uri.get(uri as usize);
        let before = initial.map_or(0, |p| p.locals.ids.len());
        self.add(
            s,
            found,
            count,
            self.initial.global.locals(),
            before,
            |cur| &mut cur.uri_part_mut(uri).locals,
        )
    }

    // ----- Names -----

    pub(crate) fn resolve_name_at(
        &self,
        outer: bool,
        id: NameId,
    ) -> (Option<UriId>, &str, Option<LocalId>, &str) {
        let g = self.global_ref();
        let uid = self.uri_at(outer, id.uri);
        let u = uid.map_or("", |id| g.uris().resolve(id));
        let lid = self.local_at(outer, id.uri, id.local);
        let l = lid.map_or("", |id| g.locals().resolve(id));
        (uid, u, lid, l)
    }
    /// The numbers of a name, if this session has its URI and local
    /// name.
    pub fn find_name(&self, uri: &str, local: &str) -> Option<NameId> {
        let u = self.find_uri_str(uri)?;
        let id = self.global_strings_local(local)?;
        Some(NameId { uri: u, local: self.find_local(u, id)? })
    }

    pub(crate) fn global_ref(&self) -> &'a GlobalStrings {
        self.initial.global
    }

    /// The global id of a local name, if any session holds it.
    pub(crate) fn global_strings_local(&self, s: &str) -> Option<LocalId> {
        self.global_ref().locals().get(s)
    }

    /// The global id of a prefix, if any session holds it.
    pub(crate) fn global_strings_prefix(&self, s: &str) -> Option<PrefixId> {
        self.global_ref().prefixes().get(s)
    }

    // ----- Adding -----

    /// Adds `s` to the partition `part` finds, which has `count`
    /// entries, `before` of them initial. `found` is what a search for
    /// `s` gave, if there was one.
    fn add<K: Kind>(
        &mut self,
        s: &str,
        found: Option<Found<K>>,
        count: u32,
        table: &GlobalTable<K>,
        before: usize,
        part: impl FnOnce(&mut Partitions) -> &mut NamePart<K>,
    ) -> Result<u32> {
        let len = s.len() as u64;
        if self.names_total >= self.max_names {
            return Err(limit("max_names"));
        }
        if self.bytes_total + len > self.max_bytes {
            return Err(limit("max_string_table_bytes"));
        }
        check_count(count as usize)?;
        let found = found.unwrap_or_else(|| table.find_id(s));
        let id = table.intern_found(s, found)?;
        self.names_total += 1;
        self.bytes_total += len;
        self.cur.names += 1;
        self.cur.bytes += len;
        Ok(part(&mut self.cur).push(id, before))
    }

    fn check_uri_number(&self, uri: u32) -> Result<()> {
        if uri >= self.uri_count() {
            return Err(Error::new(
                ErrorKind::Arg,
                "no URI with this number in the session",
            ));
        }
        Ok(())
    }
}
