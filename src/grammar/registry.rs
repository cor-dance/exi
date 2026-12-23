// src/grammar/registry.rs
//
// Dispatching EXI streams by header schemaId
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Maps header `schemaId` values to attached [`Grammars`] so a
//! receiver can decode mixed-grammar streams cleanly.

use alloc::boxed::Box;
use alloc::vec::Vec;

use super::Grammars;
use crate::header::parse_header;
use crate::{Error, ErrorKind, Limits, Result, SchemaId};

/// Maps EXI header [`SchemaId`]s to attached [`Grammars`].
///
/// ```
/// use exi::{Coding, Header, Limits, Options, SchemaId};
/// use exi::grammar::{GrammarRegistry, GrammarSet};
/// use exi::strings::{GlobalConfig, GlobalStrings};
/// use exi::{EventSink, Writer, WriterConfig};
///
/// let strings = GlobalStrings::new(GlobalConfig::new())?;
/// let default_set = GrammarSet::schemaless();
/// let default_g = default_set.attach(&strings)?;
/// let reg = GrammarRegistry::new(&default_g);
///
/// let opts = Options::builder()
///     .coding(Coding::ByteAligned)
///     .build()?;
/// let cfg = WriterConfig::new(opts, &default_g)
///     .header(Header::WithOptions { cookie: true });
/// let mut w = Writer::new(Vec::new(), cfg)?;
/// w.start_element("ping")?;
/// w.end_element()?;
/// w.end_document()?;
/// let bytes = w.into_sink();
/// let chosen = reg.grammars_for_stream(&bytes, &Limits::new())?;
/// assert!(!chosen.set().is_schema_informed());
/// assert_eq!(reg.resolve(&SchemaId::Nil).is_some(), true);
/// # Ok::<(), exi::Error>(())
/// ```
pub struct GrammarRegistry<'g> {
    default: &'g Grammars<'g>,
    builtin: Option<&'g Grammars<'g>>,
    by_id: Vec<(Box<str>, &'g Grammars<'g>)>,
}

impl<'g> GrammarRegistry<'g> {
    /// Creates a registry using `default` for `schemaId` nil or
    /// headers without options.
    ///
    /// ```
    /// use exi::grammar::{GrammarRegistry, GrammarSet};
    /// use exi::strings::{GlobalConfig, GlobalStrings};
    /// let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// let set = GrammarSet::schemaless();
    /// let g = set.attach(&strings)?;
    /// let reg = GrammarRegistry::new(&g);
    /// assert!(reg.resolve(&exi::SchemaId::Nil).is_some());
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn new(default: &'g Grammars<'g>) -> Self {
        GrammarRegistry { default, builtin: None, by_id: Vec::new() }
    }

    /// Configures the grammars used for `schemaId ""`
    /// ([`SchemaId::BuiltinTypes`]).
    ///
    /// ```
    /// # #[cfg(any(feature = "exig", feature = "xsd"))] {
    /// use exi::grammar::{GrammarRegistry, GrammarSet};
    /// use exi::strings::{GlobalConfig, GlobalStrings};
    /// let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// let sl = GrammarSet::schemaless();
    /// let bi = GrammarSet::builtin_types()?;
    /// let sg = sl.attach(&strings)?;
    /// let bg = bi.attach(&strings)?;
    /// let reg = GrammarRegistry::new(&sg).with_builtin_types(&bg);
    /// assert!(reg.resolve(&exi::SchemaId::BuiltinTypes).is_some());
    /// # }
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn with_builtin_types(mut self, grammars: &'g Grammars<'g>) -> Self {
        self.builtin = Some(grammars);
        self
    }

    /// Registers `grammars` under `schema_id`. Replaces any prior
    /// entry for the same id.
    ///
    /// ```
    /// use exi::SchemaId;
    /// use exi::grammar::{GrammarRegistry, GrammarSet};
    /// use exi::strings::{GlobalConfig, GlobalStrings};
    /// let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// let set = GrammarSet::schemaless();
    /// let g = set.attach(&strings)?;
    /// let mut reg = GrammarRegistry::new(&g);
    /// reg.register("urn:example:v1", &g);
    /// assert!(reg.resolve(&SchemaId::Id("urn:example:v1".into())).is_some());
    /// assert!(reg.resolve(&SchemaId::Id("urn:example:v2".into())).is_none());
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn register(
        &mut self,
        schema_id: impl Into<Box<str>>,
        grammars: &'g Grammars<'g>,
    ) {
        let id = schema_id.into();
        if let Some((_, slot)) = self.by_id.iter_mut().find(|(k, _)| *k == id)
        {
            *slot = grammars;
        } else {
            self.by_id.push((id, grammars));
        }
    }

    /// Looks up the grammars matching `schema_id`.
    ///
    /// ```
    /// use exi::SchemaId;
    /// use exi::grammar::{GrammarRegistry, GrammarSet};
    /// use exi::strings::{GlobalConfig, GlobalStrings};
    /// let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// let set = GrammarSet::schemaless();
    /// let g = set.attach(&strings)?;
    /// let reg = GrammarRegistry::new(&g);
    /// assert!(reg.resolve(&SchemaId::Nil).is_some());
    /// assert!(reg.resolve(&SchemaId::BuiltinTypes).is_none());
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn resolve(&self, schema_id: &SchemaId) -> Option<&'g Grammars<'g>> {
        match schema_id {
            SchemaId::Absent | SchemaId::Nil => Some(self.default),
            SchemaId::BuiltinTypes => self.builtin,
            SchemaId::Id(id) => {
                self.by_id.iter().find(|(k, _)| k == id).map(|(_, g)| *g)
            }
        }
    }

    /// Parses the EXI header of `bytes` and returns the matching
    /// registered [`Grammars`].
    ///
    /// # Errors
    ///
    /// Header errors from [`parse_header`], `ErrorKind::Truncated` if
    /// `bytes` ends mid-header, or `ErrorKind::Schema` if the header
    /// names an unregistered `schemaId`.
    ///
    /// ```
    /// use exi::{ErrorKind, Limits};
    /// use exi::grammar::{GrammarRegistry, GrammarSet};
    /// use exi::strings::{GlobalConfig, GlobalStrings};
    /// let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// let set = GrammarSet::schemaless();
    /// let g = set.attach(&strings)?;
    /// let reg = GrammarRegistry::new(&g);
    /// assert_eq!(
    ///     reg.grammars_for_stream(&[], &Limits::new()).err().unwrap().kind(),
    ///     ErrorKind::Truncated,
    /// );
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn grammars_for_stream(
        &self,
        bytes: &[u8],
        limits: &Limits,
    ) -> Result<&'g Grammars<'g>> {
        let header = parse_header(bytes, limits)?.ok_or_else(|| {
            Error::new(ErrorKind::Truncated, "truncated EXI header")
        })?;
        let Some(opts) = header.options.as_ref() else {
            return Ok(self.default);
        };
        self.resolve(opts.schema_id()).ok_or_else(|| {
            Error::new(ErrorKind::Schema, "unregistered schemaId in header")
        })
    }
}
