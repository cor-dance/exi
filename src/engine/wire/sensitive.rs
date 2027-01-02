// src/engine/wire/sensitive.rs
//
// Values of sensitive types
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! A sensitive value (a preview, for EXI 2): its length in octets as an
//! Unsigned Integer, then its octets, masked. Those of a string are
//! UTF-8.

use alloc::string::String;
use alloc::vec::Vec;

use super::Prepared;
use super::typed::prepare_typed;
use crate::coding::datatypes::*;
use crate::coding::names::ReadTables;
use crate::coding::{Channel, Decoder, Encoder};
use crate::engine::{err, internal};
use crate::grammar::informed::{Representation, Schema, SimpleTypeId};
use crate::tables::SessionTables;
use crate::value::{OwnedValue, Value};
use crate::{Error, ErrorKind, Limits, Result};

/// Checks a value for the type a sensitive one wraps.
pub(super) fn prepare(
    schema: &Schema,
    inner: SimpleTypeId,
    v: &Value<'_>,
) -> Result<Prepared<'static>> {
    match prepare_typed(schema, inner, v) {
        Ok(Prepared::Str(s, _)) => {
            Ok(Prepared::Sensitive(s.into_owned().into()))
        }
        Ok(Prepared::Binary(octets)) => Ok(Prepared::Sensitive(octets)),
        Ok(_) => Err(internal("a sensitive value is a string or binary")),
        // `Unencodable` would let a writer without `strict` send it as
        // a plain string.
        Err(_) => Err(err(
            ErrorKind::Arg,
            "a sensitive value that its type cannot hold",
        )),
    }
}

fn no_key() -> Error {
    err(ErrorKind::State, "a sensitive value, and no key was set")
}

pub(super) fn emit<E: Encoder>(
    e: &mut E,
    t: &mut SessionTables<'_>,
    ch: Channel,
    octets: &[u8],
) -> Result<()> {
    let masks = t.masks.as_mut().ok_or_else(no_key)?;
    let mut octets = Vec::from(octets);
    masks.apply(&mut octets);
    masks.advance();
    write_binary(e, ch, &octets)
}

/// Reads a value. [`Masks::advance`] follows once its event is whole.
pub(super) fn read<D: Decoder, T: ReadTables + ?Sized>(
    schema: &Schema,
    d: &mut D,
    t: &T,
    ch: Channel,
    ty: SimpleTypeId,
    limits: &Limits,
) -> Result<OwnedValue> {
    let n = read_binary_len(
        d,
        ch,
        limits.get_max_integer_octets(),
        limits.get_max_binary_bytes(),
    )?;
    let mut octets = alloc::vec![0u8; n as usize];
    d.octets(ch, &mut octets)?;
    t.values().masks.as_ref().ok_or_else(no_key)?.apply(&mut octets);
    let v = value(schema, ty, octets)?;
    match v.as_value().as_str() {
        Some(s) if s.chars().count() as u64 > limits.get_max_value_chars() => {
            Err(err(ErrorKind::Limit, "string longer than max_value_chars"))
        }
        _ => Ok(v),
    }
}

/// The value with these octets, of the sensitive type `ty`.
pub(super) fn value(
    schema: &Schema,
    ty: SimpleTypeId,
    octets: Vec<u8>,
) -> Result<OwnedValue> {
    let Representation::Sensitive(inner) = schema.rep(ty) else {
        return Err(internal("not a sensitive type"));
    };
    if let Representation::Binary(kind) = schema.rep(*inner) {
        return Ok(OwnedValue::Binary(octets.into(), *kind));
    }
    // The other key gives octets that are rarely UTF-8.
    let s = String::from_utf8(octets).map_err(|_| {
        err(ErrorKind::Value, "a sensitive string that is not UTF-8")
    })?;
    Ok(OwnedValue::Str(s.into()))
}
