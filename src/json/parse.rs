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

use alloc::string::String;

use crate::{Error, ErrorKind, Event, EventSink, Name, Result, Value};

use super::{NS, escape_key};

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
    let mut p = Parser { b: json.as_bytes(), i: 0, depth: 0 };
    sink.event(&Event::StartDocument)?;
    p.value(sink)?;
    p.ws();
    if p.i != p.b.len() {
        return Err(err("trailing data after JSON value"));
    }
    sink.event(&Event::EndDocument)
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn ws(&mut self) {
        while self.i < self.b.len()
            && matches!(self.b[self.i], b' ' | b'\t' | b'\r' | b'\n')
        {
            self.i += 1;
        }
    }

    fn peek(&self) -> Result<u8> {
        self.b.get(self.i).copied().ok_or_else(|| err("unexpected end of JSON"))
    }

    fn eat(&mut self, expected: u8) -> Result<()> {
        if self.peek()? == expected {
            self.i += 1;
            Ok(())
        } else {
            Err(err("unexpected character in JSON"))
        }
    }

    fn eat_bytes(&mut self, lit: &[u8]) -> Result<()> {
        if self.b[self.i..].starts_with(lit) {
            self.i += lit.len();
            Ok(())
        } else {
            Err(err("invalid JSON literal"))
        }
    }

    fn value<S: EventSink>(&mut self, sink: &mut S) -> Result<()> {
        self.ws();
        match self.peek()? {
            b'{' => self.object(sink),
            b'[' => self.array(sink),
            b'"' => {
                let s = self.string()?;
                let n = Name::new(NS, "string");
                sink.event(&Event::StartElement(n))?;
                sink.event(&Event::Characters(Value::Str(&s)))?;
                sink.event(&Event::EndElement(n))
            }
            b't' => {
                self.eat_bytes(b"true")?;
                let n = Name::new(NS, "boolean");
                sink.event(&Event::StartElement(n))?;
                sink.event(&Event::Characters(Value::Bool(true)))?;
                sink.event(&Event::EndElement(n))
            }
            b'f' => {
                self.eat_bytes(b"false")?;
                let n = Name::new(NS, "boolean");
                sink.event(&Event::StartElement(n))?;
                sink.event(&Event::Characters(Value::Bool(false)))?;
                sink.event(&Event::EndElement(n))
            }
            b'n' => {
                self.eat_bytes(b"null")?;
                let n = Name::new(NS, "null");
                sink.event(&Event::StartElement(n))?;
                sink.event(&Event::EndElement(n))
            }
            b'-' | b'0'..=b'9' => {
                let num = self.number()?;
                let n = Name::new(NS, "number");
                sink.event(&Event::StartElement(n))?;
                sink.event(&Event::Characters(Value::Str(num)))?;
                sink.event(&Event::EndElement(n))
            }
            _ => Err(err("expected JSON value")),
        }
    }

    fn enter(&mut self) -> Result<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(Error::new(ErrorKind::Limit, "JSON nesting depth exceeded"));
        }
        Ok(())
    }

    fn object<S: EventSink>(&mut self, sink: &mut S) -> Result<()> {
        self.enter()?;
        self.i += 1; // '{'
        let map_name = Name::new(NS, "map");
        sink.event(&Event::StartElement(map_name))?;
        self.ws();
        if self.peek()? == b'}' {
            self.i += 1;
            self.depth -= 1;
            return sink.event(&Event::EndElement(map_name));
        }
        loop {
            self.ws();
            let raw_key = self.string()?;
            let key = escape_key(&raw_key);
            let kn = Name::new(NS, &key);
            self.ws();
            self.eat(b':')?;
            sink.event(&Event::StartElement(kn))?;
            self.value(sink)?;
            sink.event(&Event::EndElement(kn))?;
            self.ws();
            match self.peek()? {
                b',' => self.i += 1,
                b'}' => {
                    self.i += 1;
                    break;
                }
                _ => return Err(err("expected ',' or '}' in JSON object")),
            }
        }
        self.depth -= 1;
        sink.event(&Event::EndElement(map_name))
    }

    fn array<S: EventSink>(&mut self, sink: &mut S) -> Result<()> {
        self.enter()?;
        self.i += 1; // '['
        let arr_name = Name::new(NS, "array");
        sink.event(&Event::StartElement(arr_name))?;
        self.ws();
        if self.peek()? == b']' {
            self.i += 1;
            self.depth -= 1;
            return sink.event(&Event::EndElement(arr_name));
        }
        loop {
            self.value(sink)?;
            self.ws();
            match self.peek()? {
                b',' => self.i += 1,
                b']' => {
                    self.i += 1;
                    break;
                }
                _ => return Err(err("expected ',' or ']' in JSON array")),
            }
        }
        self.depth -= 1;
        sink.event(&Event::EndElement(arr_name))
    }

    fn hex4(&mut self) -> Result<u16> {
        let s = self
            .b
            .get(self.i..self.i + 4)
            .ok_or_else(|| err("truncated \\u escape"))?;
        let mut v = 0u16;
        for &c in s {
            let d = match c {
                b'0'..=b'9' => (c - b'0') as u16,
                b'a'..=b'f' => (c - b'a' + 10) as u16,
                b'A'..=b'F' => (c - b'A' + 10) as u16,
                _ => return Err(err("invalid hex digit in \\u escape")),
            };
            v = (v << 4) | d;
        }
        self.i += 4;
        Ok(v)
    }

    fn string(&mut self) -> Result<String> {
        self.eat(b'"')?;
        let mut out = String::new();
        let mut start = self.i;
        while self.i < self.b.len() {
            let c = self.b[self.i];
            if c == b'"' {
                let s = core::str::from_utf8(&self.b[start..self.i])
                    .map_err(|_| err("invalid UTF-8 in JSON string"))?;
                out.push_str(s);
                self.i += 1;
                return Ok(out);
            }
            if c < 0x20 {
                return Err(err("unescaped control character in JSON string"));
            }
            if c == b'\\' {
                let s = core::str::from_utf8(&self.b[start..self.i])
                    .map_err(|_| err("invalid UTF-8 in JSON string"))?;
                out.push_str(s);
                self.i += 1;
                let esc = self.peek()?;
                self.i += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\x08'),
                    b'f' => out.push('\x0c'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let u = self.hex4()?;
                        if (0xD800..=0xDBFF).contains(&u) {
                            if !self.b[self.i..].starts_with(b"\\u") {
                                return Err(err("lone high surrogate in JSON string"));
                            }
                            self.i += 2;
                            let lo = self.hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&lo) {
                                return Err(err("invalid low surrogate in JSON string"));
                            }
                            let cp = 0x10000
                                + (((u - 0xD800) as u32) << 10)
                                + ((lo - 0xDC00) as u32);
                            out.push(char::from_u32(cp).unwrap());
                        } else if (0xDC00..=0xDFFF).contains(&u) {
                            return Err(err("lone low surrogate in JSON string"));
                        } else {
                            out.push(char::from_u32(u as u32).unwrap());
                        }
                    }
                    _ => return Err(err("invalid escape in JSON string")),
                }
                start = self.i;
            } else {
                self.i += 1;
            }
        }
        Err(err("unterminated JSON string"))
    }

    fn number(&mut self) -> Result<&'a str> {
        let start = self.i;
        if self.b.get(self.i) == Some(&b'-') {
            self.i += 1;
        }
        match self.peek()? {
            b'0' => self.i += 1,
            b'1'..=b'9' => {
                self.i += 1;
                while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
                    self.i += 1;
                }
            }
            _ => return Err(err("invalid JSON number")),
        }
        if self.b.get(self.i) == Some(&b'.') {
            self.i += 1;
            let fstart = self.i;
            while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
                self.i += 1;
            }
            if self.i == fstart {
                return Err(err("invalid JSON number fraction"));
            }
        }
        if matches!(self.b.get(self.i), Some(b'e' | b'E')) {
            self.i += 1;
            if matches!(self.b.get(self.i), Some(b'+' | b'-')) {
                self.i += 1;
            }
            let estart = self.i;
            while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
                self.i += 1;
            }
            if self.i == estart {
                return Err(err("invalid JSON number exponent"));
            }
        }
        core::str::from_utf8(&self.b[start..self.i])
            .map_err(|_| err("invalid UTF-8 in JSON number"))
    }
}
