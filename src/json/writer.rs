// src/json/writer.rs
//
// EXI4JSON event sink writing RFC 8259 JSON text
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use alloc::string::String;
use alloc::vec::Vec;

use crate::coding::Sink;
use crate::{Error, ErrorKind, Event, EventSink, Result, Value};

use super::{NS, unescape_key};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum PrimKind {
    String,
    Number,
    Boolean,
    Null,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum OtherKind {
    AsString,
    AsNumber,
}

enum State {
    Map { first: bool },
    Key { has_value: bool },
    Array { first: bool },
    Prim { kind: PrimKind, has_value: bool },
    Other,
    OtherVal { kind: OtherKind, has_value: bool },
}

/// An [`EventSink`] that writes EXI4JSON events as RFC 8259 JSON text.
///
/// ```
/// use exi::json::{encode_json, JsonWriter};
/// let mut w = JsonWriter::new(Vec::new());
/// encode_json(r#"{"a":[1,true,null]}"#, &mut w)?;
/// assert_eq!(String::from_utf8(w.into_sink()).unwrap(), r#"{"a":[1,true,null]}"#);
/// # Ok::<(), exi::Error>(())
/// ```
pub struct JsonWriter<S: Sink> {
    sink: S,
    stack: Vec<State>,
    started: bool,
    wrote_root: bool,
}

impl<S: Sink> JsonWriter<S> {
    /// Creates a writer sending UTF-8 JSON bytes to `sink`.
    ///
    /// ```
    /// use exi::json::JsonWriter;
    /// let w = JsonWriter::new(Vec::new());
    /// assert!(w.into_sink().is_empty());
    /// ```
    pub fn new(sink: S) -> Self {
        JsonWriter { sink, stack: Vec::new(), started: false, wrote_root: false }
    }

    /// Consumes the writer and returns the underlying sink.
    ///
    /// ```
    /// use exi::json::{encode_json, JsonWriter};
    /// let mut w = JsonWriter::new(Vec::new());
    /// encode_json("42", &mut w)?;
    /// assert_eq!(w.into_sink(), b"42");
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn into_sink(self) -> S {
        self.sink
    }

    fn sep(&mut self) -> Result<()> {
        match self.stack.last_mut() {
            Some(State::Array { first }) => {
                if !*first {
                    self.sink.write(b",")?;
                }
                *first = false;
            }
            Some(State::Key { has_value }) => {
                if *has_value {
                    return Err(Error::new(
                        ErrorKind::Grammar,
                        "multiple values under one EXI4JSON key",
                    ));
                }
                *has_value = true;
            }
            None => {
                if self.wrote_root {
                    return Err(Error::new(
                        ErrorKind::Grammar,
                        "multiple root values in EXI4JSON stream",
                    ));
                }
                self.wrote_root = true;
            }
            _ => {
                return Err(Error::new(
                    ErrorKind::Grammar,
                    "unexpected value element in EXI4JSON stream",
                ));
            }
        }
        Ok(())
    }

    fn write_json_str(&mut self, s: &str) -> Result<()> {
        self.sink.write(b"\"")?;
        let mut out = String::new();
        for c in s.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\x08' => out.push_str("\\b"),
                '\x0c' => out.push_str("\\f"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 => {
                    use core::fmt::Write;
                    let _ = write!(out, "\\u{:04x}", c as u32);
                }
                c => out.push(c),
            }
        }
        self.sink.write(out.as_bytes())?;
        self.sink.write(b"\"")
    }

    fn write_number_val(&mut self, v: &Value<'_>) -> Result<()> {
        match v {
            Value::Float(f) => {
                if f.is_nan() || f.is_infinite() {
                    return Err(Error::new(
                        ErrorKind::Value,
                        "non-finite float is not valid JSON",
                    ));
                }
                let mut buf = [0u8; 64];
                let s = v.write_lexical(&mut buf)?;
                // Write compact integer form when it fits cleanly (e.g. 123.0 -> 123).
                if let Ok(d) = s.parse::<f64>() {
                    if d.is_finite() {
                        if d == 0.0 {
                            return self.sink.write(if d.is_sign_negative() {
                                b"-0"
                            } else {
                                b"0"
                            });
                        }
                        let mut tmp = String::new();
                        use core::fmt::Write;
                        let _ = write!(tmp, "{d}");
                        return self.sink.write(tmp.as_bytes());
                    }
                }
                self.sink.write(s.as_bytes())
            }
            Value::Int(i) => {
                let mut tmp = String::new();
                use core::fmt::Write;
                let _ = write!(tmp, "{i}");
                self.sink.write(tmp.as_bytes())
            }
            Value::Str(s) | Value::BigInt(s) | Value::BigDecimal(s) => {
                self.sink.write(s.as_bytes())
            }
            _ => {
                let mut buf = [0u8; 128];
                let s = v.write_lexical(&mut buf)?;
                self.sink.write(s.as_bytes())
            }
        }
    }
}

impl<S: Sink> EventSink for JsonWriter<S> {
    fn event(&mut self, ev: &Event<'_>) -> Result<()> {
        match ev {
            Event::StartDocument => {
                self.started = true;
                Ok(())
            }
            Event::EndDocument => {
                if !self.wrote_root || !self.stack.is_empty() {
                    return Err(Error::new(
                        ErrorKind::Grammar,
                        "incomplete EXI4JSON document",
                    ));
                }
                Ok(())
            }
            Event::StartElement(name) => {
                if name.uri() != NS {
                    return Err(Error::new(
                        ErrorKind::Grammar,
                        "element is not in the EXI4JSON namespace",
                    ));
                }
                match self.stack.last_mut() {
                    Some(State::Map { first }) => {
                        if !*first {
                            self.sink.write(b",")?;
                        }
                        *first = false;
                        let key = unescape_key(name.local_name())?;
                        self.write_json_str(&key)?;
                        self.sink.write(b":")?;
                        self.stack.push(State::Key { has_value: false });
                        Ok(())
                    }
                    Some(State::Other) => {
                        let kind = match name.local_name() {
                            "base64Binary" | "dateTime" | "time" | "date" => {
                                OtherKind::AsString
                            }
                            "integer" | "decimal" => OtherKind::AsNumber,
                            _ => {
                                return Err(Error::new(
                                    ErrorKind::Grammar,
                                    "unknown element inside j:other",
                                ));
                            }
                        };
                        self.stack.push(State::OtherVal { kind, has_value: false });
                        Ok(())
                    }
                    _ => {
                        self.sep()?;
                        match name.local_name() {
                            "map" => {
                                self.sink.write(b"{")?;
                                self.stack.push(State::Map { first: true });
                            }
                            "array" => {
                                self.sink.write(b"[")?;
                                self.stack.push(State::Array { first: true });
                            }
                            "string" => self.stack.push(State::Prim {
                                kind: PrimKind::String,
                                has_value: false,
                            }),
                            "number" => self.stack.push(State::Prim {
                                kind: PrimKind::Number,
                                has_value: false,
                            }),
                            "boolean" => self.stack.push(State::Prim {
                                kind: PrimKind::Boolean,
                                has_value: false,
                            }),
                            "null" => {
                                self.sink.write(b"null")?;
                                self.stack.push(State::Prim {
                                    kind: PrimKind::Null,
                                    has_value: true,
                                });
                            }
                            "other" => self.stack.push(State::Other),
                            _ => {
                                return Err(Error::new(
                                    ErrorKind::Grammar,
                                    "unexpected EXI4JSON element",
                                ));
                            }
                        }
                        Ok(())
                    }
                }
            }
            Event::EndElement(_) => {
                let state = self.stack.pop().ok_or_else(|| {
                    Error::new(ErrorKind::Grammar, "unmatched EndElement")
                })?;
                match state {
                    State::Map { .. } => self.sink.write(b"}"),
                    State::Array { .. } => self.sink.write(b"]"),
                    State::Prim { kind: PrimKind::String, has_value: false } => {
                        self.sink.write(b"\"\"")
                    }
                    State::Prim { has_value: false, .. } => Err(Error::new(
                        ErrorKind::Grammar,
                        "missing value in EXI4JSON element",
                    )),
                    State::Key { has_value: false } => Err(Error::new(
                        ErrorKind::Grammar,
                        "missing value for EXI4JSON map key",
                    )),
                    State::OtherVal { has_value: false, .. } => Err(Error::new(
                        ErrorKind::Grammar,
                        "missing value in j:other element",
                    )),
                    _ => Ok(()),
                }
            }
            Event::Characters(v) => match self.stack.last_mut() {
                Some(State::Prim { kind, has_value }) => {
                    if *has_value {
                        return Err(Error::new(
                            ErrorKind::Grammar,
                            "multiple CH events in EXI4JSON primitive",
                        ));
                    }
                    *has_value = true;
                    match kind {
                        PrimKind::String => {
                            if let Value::Str(s) = v {
                                self.write_json_str(s)
                            } else {
                                let mut buf = [0u8; 256];
                                let s = v.write_lexical(&mut buf)?;
                                self.write_json_str(s)
                            }
                        }
                        PrimKind::Number => self.write_number_val(v),
                        PrimKind::Boolean => match v {
                            Value::Bool(b) => self
                                .sink
                                .write(if *b { b"true" } else { b"false" }),
                            Value::Str("true") => self.sink.write(b"true"),
                            Value::Str("false") => self.sink.write(b"false"),
                            _ => Err(Error::new(
                                ErrorKind::Value,
                                "invalid EXI4JSON boolean value",
                            )),
                        },
                        PrimKind::Null => Err(Error::new(
                            ErrorKind::Grammar,
                            "unexpected content in j:null",
                        )),
                    }
                }
                Some(State::OtherVal { kind, has_value }) => {
                    if *has_value {
                        return Err(Error::new(
                            ErrorKind::Grammar,
                            "multiple CH events in j:other element",
                        ));
                    }
                    *has_value = true;
                    match kind {
                        OtherKind::AsString => {
                            let mut tmp;
                            let s = match v {
                                Value::Str(s) => *s,
                                Value::Binary(data, crate::BinaryKind::Base64) => {
                                    // Encode arbitrary-length base64 directly without fixed buffer limit
                                    tmp = String::with_capacity((data.len() + 2) / 3 * 4);
                                    const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
                                    for chunk in data.chunks(3) {
                                        let b0 = chunk[0] as u32;
                                        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
                                        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
                                        let n = (b0 << 16) | (b1 << 8) | b2;
                                        tmp.push(B64[((n >> 18) & 63) as usize] as char);
                                        tmp.push(B64[((n >> 12) & 63) as usize] as char);
                                        tmp.push(if chunk.len() > 1 { B64[((n >> 6) & 63) as usize] as char } else { '=' });
                                        tmp.push(if chunk.len() > 2 { B64[(n & 63) as usize] as char } else { '=' });
                                    }
                                    &tmp
                                }
                                _ => {
                                    let mut buf = [0u8; 256];
                                    let s = v.write_lexical(&mut buf)?;
                                    tmp = String::from(s);
                                    &tmp
                                }
                            };
                            self.write_json_str(s)
                        }
                        OtherKind::AsNumber => self.write_number_val(v),
                    }
                }
                _ => Err(Error::new(
                    ErrorKind::Grammar,
                    "unexpected characters in EXI4JSON stream",
                )),
            },
            #[cfg(feature = "profile")]
            Event::Attribute(name, Value::QName(q))
                if name.is("http://www.w3.org/2001/XMLSchema-instance", "type")
                    && q.is("http://www.w3.org/2001/XMLSchema", "anyType") =>
            {
                // EXI Profile §3.1 / Appendix F.2: strip synthetic xsi:type="xsd:anyType".
                Ok(())
            }
            _ => Err(Error::new(
                ErrorKind::Grammar,
                "unsupported event in EXI4JSON stream",
            )),
        }
    }
}
