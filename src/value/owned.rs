// src/value/owned.rs
//
// Owned values and conversions into values
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use alloc::boxed::Box;
use alloc::vec::Vec;

use super::{BinaryKind, DateTime, Decimal, Float, ListRef, Value};
use crate::name::OwnedName;

/// [`Value`] with owned data.
///
/// ```
/// use exi::{OwnedValue, Value};
/// let kept = Value::Int(42).to_owned();
/// assert_eq!(kept, OwnedValue::Int(42));
/// assert_eq!(kept.as_value().as_i64(), Some(42));
/// ```
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OwnedValue {
    Str(Box<str>),
    Bool(bool),
    BoolDigit(bool),
    Int(i64),
    BigInt(Box<str>),
    Decimal(Decimal),
    BigDecimal(Box<str>),
    Float(Float),
    Binary(Box<[u8]>, BinaryKind),
    DateTime(DateTime),
    QName(OwnedName),
    List(Vec<OwnedValue>),
    Enum { ordinal: u32, text: Box<str> },
}

impl OwnedValue {
    /// Borrows the value and its payload.
    ///
    /// ```
    /// use exi::{Value, OwnedValue};
    /// assert_eq!(OwnedValue::Str("note".into()).as_value(), Value::Str("note"));
    /// ```
    pub fn as_value(&self) -> Value<'_> {
        match self {
            OwnedValue::Str(s) => Value::Str(s),
            OwnedValue::Bool(b) => Value::Bool(*b),
            OwnedValue::BoolDigit(b) => Value::BoolDigit(*b),
            OwnedValue::Int(i) => Value::Int(*i),
            OwnedValue::BigInt(s) => Value::BigInt(s),
            OwnedValue::Decimal(d) => Value::Decimal(*d),
            OwnedValue::BigDecimal(s) => Value::BigDecimal(s),
            OwnedValue::Float(f) => Value::Float(*f),
            OwnedValue::Binary(b, k) => Value::Binary(b, *k),
            OwnedValue::DateTime(d) => Value::DateTime(*d),
            OwnedValue::QName(n) => Value::QName(n.as_name()),
            OwnedValue::List(items) => Value::List(ListRef::Owned(items)),
            OwnedValue::Enum { ordinal, text } => {
                Value::Enum { ordinal: *ordinal, text }
            }
        }
    }
}

mod sealed {
    pub trait Sealed {}
}

/// Anything usable as a value in writer calls. Sealed. Implemented for
/// `&str`, `bool`, `i32`, `u32`, `i64`, [`Decimal`], [`Float`],
/// [`DateTime`], [`Value`] and `&OwnedValue`.
///
/// ```
/// use exi::{IntoValue, Value};
/// assert_eq!("hi".to_value(), Value::Str("hi"));
/// assert_eq!(7u32.to_value(), Value::Int(7));
/// assert_eq!(u32::MAX.to_value(), Value::Int(4_294_967_295));
/// assert_eq!(true.to_value(), Value::Bool(true));
/// ```
pub trait IntoValue: sealed::Sealed {
    /// Returns the EXI value represented by this input.
    ///
    /// ```
    /// use exi::{IntoValue, Value};
    /// assert_eq!(42_i64.to_value(), Value::Int(42));
    /// ```
    fn to_value(&self) -> Value<'_>;
}

macro_rules! sealed_to_value {
    ($($t:ty => |$v:ident| $e:expr),* $(,)?) => { $(
        impl sealed::Sealed for $t {}
        impl IntoValue for $t {
            fn to_value(&self) -> Value<'_> {
                let $v = self;
                $e
            }
        }
    )* };
}
sealed_to_value!(
    &str => |v| Value::Str(v),
    bool => |v| Value::Bool(*v),
    i32 => |v| Value::Int(*v as i64),
    u32 => |v| Value::Int(*v as i64),
    i64 => |v| Value::Int(*v),
    Decimal => |v| Value::Decimal(*v),
    Float => |v| Value::Float(*v),
    DateTime => |v| Value::DateTime(*v),
    Value<'_> => |v| *v,
    &OwnedValue => |v| v.as_value(),
);
