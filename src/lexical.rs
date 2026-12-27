// src/lexical.rs
//
// Parsing lexical forms into typed values
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! The lexical forms of XML Schema's datatypes, read into the values
//! EXI codes.
//!
//! Every parser trims XML whitespace first. It takes the canonical and
//! the common forms, and tells text that is not in the lexical space
//! from a value that is, but is larger than its Rust type holds:
//!
//! ```
//! use exi::lexical::{LexicalError, parse_decimal, parse_integer};
//! assert_eq!(parse_integer(" +42 "), Ok(42));
//! assert_eq!(parse_integer("4x"), Err(LexicalError::Invalid));
//! assert_eq!(parse_integer("9223372036854775808"), Err(LexicalError::Range));
//! assert_eq!(parse_decimal("1.").unwrap(), parse_decimal("1").unwrap());
//! ```
//!
//! To write a value, use [`Value::write_lexical`](crate::Value::write_lexical).

use alloc::string::String;
use alloc::vec::Vec;

use crate::chars::is_space;
use crate::value::{DateTime as Dt, DateTimeKind, Decimal, Float};

/// Why text gives no value.
///
/// ```
/// use exi::lexical::LexicalError;
/// assert_eq!(LexicalError::Invalid.to_string(), "not in the lexical space");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LexicalError {
    /// The text is not a lexical form of the datatype.
    Invalid,
    /// The text is a lexical form, but its value has more digits than
    /// the Rust type holds.
    Range,
}

impl core::fmt::Display for LexicalError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            LexicalError::Invalid => "not in the lexical space",
            LexicalError::Range => "a value out of range",
        })
    }
}

impl core::error::Error for LexicalError {}

use LexicalError::{Invalid, Range};

type Parsed<T> = Result<T, LexicalError>;

fn trim(s: &str) -> &str {
    s.trim_matches(is_space)
}

pub(crate) fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Whether a number is negative, and the rest of it.
fn sign(s: &str) -> (bool, &str) {
    match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    }
}

/// The digits before and after the point; one side may be empty.
fn point(s: &str) -> Parsed<(&str, &str)> {
    let (int, frac) = s.split_once('.').unwrap_or((s, ""));
    if (int.is_empty() && frac.is_empty())
        || !(int.is_empty() || digits(int))
        || !(frac.is_empty() || digits(frac))
    {
        return Err(Invalid);
    }
    Ok((int, frac))
}

/// `xs:boolean`: `true`, `false`, `1` or `0`.
///
/// ```
/// use exi::lexical::parse_boolean;
/// assert_eq!(parse_boolean("1"), Ok(true));
/// assert!(parse_boolean("TRUE").is_err());
/// ```
pub fn parse_boolean(s: &str) -> Result<bool, LexicalError> {
    parse_bool(s).map(|(b, _)| b).ok_or(Invalid)
}

/// `(value, is_digit_form)`: `true`/`false` or `1`/`0`.
pub(crate) fn parse_bool(s: &str) -> Option<(bool, bool)> {
    match trim(s) {
        "true" => Some((true, false)),
        "false" => Some((false, false)),
        "1" => Some((true, true)),
        "0" => Some((false, true)),
        _ => None,
    }
}

/// `xs:integer`, and the types derived from it: an optional sign and
/// digits. `Range` when it does not fit `i64`.
///
/// ```
/// use exi::lexical::{LexicalError, parse_integer};
/// assert_eq!(parse_integer("-007"), Ok(-7));
/// assert_eq!(parse_integer("1.0"), Err(LexicalError::Invalid));
/// ```
pub fn parse_integer(s: &str) -> Result<i64, LexicalError> {
    parse_int(s).ok_or(Invalid)?.map_err(|_| Range)
}

/// An integer: optional sign, digits. `Err(digits)` when it does not
/// fit `i64`: the sign and the digits without leading zeros.
pub(crate) fn parse_int(s: &str) -> Option<Result<i64, (bool, String)>> {
    let s = trim(s);
    let (neg, body) = sign(s);
    if !digits(body) {
        return None;
    }
    match s.parse::<i64>() {
        Ok(v) => Some(Ok(v)),
        Err(_) => {
            let d = body.trim_start_matches('0');
            Some(Err((neg, String::from(if d.is_empty() { "0" } else { d }))))
        }
    }
}

/// `xs:decimal`: an optional sign and digits with an optional point.
/// `Range` when the integral part does not fit `u64`, or more than 19
/// fraction digits remain without trailing zeros.
///
/// ```
/// use exi::{Decimal, lexical::{LexicalError, parse_decimal}};
/// assert_eq!(parse_decimal("-1.50"), Ok(Decimal::new(true, 1, 5, 1)));
/// assert_eq!(parse_decimal("1e3"), Err(LexicalError::Invalid));
/// assert_eq!(parse_decimal("0.00000000000000000001"), Err(LexicalError::Range));
/// ```
pub fn parse_decimal(s: &str) -> Result<Decimal, LexicalError> {
    let (neg, body) = sign(trim(s));
    let (int, frac) = point(body)?;
    let frac = frac.trim_end_matches('0');
    if frac.len() > 19 {
        return Err(Range);
    }
    let number = |s: &str| match s {
        "" => Ok(0),
        s => s.parse::<u64>().map_err(|_| Range),
    };
    let (integral, fraction) = (number(int)?, number(frac)?);
    Ok(Decimal::new(
        neg && (integral != 0 || fraction != 0),
        integral,
        fraction,
        frac.len() as u8,
    ))
}

/// A decimal of any size as text for
/// [`Value::BigDecimal`](crate::Value::BigDecimal): `-12.5`, with
/// digits on both sides of the point and no other zeros.
pub(crate) fn big_decimal(s: &str) -> Parsed<String> {
    let (neg, body) = sign(trim(s));
    let (int, frac) = point(body)?;
    let sign = if neg { "-" } else { "" };
    let int = int.trim_start_matches('0');
    let frac = frac.trim_end_matches('0');
    // A side with no digits left is written as 0.
    Ok(alloc::format!("{sign}{int:0>1}.{frac:0>1}"))
}

/// `xs:float` and `xs:double`: `INF`, `-INF`, `NaN`, or a decimal with
/// an optional exponent. The value is exact, so `Range` means that EXI
/// cannot hold it: the mantissa without trailing zeros does not fit
/// `i64`, or the exponent is out of range.
///
/// ```
/// use exi::{Float, lexical::{LexicalError, parse_float}};
/// assert_eq!(parse_float("1.5E3"), Ok(Float { mantissa: 15, exponent: 2 }));
/// assert_eq!(parse_float("-INF"), Ok(Float::NEG_INFINITY));
/// assert_eq!(parse_float("inf"), Err(LexicalError::Invalid));
/// assert_eq!(parse_float("1e99999"), Err(LexicalError::Range));
/// ```
pub fn parse_float(s: &str) -> Result<Float, LexicalError> {
    let s = trim(s);
    match s {
        "INF" | "+INF" => return Ok(Float::INFINITY),
        "-INF" => return Ok(Float::NEG_INFINITY),
        "NaN" => {
            return Ok(Float {
                mantissa: 0,
                exponent: Float::SPECIAL_EXPONENT,
            });
        }
        _ => {}
    }
    let (num, exp) = match s.find(['e', 'E']) {
        Some(i) => (&s[..i], &s[i + 1..]),
        None => (s, "0"),
    };
    let (neg, body) = sign(num);
    let (int, frac) = point(body)?;
    if !digits(sign(exp).1) {
        return Err(Invalid);
    }
    // Strip trailing zeros before checking the signed EXI mantissa.
    // Rounding a long mantissa would change the value on the wire.
    let digits = int.bytes().chain(frac.bytes());
    let zeros = digits.clone().rev().take_while(|&b| b == b'0').count();
    let len = int.len() + frac.len() - zeros;
    let exp = exp.parse::<i64>().map_err(|_| Range)?;
    if len == 0 {
        return Ok(Float { mantissa: 0, exponent: 0 });
    }
    let exp = exp.checked_add(zeros as i64 - frac.len() as i64);
    let exp = exp.ok_or(Range)?;
    let m = digits.take(len).try_fold(0i64, |m, b| {
        let d = i64::from(b - b'0');
        m.checked_mul(10)?.checked_add(if neg { -d } else { d })
    });
    let m = m.ok_or(Range)?;
    if !(Float::MIN_EXPONENT as i64..=Float::MAX_EXPONENT as i64)
        .contains(&exp)
    {
        return Err(Range);
    }
    Ok(Float { mantissa: m, exponent: exp as i16 })
}

fn num<T: core::str::FromStr>(s: &str, len: usize) -> Parsed<T> {
    if s.len() != len || !digits(s) {
        return Err(Invalid);
    }
    s.parse().map_err(|_| Invalid)
}

/// `xs:dateTime`, `xs:date`, `xs:time` and the `g` types: the form of
/// `kind`, with an optional time zone (`Z` or `±hh:mm`). `Range` when
/// the year does not fit `i64`, or a second has more than 19 fraction
/// digits without trailing zeros.
///
/// The day is checked against 31, not against its month: `2026-02-30`
/// is accepted, as EXI can code it.
///
/// ```
/// use exi::{DateTimeKind, lexical::{LexicalError, parse_datetime}};
/// let d = parse_datetime("2026-12-22T19:07:00-08:00", DateTimeKind::DateTime)?;
/// assert_eq!((d.year, d.month, d.hour, d.tz_minutes), (2026, 12, 19, Some(-480)));
/// assert_eq!(parse_datetime("2026-13", DateTimeKind::GYearMonth), Err(LexicalError::Invalid));
/// # Ok::<(), LexicalError>(())
/// ```
pub fn parse_datetime(
    s: &str,
    kind: DateTimeKind,
) -> Result<Dt, LexicalError> {
    use DateTimeKind::*;
    let mut s = trim(s);
    // Every date-time form is ASCII; checking first also keeps the
    // slicing below on character boundaries.
    if !s.is_ascii() {
        return Err(Invalid);
    }
    let mut d = Dt {
        kind,
        year: 0,
        month: 0,
        day: 0,
        hour: 0,
        minute: 0,
        second: 0,
        fraction: None,
        tz_minutes: None,
    };
    // Time zone at the end.
    if let Some(rest) = s.strip_suffix('Z') {
        d.tz_minutes = Some(0);
        s = rest;
    } else if s.len() >= 6 {
        let (head, tail) = s.split_at(s.len() - 6);
        let b = tail.as_bytes();
        // Date parts never hold ':', so a sign followed by hh:mm at the
        // end is a zone.
        if (b[0] == b'+' || b[0] == b'-') && b[3] == b':' && !head.is_empty() {
            let h: i16 = num(&tail[1..3], 2)?;
            let m: i16 = num(&tail[4..6], 2)?;
            let v = h * 60 + m;
            if v > 14 * 60 || m > 59 {
                return Err(Invalid);
            }
            d.tz_minutes = Some(if b[0] == b'-' { -v } else { v });
            s = head;
        }
    }
    let year = |s: &str| -> Parsed<i64> {
        let (neg, body) = match s.strip_prefix('-') {
            Some(b) => (true, b),
            None => (false, s),
        };
        if body.len() < 4
            || !digits(body)
            || (body.len() > 4 && body.starts_with('0'))
        {
            return Err(Invalid);
        }
        let y: i64 = body.parse().map_err(|_| Range)?;
        Ok(if neg { -y } else { y })
    };
    let time = |d: &mut Dt, s: &str| -> Parsed<()> {
        let (hms, frac) = match s.split_once('.') {
            Some((_, "")) => return Err(Invalid),
            Some(parts) => parts,
            None => (s, ""),
        };
        let p: Vec<&str> = hms.split(':').collect();
        if p.len() != 3 {
            return Err(Invalid);
        }
        d.hour = num(p[0], 2)?;
        d.minute = num(p[1], 2)?;
        d.second = num(p[2], 2)?;
        if !frac.is_empty() {
            if !digits(frac) {
                return Err(Invalid);
            }
            let f = frac.trim_end_matches('0');
            if f.len() > 19 {
                return Err(Range);
            }
            if !f.is_empty() {
                d.fraction =
                    Some((f.parse().map_err(|_| Range)?, f.len() as u8));
            }
        }
        if d.hour > 24
            || d.minute > 59
            || d.second > 59
            || (d.hour == 24
                && (d.minute, d.second, d.fraction) != (0, 0, None))
        {
            return Err(Invalid);
        }
        Ok(())
    };
    // Splits "YYYY-MM-DD" style text from the right: the year may have
    // a sign and more digits.
    let ymd = |d: &mut Dt, s: &str, parts: usize| -> Parsed<()> {
        let mut rest = s;
        let mut tail = Vec::new();
        for _ in 1..parts {
            let i = rest.rfind('-').ok_or(Invalid)?;
            tail.push(&rest[i + 1..]);
            rest = &rest[..i];
        }
        d.year = year(rest)?;
        tail.reverse();
        if let Some(m) = tail.first() {
            d.month = num(m, 2)?;
        }
        if let Some(dd) = tail.get(1) {
            d.day = num(dd, 2)?;
        }
        Ok(())
    };
    let after = |s, p| str::strip_prefix(s, p).ok_or(Invalid);
    match kind {
        GYear => d.year = year(s)?,
        GYearMonth => ymd(&mut d, s, 2)?,
        Date => ymd(&mut d, s, 3)?,
        DateTime => {
            let (date, t) = s.split_once('T').ok_or(Invalid)?;
            ymd(&mut d, date, 3)?;
            time(&mut d, t)?;
        }
        Time => time(&mut d, s)?,
        GMonth => d.month = num(after(s, "--")?, 2)?,
        GMonthDay => {
            let s = after(s, "--")?;
            let (m, dd) = s.split_once('-').ok_or(Invalid)?;
            d.month = num(m, 2)?;
            d.day = num(dd, 2)?;
        }
        GDay => d.day = num(after(s, "---")?, 2)?,
    }
    let uses_month =
        matches!(kind, GYearMonth | Date | DateTime | GMonth | GMonthDay);
    let uses_day = matches!(kind, Date | DateTime | GMonthDay | GDay);
    if (uses_month && !(1..=12).contains(&d.month))
        || (uses_day && !(1..=31).contains(&d.day))
    {
        return Err(Invalid);
    }
    Ok(d)
}

/// `xs:hexBinary`: pairs of hexadecimal digits.
///
/// ```
/// use exi::lexical::parse_hex;
/// assert_eq!(parse_hex("0fB7"), Ok(vec![0x0f, 0xb7]));
/// assert!(parse_hex("0fB").is_err());
/// ```
pub fn parse_hex(s: &str) -> Result<Vec<u8>, LexicalError> {
    let s = trim(s).as_bytes();
    if !s.len().is_multiple_of(2) {
        return Err(Invalid);
    }
    let v = |c: u8| match (c as char).to_digit(16) {
        Some(d) => Ok(d as u8),
        None => Err(Invalid),
    };
    s.chunks(2).map(|p| Ok(v(p[0])? << 4 | v(p[1])?)).collect()
}

/// `xs:base64Binary`: groups of four, with XML whitespace anywhere. The
/// unused bits before a `=` are not checked.
///
/// ```
/// use exi::lexical::parse_base64;
/// assert_eq!(parse_base64("ZXhp IQ=="), Ok(b"exi!".to_vec()));
/// assert!(parse_base64("ZXhpIQ").is_err());
/// ```
pub fn parse_base64(s: &str) -> Result<Vec<u8>, LexicalError> {
    let v = |c: u8| -> Parsed<u32> {
        Ok(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(Invalid),
        } as u32)
    };
    let clean: Vec<u8> = s
        .bytes()
        .filter(|b| !matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
        .collect();
    if !clean.len().is_multiple_of(4) {
        return Err(Invalid);
    }
    let mut out = Vec::with_capacity(clean.len() / 4 * 3);
    for (i, q) in clean.chunks(4).enumerate() {
        let last = i + 1 == clean.len() / 4;
        let pad = q.iter().rev().take_while(|b| **b == b'=').count();
        if pad > 2 || (pad > 0 && !last) {
            return Err(Invalid);
        }
        let mut n = 0u32;
        for &c in &q[..4 - pad] {
            n = n << 6 | v(c)?;
        }
        n <<= 6 * pad as u32;
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&bytes[..3 - pad]);
    }
    Ok(out)
}

/// The items of a list: what XML whitespace separates.
///
/// ```
/// use exi::lexical::list_items;
/// assert_eq!(list_items(" a  b\n").collect::<Vec<_>>(), ["a", "b"]);
/// ```
pub fn list_items(s: &str) -> impl Iterator<Item = &str> {
    s.split(is_space).filter(|x| !x.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn float_mantissas_are_exact() {
        for m in [i64::MIN, i64::MIN + 1, i64::MAX] {
            let s = alloc::format!("{m}.00E+0");
            assert_eq!(
                parse_float(&s),
                Ok(Float { mantissa: m, exponent: 0 })
            );
        }
        for s in [
            "9223372036854775808",
            "-9223372036854775809",
            "1.2e-9223372036854775808",
            "10e9223372036854775807",
            "1e99999999999999999999",
        ] {
            assert_eq!(parse_float(s), Err(Range), "{s}");
        }
        for s in ["1e++1", "1e", "e1", "1e1.0", ".", "+", "", "9e9x"] {
            assert_eq!(parse_float(s), Err(Invalid), "{s}");
        }
    }

    /// A value too large is told from text that is no value.
    #[test]
    fn too_large_is_not_invalid() {
        assert_eq!(parse_integer("-9223372036854775809"), Err(Range));
        assert_eq!(parse_integer("--1"), Err(Invalid));
        assert_eq!(parse_decimal("18446744073709551616"), Err(Range));
        assert_eq!(parse_decimal("18446744073709551616x"), Err(Invalid));
        assert_eq!(
            parse_decimal("0.12345678901234567890"),
            Ok(Decimal::new(false, 0, 1_234_567_890_123_456_789, 19,))
        );
        let year = |s| parse_datetime(s, DateTimeKind::GYear).map(|d| d.year);
        assert_eq!(year("9223372036854775808"), Err(Range));
        assert_eq!(year("-0044"), Ok(-44));
        assert_eq!(year("026"), Err(Invalid));
        let time = |s| parse_datetime(s, DateTimeKind::Time);
        assert_eq!(time("10:00:00.12345678901234567891"), Err(Range));
        assert_eq!(time("10:00:60"), Err(Invalid));
        assert_eq!(time("10:00:00."), Err(Invalid));
        assert_eq!(time("10:00:00+14:01"), Err(Invalid));
        assert_eq!(
            time("10:00:00-14:00").map(|t| t.tz_minutes),
            Ok(Some(-840))
        );
    }

    /// Text from anywhere (an inferred schema tries every value against
    /// every type) never panics a parser: non-ASCII characters at every
    /// position and length.
    #[test]
    fn any_text_is_refused_without_panicking() {
        let pieces = [
            "\u{2764}",
            "é",
            "\u{1F600}",
            "-",
            "+",
            ":",
            "T",
            "Z",
            "1",
            ".",
            "e",
            "=",
        ];
        let kinds = [
            DateTimeKind::GYear,
            DateTimeKind::GYearMonth,
            DateTimeKind::Date,
            DateTimeKind::DateTime,
            DateTimeKind::Time,
            DateTimeKind::GMonth,
            DateTimeKind::GMonthDay,
            DateTimeKind::GDay,
        ];
        let mut seed = 7u32;
        for len in 0..12 {
            for _ in 0..400 {
                let mut t = String::new();
                for _ in 0..len {
                    seed =
                        seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    t.push_str(pieces[(seed >> 16) as usize % pieces.len()]);
                }
                let _ = (
                    parse_bool(&t),
                    parse_int(&t),
                    parse_decimal(&t),
                    parse_float(&t),
                    parse_hex(&t),
                    parse_base64(&t),
                );
                for k in kinds {
                    let _ = parse_datetime(&t, k);
                }
            }
        }
        // The value that found the bug: a heart where a time zone could
        // be.
        assert!(
            parse_datetime(
                "Love great \u{2764}\u{fe0f}",
                DateTimeKind::DateTime
            )
            .is_err()
        );
    }
}
