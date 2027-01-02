// src/engine/wire/prepare.rs
//
// Checking values before they are written
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! A value the writer was given, checked against its slot (writer
//! rule 6) and converted, so that writing it cannot fail.

use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;

use super::charset::{BOOLEAN, lexical_charset};
use super::typed::prepare_typed;
use crate::engine::{Slot, err, internal};
use crate::grammar::informed::Schema;
use crate::lexical;
use crate::value::Value;
use crate::{Error, ErrorKind, Result};

/// A value checked against its slot and ready to write: nothing about
/// it can be refused any more.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Prepared<'a> {
    Str(Cow<'a, str>, Option<Cow<'static, [char]>>),
    /// A name: URI, local name, prefix.
    QName(String, String, Option<String>),
    Bool(bool),
    BoolPattern(bool, bool),
    Int(i64),
    UInt(u64),
    /// The sign bit is absent for an Unsigned Integer.
    BigInt {
        sign: Option<bool>,
        digits: String,
    },
    Bounded(i64, i64, i64),
    Decimal(crate::Decimal),
    /// Text from [`lexical::big_decimal`](crate::lexical::big_decimal).
    BigDecimal(String),
    Float(crate::Float),
    Binary(Vec<u8>),
    DateTime(crate::DateTime),
    List(Vec<Prepared<'static>>),
    Enum(u32, u32),
    /// A number with the `places` and `signed` of its type.
    #[cfg(feature = "exi2")]
    Number(super::exig2::Number, u32, bool),
    /// The text, and for each piece its place among how many, and its
    /// value.
    #[cfg(feature = "exi2")]
    Pieces(String, Vec<(u32, u32, Option<Prepared<'static>>)>),
    /// A member's number among how many, its type and the value.
    #[cfg(feature = "exi2")]
    Union(
        u32,
        u32,
        crate::grammar::informed::SimpleTypeId,
        alloc::boxed::Box<Prepared<'static>>,
    ),
    /// The octets of a sensitive value, not yet masked.
    #[cfg(feature = "exi2")]
    Sensitive(Vec<u8>),
}

impl Prepared<'_> {
    /// Whether the text form is empty.
    pub(crate) fn is_empty(&self) -> bool {
        match self {
            Self::Str(s, _) => s.is_empty(),
            Self::List(items) => items.is_empty(),
            Self::Binary(octets) => octets.is_empty(),
            #[cfg(feature = "exi2")]
            Self::Pieces(text, _) => text.is_empty(),
            #[cfg(feature = "exi2")]
            Self::Union(.., v) => v.is_empty(),
            #[cfg(feature = "exi2")]
            Self::Sensitive(octets) => octets.is_empty(),
            _ => false,
        }
    }

    pub(crate) fn into_owned(self) -> Prepared<'static> {
        match self {
            Self::Str(s, cs) => Prepared::Str(Cow::Owned(s.into_owned()), cs),
            Self::QName(u, l, p) => Prepared::QName(u, l, p),
            Self::Bool(b) => Prepared::Bool(b),
            Self::BoolPattern(b, d) => Prepared::BoolPattern(b, d),
            Self::Int(i) => Prepared::Int(i),
            Self::UInt(i) => Prepared::UInt(i),
            Self::BigInt { sign, digits } => Prepared::BigInt { sign, digits },
            Self::Bounded(i, lo, hi) => Prepared::Bounded(i, lo, hi),
            Self::Decimal(d) => Prepared::Decimal(d),
            Self::BigDecimal(s) => Prepared::BigDecimal(s),
            Self::Float(f) => Prepared::Float(f),
            Self::Binary(b) => Prepared::Binary(b),
            Self::DateTime(d) => Prepared::DateTime(d),
            Self::List(v) => Prepared::List(v),
            Self::Enum(i, n) => Prepared::Enum(i, n),
            #[cfg(feature = "exi2")]
            Self::Number(n, p, s) => Prepared::Number(n, p, s),
            #[cfg(feature = "exi2")]
            Self::Pieces(s, v) => Prepared::Pieces(s, v),
            #[cfg(feature = "exi2")]
            Self::Union(i, n, ty, v) => Prepared::Union(i, n, ty, v),
            #[cfg(feature = "exi2")]
            Self::Sensitive(octets) => Prepared::Sensitive(octets),
        }
    }

    /// Converts a prepared value into an [`OwnedValue`](crate::OwnedValue)
    /// using the schema representation for `ty`.
    pub(crate) fn into_value(
        self,
        schema: &Schema,
        ty: crate::grammar::informed::SimpleTypeId,
    ) -> crate::value::OwnedValue {
        use crate::grammar::informed::Representation;
        use crate::value::{BinaryKind, OwnedValue};
        let rep = schema.rep(ty);
        match self {
            Self::Str(s, _) => OwnedValue::Str(s.into_owned().into()),
            Self::QName(u, l, p) => {
                let n = crate::OwnedName::new(&u, &l);
                OwnedValue::QName(match p {
                    Some(p) if !p.is_empty() => n.with_prefix(&p),
                    _ => n,
                })
            }
            Self::Bool(b) => OwnedValue::Bool(b),
            Self::BoolPattern(b, d) => {
                if d {
                    OwnedValue::BoolDigit(b)
                } else {
                    OwnedValue::Bool(b)
                }
            }
            Self::Int(i) => OwnedValue::Int(i),
            Self::UInt(u) => match i64::try_from(u) {
                Ok(i) => OwnedValue::Int(i),
                Err(_) => OwnedValue::BigInt(alloc::format!("{u}").into()),
            },
            Self::BigInt { sign, digits } => {
                let s = if sign == Some(true) {
                    alloc::format!("-{digits}")
                } else {
                    digits
                };
                OwnedValue::BigInt(s.into())
            }
            Self::Bounded(i, _, _) => OwnedValue::Int(i),
            Self::Decimal(d) => OwnedValue::Decimal(d),
            Self::BigDecimal(s) => OwnedValue::BigDecimal(s.into()),
            Self::Float(f) => OwnedValue::Float(f),
            Self::Binary(b) => {
                let kind = match rep {
                    Representation::Binary(k) => *k,
                    _ => BinaryKind::Base64,
                };
                OwnedValue::Binary(b.into(), kind)
            }
            Self::DateTime(d) => OwnedValue::DateTime(d),
            Self::List(items) => {
                let item_ty = match rep {
                    Representation::List(it) => *it,
                    _ => ty,
                };
                OwnedValue::List(
                    items
                        .into_iter()
                        .map(|p| p.into_value(schema, item_ty))
                        .collect(),
                )
            }
            #[cfg(feature = "exi2")]
            Self::Number(n, ..) => n.into_value(),
            #[cfg(feature = "exi2")]
            Self::Pieces(text, _) => OwnedValue::Str(text.into()),
            #[cfg(feature = "exi2")]
            Self::Union(_, _, ty, v) => v.into_value(schema, ty),
            #[cfg(feature = "exi2")]
            Self::Sensitive(octets) => {
                super::sensitive::value(schema, ty, octets)
                    .expect("prepared from a value of the type")
            }
            Self::Enum(ord, _) => {
                let text = match rep {
                    Representation::Enumeration { values, .. } => {
                        values.get(ord as usize).map_or("", |v| v)
                    }
                    _ => "",
                };
                OwnedValue::Enum { ordinal: ord, text: text.into() }
            }
        }
    }
}

pub(super) fn lexical_text<'a>(v: &Value<'a>) -> Result<Cow<'a, str>> {
    match v.as_str() {
        Some(s) => Ok(Cow::Borrowed(s)),
        None => lexical_string(v).map(Cow::Owned),
    }
}

pub(super) fn unencodable(detail: &'static str) -> Error {
    err(ErrorKind::Unencodable, detail)
}

/// The text form of any value.
pub(crate) fn lexical_string(v: &Value<'_>) -> Result<String> {
    match v.as_str() {
        Some(s) => Ok(s.into()),
        None => {
            let mut size = 64;
            loop {
                let mut buf = alloc::vec![0u8; size];
                match v.write_lexical(&mut buf) {
                    Ok(s) => return Ok(s.into()),
                    Err(e)
                        if e.kind() == ErrorKind::BufferFull
                            && size < 1 << 26 =>
                    {
                        size *= 8
                    }
                    Err(e) => return Err(e),
                }
            }
        }
    }
}

/// Checks `v` against `slot` and converts it (writer rule 6).
pub(crate) fn prepare<'a>(
    schema: Option<&Schema>,
    slot: Slot,
    v: &Value<'a>,
) -> Result<Prepared<'a>> {
    match slot {
        Slot::Str | Slot::TypeText => {
            Ok(Prepared::Str(lexical_text(v)?, None))
        }
        Slot::QName | Slot::TypeName => match v {
            Value::QName(n) => Ok(Prepared::QName(
                n.uri().into(),
                n.local_name().into(),
                n.prefix().map(Into::into),
            )),
            _ => Err(unencodable("xsi:type needs a QName value")),
        },
        Slot::Nil => match v {
            Value::Bool(b) | Value::BoolDigit(b) => Ok(Prepared::Bool(*b)),
            _ => lexical::parse_bool(&lexical_text(v)?)
                .map(|(b, _)| Prepared::Bool(b))
                .ok_or_else(|| unencodable("xsi:nil needs a Boolean")),
        },
        Slot::Typed(ty) => {
            let schema = schema
                .ok_or_else(|| internal("typed slot without a schema"))?;
            prepare_typed(schema, ty, v)
        }
        Slot::Lexical(ty) => {
            let schema = schema
                .ok_or_else(|| internal("typed slot without a schema"))?;
            Ok(Prepared::Str(
                lexical_text(v)?,
                lexical_charset(schema, ty).map(Cow::Borrowed),
            ))
        }
        Slot::NilText => {
            let s = lexical_text(v)?;
            lexical::parse_bool(&s)
                .ok_or_else(|| unencodable("xsi:nil needs a Boolean"))?;
            Ok(Prepared::Str(s, Some(Cow::Borrowed(BOOLEAN))))
        }
    }
}
