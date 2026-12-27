// src/json/parse.rs
//
// Minimal RFC 8259 JSON parser emitting EXI4JSON events
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use alloc::borrow::Cow;
use alloc::string::String;

use super::{NS, escape_key};
use crate::lexical::parse_float;
use crate::{Error, ErrorKind, Event, EventSink, Name, Result, Value};

const MAX_DEPTH: usize = 256;

fn err(detail: &'static str) -> Error {
    Error::new(ErrorKind::Value, detail)
}

/// Parses RFC 8259 JSON text and emits EXI4JSON events to `sink`.
///
/// ```
/// use exi::json::encode_json;
/// use exi::OwnedEvent;
/// let mut events = Vec::<OwnedEvent>::new();
/// encode_json(r#"{"n":1}"#, &mut events)?;
/// assert_eq!(events.first(), Some(&OwnedEvent::StartDocument));
/// assert_eq!(events.last(), Some(&OwnedEvent::EndDocument));
/// # Ok::<(), exi::Error>(())
/// ```
pub fn encode_json<S: EventSink>(json: &str, sink: &mut S) -> Result<()> {
    let mut p = Parser { s: json, i: 0, depth: 0 };
    sink.event(&Event::StartDocument)?;
    p.value(sink)?;
    p.ws();
    if p.i != json.len() {
        return Err(err("trailing data after JSON value"));
    }
    sink.event(&Event::EndDocument)
}

/// Whether `s` is a JSON number and nothing else.
pub(super) fn is_number(s: &str) -> bool {
    let mut p = Parser { s, i: 0, depth: 0 };
    p.number().is_ok() && p.i == s.len()
}

/// The most digits of an Integer, or on one side of a Decimal's point,
/// that a reader takes: 64 octets of 7 bits (`max_integer_octets`).
const MAX_DIGITS: usize = 134;

/// The type in `j:other` (§3.4) for a number with more digits than the
/// 64-bit mantissa of an EXI Float holds. One with an exponent has
/// none: Integer and Decimal write every digit.
fn exact_type(number: &str) -> Option<&'static str> {
    // 18 digits always fit.
    let long = number.len() > 18
        && !number.contains(['e', 'E'])
        && parse_float(number).is_err();
    long.then(|| if number.contains('.') { "decimal" } else { "integer" })
}

fn element<S: EventSink>(
    sink: &mut S,
    local: &str,
    content: impl FnOnce(&mut S) -> Result<()>,
) -> Result<()> {
    let name = Name::new(NS, local);
    sink.event(&Event::StartElement(name))?;
    content(sink)?;
    sink.event(&Event::EndElement(name))
}

fn leaf<S: EventSink>(sink: &mut S, local: &str, v: Value<'_>) -> Result<()> {
    element(sink, local, |sink| sink.event(&Event::Characters(v)))
}

struct Parser<'a> {
    s: &'a str,
    i: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u8> {
        self.s.as_bytes().get(self.i).copied()
    }

    /// Takes the next byte when it is one of `set`.
    fn take(&mut self, set: &[u8]) -> bool {
        let found = self.peek().is_some_and(|b| set.contains(&b));
        self.i += found as usize;
        found
    }

    fn ws(&mut self) {
        while self.take(b" \t\r\n") {}
    }

    fn literal(&mut self, lit: &str) -> Result<()> {
        if !self.s[self.i..].starts_with(lit) {
            return Err(err("invalid JSON literal"));
        }
        self.i += lit.len();
        Ok(())
    }

    fn value<S: EventSink>(&mut self, sink: &mut S) -> Result<()> {
        self.ws();
        match self.peek() {
            Some(b'{') => self.items(sink, "map", b'}', Self::member),
            Some(b'[') => self.items(sink, "array", b']', Self::value),
            Some(b'"') => leaf(sink, "string", Value::Str(&self.string()?)),
            Some(b't') => {
                self.literal("true")?;
                leaf(sink, "boolean", Value::Bool(true))
            }
            Some(b'f') => {
                self.literal("false")?;
                leaf(sink, "boolean", Value::Bool(false))
            }
            Some(b'n') => {
                self.literal("null")?;
                element(sink, "null", |_| Ok(()))
            }
            Some(b'-' | b'0'..=b'9') => {
                let text = self.number()?;
                let Some(ty) = exact_type(text) else {
                    return leaf(sink, "number", Value::Str(text));
                };
                let mut parts = text.trim_start_matches('-').split('.');
                if parts.any(|digits| digits.len() > MAX_DIGITS) {
                    return Err(Error::new(
                        ErrorKind::Limit,
                        "JSON number too long",
                    ));
                }
                element(sink, "other", |sink| leaf(sink, ty, Value::Str(text)))
            }
            Some(_) => Err(err("expected JSON value")),
            None => Err(err("unexpected end of JSON")),
        }
    }

    /// The items of an object or array, from its opening bracket.
    fn items<S: EventSink>(
        &mut self,
        sink: &mut S,
        local: &str,
        close: u8,
        item: fn(&mut Self, &mut S) -> Result<()>,
    ) -> Result<()> {
        if self.depth == MAX_DEPTH {
            return Err(Error::new(
                ErrorKind::Limit,
                "JSON nesting depth exceeded",
            ));
        }
        self.depth += 1;
        self.i += 1;
        element(sink, local, |sink| {
            self.ws();
            if self.take(&[close]) {
                return Ok(());
            }
            loop {
                item(self, sink)?;
                self.ws();
                if self.take(&[close]) {
                    return Ok(());
                }
                if !self.take(b",") {
                    return Err(err(
                        "expected ',' or the end of a JSON object or array",
                    ));
                }
            }
        })?;
        self.depth -= 1;
        Ok(())
    }

    fn member<S: EventSink>(&mut self, sink: &mut S) -> Result<()> {
        self.ws();
        let key = self.string()?;
        self.ws();
        if !self.take(b":") {
            return Err(err("expected ':' after a JSON key"));
        }
        element(sink, &escape_key(&key), |sink| self.value(sink))
    }

    fn string(&mut self) -> Result<Cow<'a, str>> {
        if !self.take(b"\"") {
            return Err(err("expected a JSON string"));
        }
        let mut out = String::new();
        let mut start = self.i;
        loop {
            let Some(b) = self.peek() else {
                return Err(err("unterminated JSON string"));
            };
            let run = &self.s[start..];
            self.i += 1;
            match b {
                b'"' => {
                    let run = &run[..self.i - 1 - start];
                    if out.is_empty() {
                        return Ok(Cow::Borrowed(run));
                    }
                    out.push_str(run);
                    return Ok(Cow::Owned(out));
                }
                b'\\' => {
                    out.push_str(&run[..self.i - 1 - start]);
                    out.push(self.escape()?);
                    start = self.i;
                }
                0..0x20 => {
                    return Err(err(
                        "unescaped control character in JSON string",
                    ));
                }
                _ => {}
            }
        }
    }

    /// The character of an escape, after its backslash.
    fn escape(&mut self) -> Result<char> {
        let b = self.peek().ok_or_else(|| err("unterminated JSON string"))?;
        self.i += 1;
        Ok(match b {
            b'"' | b'\\' | b'/' => b as char,
            b'b' => '\x08',
            b'f' => '\x0c',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => {
                let first = self.hex4()?;
                let mut units = [first, 0];
                if (0xD800..0xDC00).contains(&first)
                    && self.s.as_bytes()[self.i..].starts_with(b"\\u")
                {
                    self.i += 2;
                    units[1] = self.hex4()?;
                }
                match char::decode_utf16(units).next() {
                    Some(Ok(c)) => c,
                    _ => return Err(err("lone surrogate in JSON string")),
                }
            }
            _ => return Err(err("invalid escape in JSON string")),
        })
    }

    fn hex4(&mut self) -> Result<u16> {
        let mut unit = 0;
        for _ in 0..4 {
            let digit = self.peek().and_then(|b| (b as char).to_digit(16));
            let digit =
                digit.ok_or_else(|| err("invalid hex digit in \\u escape"))?;
            unit = unit << 4 | digit as u16;
            self.i += 1;
        }
        Ok(unit)
    }

    fn number(&mut self) -> Result<&'a str> {
        let start = self.i;
        self.take(b"-");
        if !self.take(b"0") {
            self.digits()?;
        }
        if self.take(b".") {
            self.digits()?;
        }
        if self.take(b"eE") {
            self.take(b"+-");
            self.digits()?;
        }
        Ok(&self.s[start..self.i])
    }

    /// One or more digits.
    fn digits(&mut self) -> Result<()> {
        let start = self.i;
        while self.take(b"0123456789") {}
        if self.i == start {
            return Err(err("invalid JSON number"));
        }
        Ok(())
    }
}
