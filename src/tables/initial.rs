// src/tables/initial.rs
//
// The entries a stream starts with
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Initial entries (R2), as strings and attached to a
//! [`GlobalStrings`].

use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::vec::Vec;

#[cfg(feature = "std")]
use rustc_hash::FxBuildHasher;

use super::partitions::{NamePart, UriPart, check_count};
use crate::name::{XML_NS, XSD_NS, XSI_NS, owned};
use crate::strings::{GlobalStrings, Uri};
use crate::{NameId, Result};

#[rustfmt::skip]
pub(crate) const XSD_TYPES: [&str; 46] = [
    "ENTITIES", "ENTITY", "ID", "IDREF", "IDREFS", "NCName", "NMTOKEN",
    "NMTOKENS", "NOTATION", "Name", "QName", "anySimpleType", "anyType",
    "anyURI", "base64Binary", "boolean", "byte", "date", "dateTime", "decimal",
    "double", "duration", "float", "gDay", "gMonth", "gMonthDay", "gYear",
    "gYearMonth", "hexBinary", "int", "integer", "language", "long",
    "negativeInteger", "nonNegativeInteger", "nonPositiveInteger",
    "normalizedString", "positiveInteger", "short", "string", "time", "token",
    "unsignedByte", "unsignedInt", "unsignedLong", "unsignedShort",
];

/// The entries a stream starts with (R2), as strings. Attach them to a
/// [`GlobalStrings`] with [`attach`](InitialEntries::attach) to make sessions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitialEntries {
    // Per URI, in number order: the URI, its prefixes, its local names.
    pub(crate) uris: Cow<'static, [UriEntry]>,
}

/// A URI with its prefixes and local names. Constant in Rust made from
/// an `.exig` file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UriEntry {
    pub uri: Cow<'static, str>,
    pub prefixes: Cow<'static, [Cow<'static, str>]>,
    pub locals: Cow<'static, [Cow<'static, str>]>,
}

impl InitialEntries {
    /// Without a schema: URIs 0 to 2.
    pub fn schemaless() -> InitialEntries {
        InitialEntries {
            uris: alloc::vec![
                uri_entry("", &[""], &[]),
                uri_entry(XML_NS, &["xml"], &["base", "id", "lang", "space"]),
                uri_entry(XSI_NS, &["xsi"], &["nil", "type"]),
            ]
            .into(),
        }
    }

    /// With the XML Schema built-in types only: URIs 0 to 3.
    pub fn builtin_types() -> InitialEntries {
        let mut e = Self::schemaless();
        e.uris.to_mut().push(uri_entry(XSD_NS, &[], &XSD_TYPES));
        e
    }

    /// Starts from [`builtin_types`](InitialEntries::builtin_types) and adds a schema's
    /// names.
    pub fn schema() -> InitialBuilder {
        InitialBuilder {
            base: Self::builtin_types(),
            uris: Vec::new(),
            locals: Vec::new(),
        }
    }

    pub fn uris(&self) -> alloc::vec::Vec<&str> {
        self.uris.iter().map(|u| &*u.uri).collect()
    }
    /// URI number `uri`.
    pub fn uri(&self, uri: u32) -> Option<&str> {
        self.uris.get(uri as usize).map(|u| &*u.uri)
    }
    /// The local names of URI number `uri`; empty when out of range.
    pub fn locals(&self, uri: u32) -> alloc::vec::Vec<&str> {
        self.uris
            .get(uri as usize)
            .map_or_else(Vec::new, |u| u.locals.iter().map(|l| &**l).collect())
    }

    /// Index wire names without making another copy of their strings.
    #[cfg(feature = "std")]
    pub(crate) fn name_index(&self) -> hashbrown::HashTable<NameId> {
        use core::hash::BuildHasher;
        let mut index = hashbrown::HashTable::new();
        for (uri, entry) in self.uris.iter().enumerate() {
            for (local, name) in entry.locals.iter().enumerate() {
                let hash = FxBuildHasher.hash_one((&*entry.uri, &**name));
                index.insert_unique(
                    hash,
                    NameId { uri: uri as u32, local: local as u32 },
                    |&id| FxBuildHasher.hash_one(self.name_strings(id)),
                );
            }
        }
        index
    }

    #[cfg(feature = "std")]
    pub(crate) fn name_strings(&self, id: NameId) -> (&str, &str) {
        let entry = &self.uris[id.uri as usize];
        (&entry.uri, &entry.locals[id.local as usize])
    }

    pub(crate) fn name_id(&self, uri: &str, local: &str) -> Option<NameId> {
        let u = self.uris.iter().position(|e| &*e.uri == uri)?;
        let l = self.uris[u].locals.iter().position(|s| &**s == local)?;
        Some(NameId { uri: u as u32, local: l as u32 })
    }
    /// Interns every entry into `g` and builds the id arrays sessions
    /// share. The returned [`Initial`] holds one reference to each
    /// string until it is dropped.
    ///
    /// # Errors
    ///
    /// `ErrorKind::Limit` when `g` cannot take the strings. Nothing is
    /// kept.
    pub fn attach<'g>(&self, g: &'g GlobalStrings) -> Result<Initial<'g>> {
        let mut init = Initial {
            global: g,
            uris: NamePart::default(),
            per_uri: Vec::with_capacity(self.uris.len()),
        };
        // On error `init` is dropped, which releases every string
        // interned so far.
        for u in self.uris.iter() {
            init.uris.push(g.uris().intern_id(&u.uri)?, 0);
            init.per_uri.push(UriPart::default());
            let part = init.per_uri.last_mut().expect("pushed above");
            part.prefixes.fill(g.prefixes(), &u.prefixes)?;
            part.locals.fill(g.locals(), &u.locals)?;
        }
        Ok(init)
    }
}

/// Builds the initial entries of a schema (R2). Names given more than
/// once, or already present, are kept once.
#[derive(Clone, Debug)]
pub struct InitialBuilder {
    base: InitialEntries,
    uris: Vec<Box<str>>,
    locals: Vec<(Box<str>, Box<str>)>,
}

impl InitialBuilder {
    /// Adds a target namespace.
    pub fn uri(mut self, uri: &str) -> Self {
        self.uris.push(uri.into());
        self
    }
    /// Adds a declared name, and its namespace if new.
    pub fn local(mut self, uri: &str, local: &str) -> Self {
        self.locals.push((uri.into(), local.into()));
        self.uri(uri)
    }
    /// Sorts and numbers the entries as R2 says.
    ///
    /// # Errors
    ///
    /// `ErrorKind::Limit` when a partition would have more than
    /// `u32::MAX − 1` entries.
    pub fn build(self) -> Result<InitialEntries> {
        let mut e = self.base;
        let mut extra: Vec<Box<str>> = self
            .uris
            .into_iter()
            .filter(|u| !e.uris.iter().any(|x| x.uri == **u))
            .collect();
        extra.sort();
        extra.dedup();
        let uris = e.uris.to_mut();
        uris.extend(extra.iter().map(|u| uri_entry(u, &[], &[])));
        for (u, l) in self.locals {
            let entry = uris
                .iter_mut()
                .find(|x| x.uri == *u)
                .expect("every URI was added above");
            entry.locals.to_mut().push(Cow::Owned(l.into()));
        }
        for entry in uris {
            let locals = entry.locals.to_mut();
            locals.sort();
            locals.dedup();
            check_count(locals.len())?;
        }
        check_count(e.uris.len())?;
        Ok(e)
    }
}

/// Initial entries attached to one [`GlobalStrings`]: what every
/// session of that grammar set starts from. Built once, shared by any
/// number of sessions.
pub struct Initial<'g> {
    pub(super) global: &'g GlobalStrings,
    pub(super) uris: NamePart<Uri>,
    pub(super) per_uri: Vec<UriPart>,
}

impl<'g> Initial<'g> {
    pub fn global(&self) -> &'g GlobalStrings {
        self.global
    }
}

impl core::fmt::Debug for Initial<'_> {
    /// Shows the partition counts.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Initial")
            .field("uris", &self.uris.ids.len())
            .field(
                "locals",
                &self
                    .per_uri
                    .iter()
                    .map(|p| p.locals.ids.len())
                    .sum::<usize>(),
            )
            .finish()
    }
}

impl Drop for Initial<'_> {
    fn drop(&mut self) {
        self.uris.release(self.global.uris());
        for p in &mut self.per_uri {
            p.release(self.global);
        }
    }
}

fn uri_entry(uri: &str, prefixes: &[&str], locals: &[&str]) -> UriEntry {
    UriEntry {
        uri: owned(uri),
        prefixes: prefixes.iter().map(|p| owned(p)).collect(),
        locals: locals.iter().map(|l| owned(l)).collect(),
    }
}
