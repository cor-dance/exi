// src/engine/wire/values.rs
//
// Decoding values
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! A value in the slot the grammar gives it: a string with the value
//! tables, a name, a list, or a typed value.

use alloc::string::String;
use alloc::vec::Vec;

use super::DVal;
use super::charset::{boolean_charset, lexical_charset};
use crate::coding::datatypes::*;
use crate::coding::names::{self, ReadTables, ValueRead};
use crate::coding::{Channel, Decoder};
use crate::engine::{Slot, State, err, internal};
use crate::grammar::informed::{
    IntegerRep, Representation, Schema, SimpleTypeId,
};
use crate::tables::SessionTables;
use crate::value::OwnedValue;
use crate::{ErrorKind, Limits, NameId, Result};

pub(crate) fn decode_value<D: Decoder, T: ReadTables + ?Sized>(
    st: &State<'_>,
    d: &mut D,
    t: &mut T,
    slot: Slot,
    name: NameId,
    text: &mut String,
) -> Result<DVal> {
    let limits = st.limits;
    let ch = Channel::Value(name);
    match slot {
        Slot::Str | Slot::TypeText => {
            Ok(DVal::Str(names::read_value(d, t, name, &limits, text)?))
        }
        Slot::QName | Slot::TypeName => {
            let (id, p) = names::read_name(d, t, st.prefixes(), &limits)?;
            Ok(DVal::QName(id, p))
        }
        Slot::NilText => Ok(DVal::Str(read_value_charset(
            d,
            t,
            name,
            &limits,
            Some(&boolean_charset()),
            text,
        )?)),
        Slot::Lexical(ty) => {
            let schema = st
                .schema
                .ok_or_else(|| internal("typed slot without a schema"))?;
            let set = lexical_charset(schema, ty);
            Ok(DVal::Str(read_value_charset(
                d,
                t,
                name,
                &limits,
                set.as_deref(),
                text,
            )?))
        }
        Slot::Nil => Ok(DVal::Nil(read_bool(d, Channel::Structure)?)),
        Slot::Typed(ty) => {
            let schema = st
                .schema
                .ok_or_else(|| internal("typed value without a schema"))?;
            match schema.rep(ty) {
                Representation::String { charset } => {
                    Ok(DVal::Str(read_value_charset(
                        d,
                        t,
                        name,
                        &limits,
                        charset.as_deref(),
                        text,
                    )?))
                }
                Representation::List(item) => Ok(DVal::Typed(read_list(
                    schema, d, t, name, *item, &limits,
                )?)),
                _ => {
                    Ok(DVal::Typed(decode_typed(schema, d, ch, ty, &limits)?))
                }
            }
        }
    }
}

/// A list value. String items use the string table, as whole values
/// do; other items are coded as their type (EXI §7.1.8).
fn read_list<D: Decoder, T: ReadTables + ?Sized>(
    schema: &Schema,
    d: &mut D,
    t: &mut T,
    name: NameId,
    item: SimpleTypeId,
    limits: &Limits,
) -> Result<OwnedValue> {
    let ch = Channel::Value(name);
    let n = read_uint(d, ch, limits.get_max_integer_octets())?;
    if n > limits.get_max_list_items() as u64 {
        return Err(err(ErrorKind::Limit, "list longer than max_list_items"));
    }
    if n > 1 && matches!(schema.rep(item), Representation::String { .. }) {
        t.several_values()?;
    }
    let mut items = Vec::with_capacity(n as usize);
    for _ in 0..n {
        let Representation::String { charset } = schema.rep(item) else {
            items.push(decode_typed(schema, d, ch, item, limits)?);
            continue;
        };
        let mut s = String::new();
        let v = read_value_charset(
            d,
            t,
            name,
            limits,
            charset.as_deref(),
            &mut s,
        )?;
        if let ValueRead::Hit(id) = v {
            s = t.values().global_value_text(id).into();
        }
        items.push(OwnedValue::Str(s.into()));
    }
    Ok(OwnedValue::List(items))
}

/// [`names::read_value`] with a restricted character set for literals.
fn read_value_charset<D: Decoder, T: ReadTables + ?Sized>(
    d: &mut D,
    t: &mut T,
    name: NameId,
    limits: &Limits,
    set: Option<&[char]>,
    out: &mut String,
) -> Result<ValueRead> {
    let Some(set) = set else {
        return names::read_value(d, t, name, limits, out);
    };
    let ch = Channel::Value(name);
    let v = read_uint(d, ch, limits.get_max_integer_octets())?;
    if v < 2 {
        // Hits are coded the same with or without a character set.
        return names::read_hit(d, t, name, v);
    }
    let len = v - 2;
    if len > limits.get_max_value_chars() {
        return Err(err(
            ErrorKind::Limit,
            "literal longer than max_value_chars",
        ));
    }
    let start = out.len();
    read_restricted_chars(d, ch, len, set, out)?;
    let kept = t.add_value(name, &out[start..])?;
    Ok(ValueRead::Literal(kept))
}

fn decode_typed<D: Decoder>(
    schema: &Schema,
    d: &mut D,
    ch: Channel,
    ty: SimpleTypeId,
    limits: &Limits,
) -> Result<OwnedValue> {
    let oct = limits.get_max_integer_octets();
    Ok(match schema.rep(ty) {
        Representation::String { .. } | Representation::List(_) => {
            return Err(internal("decode_value reads strings and lists"));
        }
        Representation::Boolean { pattern: false } => {
            OwnedValue::Bool(read_bool(d, ch)?)
        }
        Representation::Boolean { pattern: true } => {
            let (v, digit) = read_bool_pattern(d, ch)?;
            if digit { OwnedValue::BoolDigit(v) } else { OwnedValue::Bool(v) }
        }
        Representation::Integer(IntegerRep::Signed) => {
            match read_int_or_big(d, ch, oct)? {
                Ok(v) => OwnedValue::Int(v),
                Err(s) => OwnedValue::BigInt(s.into()),
            }
        }
        Representation::Integer(IntegerRep::Unsigned) => {
            match read_uint_or_big(d, ch, oct)? {
                Ok(v) => OwnedValue::Int(v),
                Err(s) => OwnedValue::BigInt(s.into()),
            }
        }
        Representation::Integer(IntegerRep::Bounded { min, max }) => {
            OwnedValue::Int(read_bounded(d, ch, *min, *max)?)
        }
        Representation::Decimal => {
            OwnedValue::Decimal(read_decimal(d, ch, oct)?)
        }
        Representation::Float => OwnedValue::Float(read_float(d, ch, oct)?),
        Representation::Binary(kind) => {
            let n =
                read_binary_len(d, ch, oct, limits.get_max_binary_bytes())?;
            let mut buf = alloc::vec![0u8; n as usize];
            d.octets(ch, &mut buf)?;
            OwnedValue::Binary(buf.into(), *kind)
        }
        Representation::DateTime(kind) => {
            OwnedValue::DateTime(read_datetime(d, ch, *kind, oct)?)
        }
        Representation::Enumeration { values, .. } => {
            let i = read_enum(d, ch, values.len() as u32)?;
            OwnedValue::Enum { ordinal: i, text: values[i as usize].clone() }
        }
    })
}

/// The string a [`DVal::Str`] stands for: a hit's table string, or the
/// literal.
pub(crate) fn value_str<'s>(
    t: &'s SessionTables<'_>,
    v: &ValueRead,
    literal: &'s str,
) -> &'s str {
    match v {
        ValueRead::Hit(id) => t.global_value_text(*id),
        ValueRead::Literal(_) => literal,
    }
}
