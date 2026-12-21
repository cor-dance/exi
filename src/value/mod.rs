// src/value/mod.rs
//
// Values of attributes and character content
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Schema-less streams carry every value as a string. Schema-informed
//! streams carry values typed by their schema datatype, and the reader
//! delivers them typed: a program that reads numbers gets
//! numbers. [`Value::write_lexical`] gives the text form to callers
//! that want it, written into a caller buffer without allocating.
//!
//! # Datatypes and their values
//!
//! | EXI datatype | `Value` | Wire form (written by [`crate::coding::datatypes`]) |
//! |---|---|---|
//! | String | `Str` | length in characters, then each character as a code point (or a table hit) |
//! | Boolean | `Bool`; `BoolDigit` when the type has a pattern facet and the form was `0`/`1` | 1 bit; 2 bits with a pattern facet: 0 `false`, 1 `0`, 2 `true`, 3 `1` |
//! | Integer, Unsigned Integer | `Int(i64)`, or `BigInt(&str)` of decimal digits when outside `i64` | see `coding::datatypes` |
//! | Decimal | `Decimal`, or `BigDecimal(&str)` when a part exceeds `u64` | sign, integral part, fraction with its digits reversed |
//! | Float | `Float` | mantissa and base-10 exponent |
//! | Binary | `Binary(&[u8], BinaryKind)` | length, then the octets |
//! | Date-Time | `DateTime` | components by kind |
//! | QName | `QName(Name)` | the value of `xsi:type` only |
//! | List | `List(ListRef)` | item count, then each item |
//! | Enumeration | `Enum { ordinal, text }` | the ordinal in the type's value order |
//!
//! # Lexical forms written by `write_lexical`
//!
//! Each is the canonical form XML Schema 1.0 defines for the datatype,
//! so equal values always print equally.
//!
//! | Value | Form | Examples |
//! |---|---|---|
//! | `Str`, `BigInt`, `BigDecimal`, `Enum` | the text as is | |
//! | `Bool` | `true`, `false` | |
//! | `BoolDigit` | `1`, `0` | |
//! | `Int` | decimal digits, `-` before negatives, no `+`, no leading zeros | `0`, `-12` |
//! | `Decimal` | integral digits, `.`, fraction digits; at least one digit on each side; trailing fraction zeros removed except one; no sign on zero | `3.05`, `3.0`, `-0.5`, `0.0` |
//! | `Float` | one non-zero digit, `.`, at least one more digit, `E`, exponent without `+` or leading zeros; zero is `0.0E0`; special values `INF`, `-INF`, `NaN` | `2.153E1`, `-1.0E-3` |
//! | `Binary` Base64 | RFC 4648 Base64 with `=` padding and no line breaks | `aGk=` |
//! | `Binary` Hex | two upper-case hex digits per octet | `0AFF` |
//! | `DateTime` | by kind, below | |
//! | `QName` | `prefix:local`, or `local` without a prefix | |
//! | `List` | the items' forms separated by one space | `1 2 3` |
//!
//! Date-time forms. `YYYY` is the year with at least four digits and
//! `-` when negative; the other fields are two digits. `.fff` is the
//! fraction with its leading zeros, trailing zeros removed, omitted
//! when 0. The time zone is `Z` for 0 minutes, otherwise `+hh:mm`
//! or `-hh:mm`, omitted when absent.
//!
//! | Kind | Form |
//! |---|---|
//! | `GYear` | `YYYY` |
//! | `GYearMonth` | `YYYY-MM` |
//! | `Date` | `YYYY-MM-DD` |
//! | `DateTime` | `YYYY-MM-DDThh:mm:ss.fff` |
//! | `Time` | `hh:mm:ss.fff` |
//! | `GMonth` | `--MM` |
//! | `GMonthDay` | `--MM-DD` |
//! | `GDay` | `---DD` |
mod datetime;
mod flags;
mod list;
mod number;
mod owned;
mod write;

pub use datetime::{DateTime, DateTimeKind};
pub use flags::ValueFlags;
pub use list::ListRef;
pub use number::{Decimal, Float};
pub use owned::{IntoValue, OwnedValue};

use crate::Result;
use crate::name::Name;
use write::{Cursor, write_value};

/// A value, borrowing its strings from the reader or the caller.
///
/// ```
/// use exi::{Value, Decimal, Float, ListRef};
/// let mut buf = [0u8; 32];
/// assert_eq!(Value::Int(-12).write_lexical(&mut buf)?, "-12");
/// assert_eq!(Value::Int(i64::MIN).write_lexical(&mut buf)?, "-9223372036854775808");
/// assert_eq!(Value::Decimal(Decimal::new(false, 3, 5, 2)).write_lexical(&mut buf)?, "3.05");
/// assert_eq!(Value::Decimal(Decimal::new(false, 3, 0, 0)).write_lexical(&mut buf)?, "3.0");
/// assert_eq!(Value::Decimal(Decimal::new(false, 3, 50, 3)).write_lexical(&mut buf)?, "3.05");
/// assert_eq!(Value::Decimal(Decimal::new(true, 0, 0, 0)).write_lexical(&mut buf)?, "0.0");
/// assert_eq!(Value::Float(Float { mantissa: 2153, exponent: -2 }).write_lexical(&mut buf)?, "2.153E1");
/// assert_eq!(Value::Float(Float { mantissa: -1, exponent: -3 }).write_lexical(&mut buf)?, "-1.0E-3");
/// assert_eq!(Value::Float(Float { mantissa: 0, exponent: 5 }).write_lexical(&mut buf)?, "0.0E0");
/// assert_eq!(Value::Float(Float::NEG_INFINITY).write_lexical(&mut buf)?, "-INF");
/// assert_eq!(Value::Float(Float::NAN).write_lexical(&mut buf)?, "NaN");
/// assert_eq!(Value::BoolDigit(true).write_lexical(&mut buf)?, "1");
/// assert_eq!(Value::Binary(b"hi", exi::BinaryKind::Base64).write_lexical(&mut buf)?, "aGk=");
/// assert_eq!(Value::Binary(&[0x0a, 0xff], exi::BinaryKind::Hex).write_lexical(&mut buf)?, "0AFF");
/// assert_eq!(Value::Binary(&[], exi::BinaryKind::Base64).write_lexical(&mut buf)?, "");
/// let items = [Value::Int(1), Value::Int(2), Value::Int(3)];
/// assert_eq!(Value::List(ListRef::Values(&items)).write_lexical(&mut buf)?, "1 2 3");
/// assert_eq!(Value::List(ListRef::Values(&[])).write_lexical(&mut buf)?, "");
/// # Ok::<(), exi::Error>(())
/// ```
///
/// A buffer that is too small is `ErrorKind::BufferFull`; exactly large
/// enough succeeds.
///
/// ```
/// use exi::{Value, ErrorKind};
/// let mut two = [0u8; 2];
/// assert_eq!(Value::Str("hi").write_lexical(&mut two)?, "hi");
/// assert_eq!(Value::Str("hey").write_lexical(&mut two).unwrap_err().kind(), ErrorKind::BufferFull);
/// assert_eq!(Value::Str("").write_lexical(&mut [])?, "");
/// # Ok::<(), exi::Error>(())
/// ```
#[non_exhaustive]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Value<'a> {
    Str(&'a str),
    Bool(bool),
    /// A Boolean whose lexical form was `1` or `0` (types with a
    /// pattern facet).
    BoolDigit(bool),
    Int(i64),
    /// An integer outside `i64`: optional `-`, then decimal digits
    /// without leading zeros.
    BigInt(&'a str),
    Decimal(Decimal),
    /// A decimal whose integral or fraction part exceeds `u64`, in
    /// canonical lexical form.
    BigDecimal(&'a str),
    Float(Float),
    Binary(&'a [u8], BinaryKind),
    DateTime(DateTime),
    QName(Name<'a>),
    List(ListRef<'a>),
    Enum {
        ordinal: u32,
        text: &'a str,
    },
}

impl<'a> Value<'a> {
    /// The canonical lexical form (module table), written into `buf`.
    ///
    /// ```
    /// use exi::Value;
    /// let mut buf = [0; 8];
    /// assert_eq!(Value::Int(-42).write_lexical(&mut buf)?, "-42");
    /// # Ok::<(), exi::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// `ErrorKind::BufferFull` when `buf` is too small;
    /// `ErrorKind::Value` for a value no lexical form exists for: a
    /// `Decimal` whose fraction has more digits than `fraction_digits`,
    /// a `DateTime` with a field out of range (month 0 or above 12, day
    /// 0 or above 31, hour above 24, minute or second above 59, time
    /// zone beyond ±14:00).
    pub fn write_lexical<'b>(&self, buf: &'b mut [u8]) -> Result<&'b str> {
        let mut c = Cursor { buf, len: 0 };
        write_value(self, &mut c)?;
        let Cursor { buf, len } = c;
        // Every piece written was a &str, so the bytes are UTF-8.
        Ok(core::str::from_utf8(&buf[..len]).expect("UTF-8"))
    }
    /// The text of `Str`, `BigInt`, `BigDecimal` and `Enum`.
    ///
    /// ```
    /// use exi::Value;
    /// assert_eq!(Value::Str("note").as_str(), Some("note"));
    /// ```
    pub fn as_str(&self) -> Option<&'a str> {
        match *self {
            Value::Str(s) | Value::BigInt(s) | Value::BigDecimal(s) => Some(s),
            Value::Enum { text, .. } => Some(text),
            _ => None,
        }
    }
    /// Returns the integer from an integer value.
    ///
    /// ```
    /// use exi::Value;
    /// assert_eq!(Value::Int(42).as_i64(), Some(42));
    /// ```
    pub fn as_i64(&self) -> Option<i64> {
        if let Value::Int(i) = *self { Some(i) } else { None }
    }
    /// Returns the boolean from either boolean representation.
    ///
    /// ```
    /// use exi::Value;
    /// assert_eq!(Value::BoolDigit(true).as_bool(), Some(true));
    /// ```
    pub fn as_bool(&self) -> Option<bool> {
        match *self {
            Value::Bool(b) | Value::BoolDigit(b) => Some(b),
            _ => None,
        }
    }
    /// Copies the value into an owned value.
    ///
    /// ```
    /// use exi::{Value, OwnedValue};
    /// assert_eq!(Value::Str("note").to_owned(), OwnedValue::Str("note".into()));
    /// ```
    pub fn to_owned(&self) -> OwnedValue {
        match *self {
            Value::Str(s) => OwnedValue::Str(s.into()),
            Value::Bool(b) => OwnedValue::Bool(b),
            Value::BoolDigit(b) => OwnedValue::BoolDigit(b),
            Value::Int(i) => OwnedValue::Int(i),
            Value::BigInt(s) => OwnedValue::BigInt(s.into()),
            Value::Decimal(d) => OwnedValue::Decimal(d),
            Value::BigDecimal(s) => OwnedValue::BigDecimal(s.into()),
            Value::Float(f) => OwnedValue::Float(f),
            Value::Binary(b, k) => OwnedValue::Binary(b.into(), k),
            Value::DateTime(d) => OwnedValue::DateTime(d),
            Value::QName(n) => OwnedValue::QName(n.to_owned()),
            Value::List(items) => {
                OwnedValue::List(items.iter().map(|v| v.to_owned()).collect())
            }
            Value::Enum { ordinal, text } => {
                OwnedValue::Enum { ordinal, text: text.into() }
            }
        }
    }
}

/// How a binary value is written as text.
///
/// ```
/// use exi::{BinaryKind, Value};
/// let mut buf = [0; 16];
/// assert_eq!(Value::Binary(b"hi", BinaryKind::Hex).write_lexical(&mut buf)?, "6869");
/// assert_eq!(Value::Binary(b"hi", BinaryKind::Base64).write_lexical(&mut buf)?, "aGk=");
/// # Ok::<(), exi::Error>(())
/// ```
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum BinaryKind {
    Base64,
    Hex,
}
