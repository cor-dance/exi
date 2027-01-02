// src/engine/mod.rs
//
// The grammar state machine shared by the EXI reader and writer.
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
// The Apache license grants a patent license from every contributor
// so that changes are not submitted that violate a contributor's own
// patents in order to extort users for a separate licensing fee.
//
//!
//! # Shape
//!
//! [`State`] holds everything a stream's grammars track: the top-level
//! state, the stack of open elements, and the built-in element grammars
//! learned so far, and the learning budget. The session string tables
//! are kept beside it, not in it, so a reader can decode an
//! event against a counting view of the tables (see [`Probe`]) while it
//! reads the state.
//!
//! An event is handled in three steps, the same for both sides:
//!
//! 1. [`State::table`] gives the current state's code table. The writer
//!    finds the production for its event in it; the reader reads a code
//!    and looks the production up.
//! 2. The event's content is coded: names, then the value.
//! 3. One `on_*` method moves the state: learning, the next state,
//!    pushing or popping an element.
//!
//! Step 3 never fails for a reason the input or the caller can fix,
//! except the depth and learning limits, which it checks before
//! changing anything.

use hashbrown::HashMap;
use rustc_hash::FxBuildHasher;

use crate::{Error, ErrorKind, NameId};

mod codes;
#[cfg(feature = "exi2")]
mod embed;
mod moves;
mod probe;
mod setup;
mod slots;
mod state;
#[cfg(all(test, feature = "std"))]
mod tests;
mod wire;
mod xsi;

use codes::Table;
pub(crate) use codes::{CachedTable, Code, TopTables, WriteCode};
pub(crate) use probe::{Probe, TryTables};
pub(crate) use setup::{
    check_options, new_session, parse_qname, resolve_qname,
};
pub(crate) use slots::Slot;
pub(crate) use state::{Frame, FrameKind, State, Top};
#[cfg(feature = "compression")]
pub(crate) use wire::decode_value;
pub(crate) use wire::{
    DVal, Decoded, Prepared, decode, emit_value, lexical_string, owned_name,
    prepare, value_str,
};

pub(crate) const XSI_NIL: NameId = NameId { uri: 2, local: 0 };
pub(crate) const XSI_TYPE: NameId = NameId { uri: 2, local: 1 };

type Map<K, V> = HashMap<K, V, FxBuildHasher>;

pub(crate) fn err(kind: ErrorKind, detail: &'static str) -> Error {
    Error::new(kind, detail)
}

pub(super) fn internal(detail: &'static str) -> Error {
    err(ErrorKind::Internal, detail)
}
