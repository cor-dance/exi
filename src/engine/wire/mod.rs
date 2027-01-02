// src/engine/wire/mod.rs
//
// EXI event and value coding
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Coding of events and values after the grammar supplies their event
//! codes and types.

mod charset;
mod decode;
mod emit;
#[cfg(feature = "exi2")]
mod exig2;
mod prepare;
#[cfg(feature = "exi2")]
mod sensitive;
mod typed;
mod values;

pub(crate) use decode::{DVal, Decoded, decode};
pub(crate) use emit::{emit_value, owned_name};
pub(crate) use prepare::{Prepared, lexical_string, prepare};
pub(crate) use values::{decode_value, value_str};
