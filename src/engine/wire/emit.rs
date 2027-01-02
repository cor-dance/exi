// src/engine/wire/emit.rs
//
// Writing values
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use super::Prepared;
use crate::coding::datatypes::*;
use crate::coding::names;
use crate::coding::{Channel, Encoder};
use crate::engine::internal;
use crate::tables::SessionTables;
use crate::{Name, NameId, OwnedName, Result};

/// Writes a prepared value of `name` (its channel and value partition).
pub(crate) fn emit_value<E: Encoder>(
    e: &mut E,
    t: &mut SessionTables<'_>,
    name: NameId,
    v: &Prepared,
    prefixes: bool,
) -> Result<()> {
    let ch = Channel::Value(name);
    match v {
        Prepared::Str(s, set) => {
            names::write_value(e, t, name, s, set.as_deref())
        }
        Prepared::QName(uri, local, prefix) => {
            let mut name = Name::new(uri, local);
            if let Some(p) = prefix {
                name = name.with_prefix(p);
            }
            names::write_name(e, t, name, prefixes)?;
            Ok(())
        }
        // String items use the string table, as whole values do.
        Prepared::List(items) => {
            write_uint(e, ch, items.len() as u64)?;
            for x in items {
                emit_value(e, t, name, x, prefixes)?;
            }
            Ok(())
        }
        #[cfg(feature = "exi2")]
        Prepared::Number(n, places, signed) => n.emit(e, ch, *places, *signed),
        #[cfg(feature = "exi2")]
        Prepared::Pieces(_, pieces) => {
            super::exig2::emit_pieces(e, t, name, pieces, prefixes)
        }
        #[cfg(feature = "exi2")]
        Prepared::Union(i, n, _, v) => {
            write_enum(e, ch, *i, *n)?;
            emit_value(e, t, name, v, prefixes)
        }
        #[cfg(feature = "exi2")]
        Prepared::Sensitive(octets) => {
            super::sensitive::emit(e, t, ch, octets)
        }
        other => emit_typed(e, ch, other),
    }
}

fn emit_typed<E: Encoder>(e: &mut E, ch: Channel, v: &Prepared) -> Result<()> {
    match v {
        Prepared::Str(..) | Prepared::List(..) | Prepared::QName(..) => {
            Err(internal("emit_value writes strings, lists and QNames"))
        }
        #[cfg(feature = "exi2")]
        Prepared::Number(..)
        | Prepared::Pieces(..)
        | Prepared::Union(..)
        | Prepared::Sensitive(_) => {
            Err(internal("emit_value writes the types of EXIG 2"))
        }
        Prepared::Bool(b) => write_bool(e, ch, *b),
        Prepared::BoolPattern(b, digit) => {
            write_bool_pattern(e, ch, *b, *digit)
        }
        Prepared::Int(i) => write_int(e, ch, *i),
        Prepared::UInt(u) => write_uint(e, ch, *u),
        Prepared::BigInt { sign, digits } => {
            write_integer_digits(e, ch, *sign, digits)
        }
        Prepared::Bounded(i, min, max) => write_bounded(e, ch, *i, *min, *max),
        Prepared::Decimal(d) => write_decimal(e, ch, d),
        Prepared::BigDecimal(s) => write_big_decimal(e, ch, s),
        Prepared::Float(f) => write_float(e, ch, *f),
        Prepared::Binary(b) => write_binary(e, ch, b),
        Prepared::DateTime(d) => write_datetime(e, ch, d),
        Prepared::Enum(i, n) => write_enum(e, ch, *i, *n),
    }
}

/// The owned name of numbers in the tables.
pub(crate) fn owned_name(
    t: &SessionTables<'_>,
    id: NameId,
    prefix: Option<u32>,
) -> OwnedName {
    let n = OwnedName::new(
        t.uri_str(id.uri).unwrap_or(""),
        t.local_str(id.uri, id.local).unwrap_or(""),
    );
    match prefix.and_then(|p| t.prefix_str(id.uri, p)) {
        Some(p) => n.with_prefix(p),
        None => n,
    }
}
