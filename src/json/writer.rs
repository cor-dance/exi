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

use alloc::borrow::Cow;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;
use core::mem::replace;

use super::parse::is_number;
use super::{NS, unescape_key};
use crate::coding::Sink;
use crate::engine::lexical_string;
use crate::{Error, ErrorKind, Event, EventSink, Float, Result, Value};

/// What an open element is.
#[derive(Copy, Clone)]
enum Open {
    Map,
    /// A key of a map: holds one value.
    Key,
    Array,
    /// `j:other`: holds one typed value.
    Other,
    /// `j:string`, empty when it has no CH.
    String,
    /// A value in `j:other` that JSON writes as a string.
    Text,
    Number,
    Boolean,
    Null,
}

fn misplaced(detail: &'static str) -> Error {
    Error::new(ErrorKind::Grammar, detail)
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
    /// Open elements, and whether each has content yet.
    stack: Vec<(Open, bool)>,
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
        JsonWriter { sink, stack: Vec::new(), wrote_root: false }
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

    fn start(&mut self, local: &str) -> Result<()> {
        let (parent, filled) = match self.stack.last_mut() {
            Some((open, filled)) => (Some(*open), replace(filled, true)),
            None => (None, replace(&mut self.wrote_root, true)),
        };
        if filled && matches!(parent, Some(Open::Map | Open::Array)) {
            self.sink.write(b",")?;
        }
        let open = match (parent, filled) {
            (Some(Open::Map), _) => {
                self.string(&unescape_key(local)?)?;
                self.sink.write(b":")?;
                Open::Key
            }
            (Some(Open::Other), false) => match local {
                "base64Binary" | "dateTime" | "time" | "date" => Open::Text,
                "integer" | "decimal" => Open::Number,
                _ => return Err(misplaced("unknown element inside j:other")),
            },
            (Some(Open::Array), _) | (None | Some(Open::Key), false) => {
                match local {
                    "map" => {
                        self.sink.write(b"{")?;
                        Open::Map
                    }
                    "array" => {
                        self.sink.write(b"[")?;
                        Open::Array
                    }
                    "string" => Open::String,
                    "number" => Open::Number,
                    "boolean" => Open::Boolean,
                    "null" => {
                        self.sink.write(b"null")?;
                        Open::Null
                    }
                    "other" => Open::Other,
                    _ => return Err(misplaced("unexpected EXI4JSON element")),
                }
            }
            _ => return Err(misplaced("unexpected value in EXI4JSON stream")),
        };
        self.stack.push((open, false));
        Ok(())
    }

    fn end(&mut self) -> Result<()> {
        match self.stack.pop() {
            Some((Open::Map, _)) => self.sink.write(b"}"),
            Some((Open::Array, _)) => self.sink.write(b"]"),
            Some((Open::String, false)) => self.sink.write(b"\"\""),
            Some((Open::Null, _) | (_, true)) => Ok(()),
            Some((_, false)) => {
                Err(misplaced("missing value in EXI4JSON element"))
            }
            None => Err(misplaced("unmatched EndElement")),
        }
    }

    fn characters(&mut self, v: &Value<'_>) -> Result<()> {
        let open = match self.stack.last_mut() {
            Some((
                open @ (Open::String
                | Open::Text
                | Open::Number
                | Open::Boolean),
                filled @ false,
            )) => {
                *filled = true;
                *open
            }
            _ => {
                return Err(misplaced(
                    "unexpected characters in EXI4JSON stream",
                ));
            }
        };
        let text = match v.as_str() {
            Some(s) => Cow::Borrowed(s),
            None => Cow::Owned(lexical_string(v)?),
        };
        match open {
            Open::Number => self.number(v, &text),
            Open::Boolean if matches!(&*text, "true" | "false") => {
                self.sink.write(text.as_bytes())
            }
            Open::Boolean => Err(Error::new(
                ErrorKind::Value,
                "invalid EXI4JSON boolean value",
            )),
            _ => self.string(&text),
        }
    }

    fn string(&mut self, s: &str) -> Result<()> {
        let mut out = String::with_capacity(s.len() + 2);
        out.push('"');
        for c in s.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\x08' => out.push_str("\\b"),
                '\x0c' => out.push_str("\\f"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if c < ' ' => {
                    let _ = write!(out, "\\u{:04x}", c as u32);
                }
                c => out.push(c),
            }
        }
        out.push('"');
        self.sink.write(out.as_bytes())
    }

    /// Writes `v`, whose text is `text`.
    fn number(&mut self, v: &Value<'_>, text: &str) -> Result<()> {
        if let Value::Float(f) = v {
            if f.is_finite() {
                return self.sink.write(float_text(*f).as_bytes());
            }
        }
        // Text can hold anything (`Preserve.lexicalValues`).
        if !is_number(text) {
            return Err(Error::new(
                ErrorKind::Value,
                "a value that is not a JSON number",
            ));
        }
        self.sink.write(text.as_bytes())
    }
}

/// Every digit of a finite `f`. As in JavaScript, only a number with
/// more than 21 digits before the point, or 6 zeros after it, has an
/// exponent.
fn float_text(f: Float) -> String {
    if f.mantissa == 0 {
        return "0".into();
    }
    let sign = if f.mantissa < 0 { "-" } else { "" };
    let all = format!("{}", f.mantissa.unsigned_abs());
    let digits = all.trim_end_matches('0');
    let exponent = i32::from(f.exponent) + (all.len() - digits.len()) as i32;
    // How many digits are before the decimal point.
    let point = digits.len() as i32 + exponent;
    if exponent >= 0 && point <= 21 {
        format!("{sign}{digits}{:0<1$}", "", exponent as usize)
    } else if exponent < 0 && point > 0 {
        let (whole, fraction) = digits.split_at(point as usize);
        format!("{sign}{whole}.{fraction}")
    } else if exponent < 0 && point > -6 {
        format!("{sign}0.{:0<1$}{digits}", "", -point as usize)
    } else {
        let (first, rest) = digits.split_at(1);
        let dot = if rest.is_empty() { "" } else { "." };
        format!("{sign}{first}{dot}{rest}e{}", point - 1)
    }
}

impl<S: Sink> EventSink for JsonWriter<S> {
    fn event(&mut self, ev: &Event<'_>) -> Result<()> {
        match ev {
            Event::StartDocument => Ok(()),
            Event::EndDocument if self.wrote_root && self.stack.is_empty() => {
                Ok(())
            }
            Event::EndDocument => {
                Err(misplaced("incomplete EXI4JSON document"))
            }
            Event::StartElement(name) if name.uri() == NS => {
                self.start(name.local_name())
            }
            Event::StartElement(_) => {
                Err(misplaced("element is not in the EXI4JSON namespace"))
            }
            Event::EndElement(_) => self.end(),
            Event::Characters(v) => self.characters(v),
            // EXI Profile §3.1 / Appendix F.2: inserted, not JSON.
            #[cfg(feature = "profile")]
            Event::Attribute(name, Value::QName(q))
                if name.is(crate::name::XSI_NS, "type")
                    && q.is(crate::name::XSD_NS, "anyType") =>
            {
                Ok(())
            }
            _ => Err(misplaced("unsupported event in EXI4JSON stream")),
        }
    }
}
