// src/value/write.rs
//
// Lexical forms of values
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use super::{BinaryKind, DateTime, DateTimeKind, Float, Value};
use crate::{Error, ErrorKind, Result};

pub(super) struct Cursor<'b> {
    pub(super) buf: &'b mut [u8],
    pub(super) len: usize,
}

impl Cursor<'_> {
    fn put(&mut self, s: &str) -> Result<()> {
        let end = self.len + s.len();
        if end > self.buf.len() {
            return Err(Error::new(
                ErrorKind::BufferFull,
                "lexical form longer than the buffer",
            ));
        }
        self.buf[self.len..end].copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
    fn put_fmt(&mut self, args: core::fmt::Arguments<'_>) -> Result<()> {
        use core::fmt::Write;
        let mut tmp = alloc::string::String::new();
        let _ = tmp.write_fmt(args);
        self.put(&tmp)
    }
}

fn bad(detail: &'static str) -> Error {
    Error::new(ErrorKind::Value, detail)
}

fn pow10(d: u8) -> Option<u64> {
    10u64.checked_pow(d as u32)
}

/// The fraction `v / 10^digits` as digits without trailing zeros (""
/// for zero).
fn fraction_digits(v: u64, digits: u8) -> alloc::string::String {
    let mut s = alloc::format!("{:0width$}", v, width = digits as usize);
    while s.ends_with('0') {
        s.pop();
    }
    s
}

const B64: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(super) fn write_value(v: &Value<'_>, c: &mut Cursor<'_>) -> Result<()> {
    match *v {
        Value::Str(s) | Value::BigInt(s) | Value::BigDecimal(s) => c.put(s),
        Value::Enum { text, .. } => c.put(text),
        Value::Bool(b) => c.put(if b { "true" } else { "false" }),
        Value::BoolDigit(b) => c.put(if b { "1" } else { "0" }),
        Value::Int(i) => c.put_fmt(format_args!("{i}")),
        Value::Decimal(d) => {
            if d.fraction_digits > 19
                || pow10(d.fraction_digits).is_some_and(|p| d.fraction >= p)
            {
                return Err(bad(
                    "decimal fraction has more digits than fraction_digits",
                ));
            }
            let mut f = fraction_digits(d.fraction, d.fraction_digits);
            if f.is_empty() {
                f.push('0');
            }
            let sign = if d.negative && (d.integral != 0 || d.fraction != 0) {
                "-"
            } else {
                ""
            };
            c.put_fmt(format_args!("{sign}{}.{f}", d.integral))
        }
        Value::Float(f) => {
            if f.is_nan() {
                return c.put("NaN");
            }
            if f.is_infinite() {
                return c.put(if f.mantissa > 0 { "INF" } else { "-INF" });
            }
            if !(Float::MIN_EXPONENT..=Float::MAX_EXPONENT)
                .contains(&f.exponent)
            {
                return Err(bad("float exponent out of range"));
            }
            if f.mantissa == 0 {
                return c.put("0.0E0");
            }
            let mut digits = alloc::format!("{}", f.mantissa.unsigned_abs());
            let mut exp = f.exponent as i64;
            while digits.ends_with('0') {
                digits.pop();
                exp += 1;
            }
            let e = exp + digits.len() as i64 - 1;
            let (first, rest) = digits.split_at(1);
            let rest = if rest.is_empty() { "0" } else { rest };
            let sign = if f.mantissa < 0 { "-" } else { "" };
            c.put_fmt(format_args!("{sign}{first}.{rest}E{e}"))
        }
        Value::Binary(data, BinaryKind::Hex) => {
            for b in data {
                c.put_fmt(format_args!("{b:02X}"))?;
            }
            Ok(())
        }
        Value::Binary(data, BinaryKind::Base64) => {
            for chunk in data.chunks(3) {
                let n = (chunk[0] as u32) << 16
                    | (*chunk.get(1).unwrap_or(&0) as u32) << 8
                    | *chunk.get(2).unwrap_or(&0) as u32;
                let mut out = [b'='; 4];
                for (i, o) in out.iter_mut().enumerate().take(chunk.len() + 1)
                {
                    *o = B64[((n >> (18 - 6 * i)) & 63) as usize];
                }
                c.put(core::str::from_utf8(&out).expect("ASCII"))?;
            }
            Ok(())
        }
        Value::DateTime(d) => write_datetime(&d, c),
        Value::QName(n) => match n.prefix() {
            Some(p) if !p.is_empty() => {
                c.put_fmt(format_args!("{p}:{}", n.local_name()))
            }
            _ => c.put(n.local_name()),
        },
        Value::List(items) => {
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    c.put(" ")?;
                }
                write_value(&item, c)?;
            }
            Ok(())
        }
    }
}

fn write_datetime(d: &DateTime, c: &mut Cursor<'_>) -> Result<()> {
    use DateTimeKind::*;
    let (year, month, day, time) = match d.kind {
        GYear => (true, false, false, false),
        GYearMonth => (true, true, false, false),
        Date => (true, true, true, false),
        DateTime => (true, true, true, true),
        GMonth => (false, true, false, false),
        GMonthDay => (false, true, true, false),
        GDay => (false, false, true, false),
        Time => (false, false, false, true),
    };
    let out_of_range = (month && !(1..=12).contains(&d.month))
        || (day && !(1..=31).contains(&d.day))
        || (time && (d.hour > 24 || d.minute > 59 || d.second > 59))
        || d.tz_minutes.is_some_and(|tz| !(-840..=840).contains(&tz))
        || d.fraction.is_some_and(|(v, n)| {
            n == 0 || n > 19 || pow10(n).is_some_and(|p| v >= p)
        });
    if out_of_range {
        return Err(bad("date-time field out of range"));
    }
    if year {
        let sign = if d.year < 0 { "-" } else { "" };
        c.put_fmt(format_args!("{sign}{:04}", d.year.unsigned_abs()))?;
    }
    match d.kind {
        GYearMonth => c.put_fmt(format_args!("-{:02}", d.month))?,
        Date | DateTime => {
            c.put_fmt(format_args!("-{:02}-{:02}", d.month, d.day))?
        }
        GMonth => c.put_fmt(format_args!("--{:02}", d.month))?,
        GMonthDay => {
            c.put_fmt(format_args!("--{:02}-{:02}", d.month, d.day))?
        }
        GDay => c.put_fmt(format_args!("---{:02}", d.day))?,
        _ => {}
    }
    if time {
        if d.kind == DateTime {
            c.put("T")?;
        }
        c.put_fmt(format_args!(
            "{:02}:{:02}:{:02}",
            d.hour, d.minute, d.second
        ))?;
        if let Some((v, n)) = d.fraction {
            let f = fraction_digits(v, n);
            if !f.is_empty() {
                c.put_fmt(format_args!(".{f}"))?;
            }
        }
    }
    match d.tz_minutes {
        None => Ok(()),
        Some(0) => c.put("Z"),
        Some(tz) => {
            let sign = if tz < 0 { '-' } else { '+' };
            let a = tz.unsigned_abs();
            c.put_fmt(format_args!("{sign}{:02}:{:02}", a / 60, a % 60))
        }
    }
}
