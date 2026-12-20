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

pub(super) use read::read;
pub(super) use write::write;
