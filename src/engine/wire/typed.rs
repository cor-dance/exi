// src/engine/wire/typed.rs
//
// Checking typed values
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! A value for a schema type: given typed, or as text parsed into the
//! type's datatype.

use alloc::borrow::Cow;
use alloc::vec::Vec;

use super::Prepared;
use super::prepare::{lexical_text, unencodable};
use crate::Result;
use crate::grammar::informed::{
    IntegerRep, Representation, Schema, SimpleTypeId,
};
use crate::lexical;
use crate::value::{BinaryKind, Value};

pub(super) fn prepare_typed<'a>(
    schema: &Schema,
    ty: SimpleTypeId,
    v: &Value<'a>,
) -> Result<Prepared<'a>> {
    let bad = |d| Err(unencodable(d));
    let text = || lexical_text(v);
    match schema.rep(ty) {
        Representation::String { charset } => Ok(Prepared::Str(
            text()?,
            charset.as_deref().map(|s| s.to_vec().into()),
        )),
        Representation::Boolean { pattern } => {
            let (b, digit) = match v {
                Value::Bool(b) => (*b, false),
                Value::BoolDigit(b) => (*b, true),
                _ => match lexical::parse_bool(&text()?) {
                    Some(x) => x,
                    None => return bad("not a Boolean"),
                },
            };
            Ok(if *pattern {
                Prepared::BoolPattern(b, digit)
            } else {
                Prepared::Bool(b)
            })
        }
        Representation::Integer(rep) => {
            let parsed = match v {
                Value::Int(i) => Ok(*i),
                _ => match lexical::parse_int(&text()?) {
                    Some(x) => x,
                    None => return bad("not an integer"),
                },
            };
            match (rep, parsed) {
                (IntegerRep::Signed, Ok(i)) => Ok(Prepared::Int(i)),
                (IntegerRep::Unsigned, Ok(i)) if i >= 0 => {
                    Ok(Prepared::UInt(i as u64))
                }
                (IntegerRep::Unsigned, Err((false, digits))) => {
                    Ok(Prepared::BigInt { sign: None, digits })
                }
                (IntegerRep::Signed, Err((negative, digits))) => {
                    Ok(Prepared::BigInt { sign: Some(negative), digits })
                }
                (IntegerRep::Bounded { min, max }, Ok(i))
                    if (*min..=*max).contains(&i) =>
                {
                    Ok(Prepared::Bounded(i, *min, *max))
                }
                _ => bad("integer outside the type's range"),
            }
        }
        Representation::Decimal => match v {
            Value::Decimal(d) => Ok(Prepared::Decimal(*d)),
            Value::Int(i) => {
                Ok(Prepared::Decimal(crate::Decimal::from_scaled(*i, 0)))
            }
            _ => {
                let s = text()?;
                if let Ok(d) = lexical::parse_decimal(&s) {
                    return Ok(Prepared::Decimal(d));
                }
                lexical::big_decimal(&s)
                    .map(Prepared::BigDecimal)
                    .or_else(|_| bad("not a decimal"))
            }
        },
        Representation::Float => match v {
            Value::Float(f) => Ok(Prepared::Float(*f)),
            Value::Int(i) => {
                Ok(Prepared::Float(crate::Float { mantissa: *i, exponent: 0 }))
            }
            _ => lexical::parse_float(&text()?)
                .ok()
                .map(Prepared::Float)
                .map_or_else(|| bad("not a float"), Ok),
        },
        Representation::Binary(kind) => match v {
            Value::Binary(b, _) => Ok(Prepared::Binary(b.to_vec())),
            _ => {
                let s = text()?;
                let r = match kind {
                    BinaryKind::Hex => lexical::parse_hex(&s).ok(),
                    BinaryKind::Base64 => lexical::parse_base64(&s).ok(),
                };
                r.map(Prepared::Binary)
                    .map_or_else(|| bad("not binary in the type's form"), Ok)
            }
        },
        Representation::DateTime(kind) => match v {
            Value::DateTime(d) if d.kind == *kind => {
                Ok(Prepared::DateTime(*d))
            }
            Value::DateTime(_) => bad("a date-time of another kind"),
            _ => lexical::parse_datetime(&text()?, *kind)
                .ok()
                .map(Prepared::DateTime)
                .map_or_else(|| bad("not a date-time of the type's kind"), Ok),
        },
        Representation::List(item) => {
            let mut out = Vec::new();
            match v {
                Value::List(items) => {
                    for x in items.iter() {
                        out.push(
                            prepare_typed(schema, *item, &x)?.into_owned(),
                        );
                    }
                }
                _ => {
                    let s = text()?;
                    for x in lexical::list_items(&s) {
                        out.push(
                            prepare_typed(schema, *item, &Value::Str(x))?
                                .into_owned(),
                        );
                    }
                }
            }
            Ok(Prepared::List(out))
        }
        #[cfg(feature = "exi2")]
        Representation::Number { places, signed } => {
            super::exig2::prepare_number(&text()?, *places, *signed)
        }
        #[cfg(feature = "exi2")]
        Representation::Pieces(p) => {
            super::exig2::prepare_pieces(schema, p, &text()?)
        }
        #[cfg(feature = "exi2")]
        Representation::Union(members) => {
            super::exig2::prepare_union(schema, members, &text()?)
        }
        #[cfg(feature = "exi2")]
        Representation::Sensitive(inner) => {
            super::sensitive::prepare(schema, *inner, v)
        }
        Representation::Enumeration { values, base } => {
            let n = values.len() as u32;
            match v {
                Value::Enum { ordinal, .. } if *ordinal < n => {
                    Ok(Prepared::Enum(*ordinal, n))
                }
                _ => {
                    let s = text()?;
                    let find = |s: &str| values.iter().position(|x| x == s);
                    // Space at the ends never keeps a value from being
                    // written, also where its type preserves it.
                    let ordinal = find(&s)
                        .or_else(|| find(&schema.white_space(ty).apply(&s)))
                        .or_else(|| {
                            let s = s.trim_matches([' ', '\t', '\n', '\r']);
                            find(s).or_else(|| {
                                enum_value(schema, *base, values, s)
                            })
                        });
                    match ordinal {
                        Some(i) => Ok(Prepared::Enum(i as u32, n)),
                        None => bad("not one of the enumerated values"),
                    }
                }
            }
        }
    }
}

// Different lexical forms can name the same enumeration value.
fn enum_value(
    schema: &Schema,
    base: SimpleTypeId,
    values: &[Cow<'static, str>],
    s: &str,
) -> Option<usize> {
    fn find<T: PartialEq>(
        values: &[Cow<'static, str>],
        s: &str,
        parse: impl Fn(&str) -> Option<T>,
    ) -> Option<usize> {
        let v = parse(s)?;
        values.iter().position(|x| parse(x).is_some_and(|t| t == v))
    }
    match schema.rep(base) {
        Representation::Integer(_) => find(values, s, lexical::parse_int),
        Representation::Float => {
            find(values, s, |s| lexical::parse_float(s).ok())
        }
        Representation::Decimal => {
            find(values, s, |s| lexical::parse_decimal(s).ok())
        }
        Representation::Boolean { .. } => {
            find(values, s, |s| lexical::parse_bool(s).map(|(b, _)| b))
        }
        #[cfg(feature = "exi2")]
        Representation::Number { .. }
        | Representation::Pieces(_)
        | Representation::Union(_)
        | Representation::Sensitive(_) => find(values, s, |s| {
            let v = prepare_typed(schema, base, &Value::Str(s)).ok()?;
            Some(v.into_owned())
        }),
        _ => None,
    }
}
