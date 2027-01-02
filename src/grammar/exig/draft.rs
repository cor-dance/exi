// src/grammar/exig/draft.rs
//
// The drafts of EXIG
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Which EXIG a file is written in, and the grammars that read it.
//!
//! | `schemaId` of the file | Schema | Adds |
//! |---|---|---|
//! | none, or any other | `schemas/exig-1.xsd` | |
//! | `urn:exig:draft-3` | `schemas/exig-2.xsd` | `number`, `pieces`, `union` |
//! | `urn:exig:draft-4` | the same with `sensitive` as the last simple type | `sensitive` |
//!
//! The last two need the feature `exi2`. Other ids that start with
//! `urn:exig:` are `ErrorKind::Unsupported`. The schema of EXIG 2 is
//! kilo's. Its namespace stayed `urn:exig:draft-2` when the event codes
//! changed, and files with that `schemaId` are the older ones. Draft 4
//! is a proposal of libexi's, written only for grammars that need it.

use super::*;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Draft {
    One,
    #[cfg(feature = "exi2")]
    Two,
    #[cfg(feature = "exi2")]
    Sensitive,
}

#[cfg(feature = "exi2")]
const EXIG_2_NS: &str = "urn:exig:draft-2";
#[cfg(feature = "exi2")]
const EXIG_2_ID: &str = "urn:exig:draft-3";
#[cfg(feature = "exi2")]
const SENSITIVE_ID: &str = "urn:exig:draft-4";

impl Draft {
    /// The draft of a file, from its header.
    pub(super) fn of(exig: &[u8], limits: &Limits) -> Result<Draft> {
        let header = parse_header(exig, limits)?;
        let options = header.and_then(|h| h.options);
        match options.as_ref().map(Options::schema_id) {
            #[cfg(feature = "exi2")]
            Some(SchemaId::Id(id)) if &**id == EXIG_2_ID => Ok(Draft::Two),
            #[cfg(feature = "exi2")]
            Some(SchemaId::Id(id)) if &**id == SENSITIVE_ID => {
                Ok(Draft::Sensitive)
            }
            Some(SchemaId::Id(id))
                if id.starts_with("urn:exig:") && &**id != EXIG_NS =>
            {
                Err(Error::new(
                    ErrorKind::Unsupported,
                    "an .exig of a draft this build does not read",
                ))
            }
            _ => Ok(Draft::One),
        }
    }

    /// The oldest draft that has these types, so a file that needs
    /// nothing new stays as it is.
    #[cfg(feature = "exi2")]
    pub(super) fn needed(simple: &[(Representation, WhiteSpace)]) -> Draft {
        use Representation::{Number, Pieces, Sensitive, Union};
        let has = |new: fn(&Representation) -> bool| {
            simple.iter().any(|(rep, _)| new(rep))
        };
        if has(|r| matches!(r, Sensitive(_))) {
            Draft::Sensitive
        } else if has(|r| matches!(r, Number { .. } | Pieces(_) | Union(_))) {
            Draft::Two
        } else {
            Draft::One
        }
    }

    #[cfg(not(feature = "exi2"))]
    pub(super) fn needed(_: &[(Representation, WhiteSpace)]) -> Draft {
        Draft::One
    }

    pub(super) fn namespace(self) -> &'static str {
        match self {
            Draft::One => EXIG_NS,
            #[cfg(feature = "exi2")]
            Draft::Two | Draft::Sensitive => EXIG_2_NS,
        }
    }

    /// Draft 1 is byte-aligned and has no `schemaId`.
    pub(super) fn options(self) -> Options {
        let b = Options::builder().strict(true);
        let b = match self {
            Draft::One => b.coding(Coding::ByteAligned),
            #[cfg(feature = "exi2")]
            Draft::Two => b.schema_id(SchemaId::Id(EXIG_2_ID.into())),
            #[cfg(feature = "exi2")]
            Draft::Sensitive => b.schema_id(SchemaId::Id(SENSITIVE_ID.into())),
        };
        b.build().expect("valid options")
    }

    /// The grammars of the draft's schema. Those of EXIG 2 are a file
    /// of EXIG 1.
    pub(super) fn grammars(self) -> Result<GrammarSet> {
        match self {
            Draft::One => exig_grammars(),
            #[cfg(feature = "exi2")]
            Draft::Two => GrammarSet::from_exig(include_bytes!(
                "../../../schemas/exig-2.exig"
            )),
            #[cfg(feature = "exi2")]
            Draft::Sensitive => GrammarSet::from_exig(include_bytes!(
                "../../../schemas/exig-2-sensitive.exig"
            )),
        }
    }

    /// `f` with those grammars. With `std` they are made once.
    #[cfg(feature = "std")]
    pub(super) fn with<T>(
        self,
        f: impl FnOnce(&GrammarSet) -> Result<T>,
    ) -> Result<T> {
        use std::sync::OnceLock;
        static SETS: [OnceLock<GrammarSet>; 3] =
            [const { OnceLock::new() }; 3];
        let set = &SETS[self as usize];
        if let Some(s) = set.get() {
            return f(s);
        }
        let built = self.grammars()?;
        f(set.get_or_init(|| built))
    }

    #[cfg(not(feature = "std"))]
    pub(super) fn with<T>(
        self,
        f: impl FnOnce(&GrammarSet) -> Result<T>,
    ) -> Result<T> {
        f(&self.grammars()?)
    }
}
