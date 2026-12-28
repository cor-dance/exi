// src/header/options_doc/mod.rs
//
// The EXI options document
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

//! The grammar is in the header module documentation. Each element's
//! choice is its position among the productions of its state. In that
//! state `ee` is the position of EE.

mod read;
mod write;

pub(crate) use read::read;
pub(crate) use write::write;

/// What EXI 2 adds to the options. Given, `read` and `write` take the
/// EXI 2 form of the document (module `exi2`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(not(feature = "exi2"), allow(dead_code))]
pub(crate) struct Exi2 {
    /// `grammar`, in the place of `schemaId`.
    pub grammar: u32,
    /// `xml11`, last in `preserve`.
    pub xml_1_1: bool,
    /// `embed`, last in `uncommon` before the wildcard.
    pub embed: bool,
}
