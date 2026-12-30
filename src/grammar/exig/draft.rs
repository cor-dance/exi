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
//! | `urn:exig:draft-2` | `schemas/exig-2.xsd` | `number`, `pieces` |
//! | `urn:exig:draft-2:union-1` | `schemas/exig-2-union.xsd` | those and `union` |
//!
//! The last two need the feature `exi2`. Other ids that start with
//! `urn:exig:` are `ErrorKind::Unsupported`. The schemas of draft 2 are
//! kilo's.

use super::*;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Draft {
    One,
    #[cfg(feature = "exi2")]
    Two,
    #[cfg(feature = "exi2")]
    Union,
}

#[cfg(feature = "exi2")]
const DRAFT_2: &str = "urn:exig:draft-2";
#[cfg(feature = "exi2")]
const DRAFT_2_UNION: &str = "urn:exig:draft-2:union-1";

impl Draft {
    /// The draft of a file, from its header.
    pub(super) fn of(exig: &[u8], limits: &Limits) -> Result<Draft> {
        let header = parse_header(exig, limits)?;
        let options = header.and_then(|h| h.options);
        match options.as_ref().map(Options::schema_id) {
            #[cfg(feature = "exi2")]
            Some(SchemaId::Id(id)) if &**id == DRAFT_2 => Ok(Draft::Two),
            #[cfg(feature = "exi2")]
            Some(SchemaId::Id(id)) if &**id == DRAFT_2_UNION => {
                Ok(Draft::Union)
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
        use Representation::{Number, Pieces, Union};
        let mut draft = Draft::One;
        for (rep, _) in simple {
            match rep {
                Union(_) => return Draft::Union,
                Number { .. } | Pieces(_) => draft = Draft::Two,
                _ => {}
            }
        }
        draft
    }

    #[cfg(not(feature = "exi2"))]
    pub(super) fn needed(_: &[(Representation, WhiteSpace)]) -> Draft {
        Draft::One
    }

    pub(super) fn namespace(self) -> &'static str {
        match self {
            Draft::One => EXIG_NS,
            #[cfg(feature = "exi2")]
            Draft::Two | Draft::Union => DRAFT_2,
        }
    }

    /// Draft 1 is byte-aligned and has no `schemaId`.
    pub(super) fn options(self) -> Options {
        let b = Options::builder().strict(true);
        let b = match self {
            Draft::One => b.coding(Coding::ByteAligned),
            #[cfg(feature = "exi2")]
            Draft::Two => b.schema_id(SchemaId::Id(DRAFT_2.into())),
            #[cfg(feature = "exi2")]
            Draft::Union => b.schema_id(SchemaId::Id(DRAFT_2_UNION.into())),
        };
        b.build().expect("valid options")
    }

    /// The grammars of the draft's schema. Those of draft 2 are files
    /// of draft 1.
    pub(super) fn grammars(self) -> Result<GrammarSet> {
        match self {
            Draft::One => exig_grammars(),
            #[cfg(feature = "exi2")]
            Draft::Two => GrammarSet::from_exig(include_bytes!(
                "../../../schemas/exig-2.exig"
            )),
            #[cfg(feature = "exi2")]
            Draft::Union => GrammarSet::from_exig(include_bytes!(
                "../../../schemas/exig-2-union.exig"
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
