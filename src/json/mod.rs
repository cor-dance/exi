// src/json/mod.rs
//
// W3C EXI for JSON (EXI4JSON, feature `json`)
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! W3C [EXI for JSON (EXI4JSON)](https://www.w3.org/TR/exi-for-json/)
//! (Working Group Note, 26 July 2018), `no_std + alloc` with no extra
//! dependencies.
//!
//! | JSON | EXI4JSON events (`j` = [`NS`]) |
//! |---|---|
//! | object | `SE(j:map)` (`SE(j:<key>)` value `EE`)* `EE` |
//! | array | `SE(j:array)` value* `EE` |
//! | string | `SE(j:string) CH(s) EE` (decoder also accepts `j:other/base64Binary`, `dateTime`, `time`, `date`) |
//! | number | `SE(j:number) CH(n) EE` (decoder also accepts `j:other/integer`, `decimal`) |
//! | `true` / `false` | `SE(j:boolean) CH(b) EE` |
//! | `null` | `SE(j:null) EE` |
//!
//! Key names that are empty, match one of the 7 reserved global element
//! names (`map`, `array`, `string`, `number`, `boolean`, `null`,
//! `other`), contain `_`, or are not valid XML NCNames are escaped per
//! §3.1.1 ([`escape_key`] / [`unescape_key`]).
//!
//! ```
//! use exi::json::{from_exi_with, to_exi_with, SCHEMA_ID};
//! use exi::{Coding, Header, Options, SchemaId};
//!
//! let opts = Options::builder()
//!     .coding(Coding::ByteAligned)
//!     .strict(true)
//!     .schema_id(SchemaId::Id(SCHEMA_ID.into()))
//!     .build()?;
//! let json = r#"{"a number":1,"items":["x",true,null]}"#;
//! let exi = to_exi_with(json, opts.clone(), Header::Bare { cookie: false })?;
//! assert_eq!(from_exi_with(&exi, Some(opts))?, json);
//! # Ok::<(), exi::Error>(())
//! ```

mod grammar;
mod parse;
mod writer;

pub use parse::encode_json;
pub use writer::JsonWriter;

use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;

use crate::chars::{is_name_char, is_name_start};
use crate::grammar::GrammarSet;
use crate::strings::{GlobalConfig, GlobalStrings};
use crate::{
    Error, ErrorKind, Header, Limits, Options, Reader, ReaderConfig, Result,
    SchemaId, Writer, WriterConfig, transcode,
};

/// The EXI4JSON namespace URI (§3).
pub const NS: &str = "http://www.w3.org/2015/EXI/json";

/// The EXI4JSON `schemaId` option value (§2, Table 2-1).
pub const SCHEMA_ID: &str = "exi4json";

const RESERVED: &[&str] =
    &["map", "array", "string", "number", "boolean", "null", "other"];

/// Builds the EXI4JSON schema-informed [`GrammarSet`] (Appendix B).
///
/// ```
/// assert!(exi::json::grammars().is_schema_informed());
/// ```
pub fn grammars() -> GrammarSet {
    grammar::build()
}

/// The default EXI4JSON [`Options`] (§2, Table 2-1): `strict = true`,
/// `schemaId = "exi4json"`, and the crate's default coding (`BitPacked`).
///
/// ```
/// use exi::json::{options, SCHEMA_ID};
/// use exi::SchemaId;
/// let o = options();
/// assert!(o.strict());
/// assert_eq!(o.schema_id(), &SchemaId::Id(SCHEMA_ID.into()));
/// ```
pub fn options() -> Options {
    Options::builder()
        .strict(true)
        .schema_id(SchemaId::Id(SCHEMA_ID.into()))
        .build()
        .expect("EXI4JSON options are valid")
}

/// Escapes a JSON object key name as an XML NCName per EXI4JSON §3.1.1.
///
/// Reserved element names (`map`, `array`, `string`, `number`, `boolean`,
/// `null`, `other`) and the empty string are prefixed with `_.`.
/// `_` and characters not valid in an XML NCName become `_{decimal}.`.
///
/// ```
/// use exi::json::escape_key;
/// assert_eq!(escape_key("map"), "_.map");
/// assert_eq!(escape_key("a number"), "a_32.number");
/// assert_eq!(escape_key("1 key"), "_49._32.key");
/// assert_eq!(escape_key("a_b"), "a_95.b");
/// assert_eq!(escape_key(""), "_.");
/// ```
pub fn escape_key(key: &str) -> Cow<'_, str> {
    if key.is_empty() || RESERVED.contains(&key) {
        let mut s = String::with_capacity(key.len() + 2);
        s.push_str("_.");
        s.push_str(key);
        return Cow::Owned(s);
    }
    let ok = |i: usize, c: char| {
        c != '_' && c != ':' && if i == 0 { is_name_start(c) } else { is_name_char(c) }
    };
    if key.chars().enumerate().all(|(i, c)| ok(i, c)) {
        return Cow::Borrowed(key);
    }
    let mut out = String::with_capacity(key.len() + 8);
    for (i, c) in key.chars().enumerate() {
        if ok(i, c) {
            out.push(c);
        } else {
            use core::fmt::Write;
            let _ = write!(out, "_{}.", c as u32);
        }
    }
    Cow::Owned(out)
}

/// Unescapes an EXI4JSON element local name back to its JSON object key
/// per §3.1.1.
///
/// ```
/// use exi::json::unescape_key;
/// assert_eq!(unescape_key("_.map")?, "map");
/// assert_eq!(unescape_key("a_32.number")?, "a number");
/// assert_eq!(unescape_key("_49._32.key")?, "1 key");
/// assert_eq!(unescape_key("a_95.b")?, "a_b");
/// assert_eq!(unescape_key("_.")?, "");
/// # Ok::<(), exi::Error>(())
/// ```
pub fn unescape_key(name: &str) -> Result<Cow<'_, str>> {
    if let Some(rest) = name.strip_prefix("_.") {
        return Ok(Cow::Borrowed(rest));
    }
    if !name.contains('_') {
        return Ok(Cow::Borrowed(name));
    }
    let mut out = String::with_capacity(name.len());
    let mut rest = name;
    while let Some(pos) = rest.find('_') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        let dot = after.find('.').ok_or_else(|| {
            Error::new(ErrorKind::Value, "unterminated EXI4JSON key escape")
        })?;
        let digits = &after[..dot];
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Error::new(
                ErrorKind::Value,
                "invalid EXI4JSON key escape",
            ));
        }
        let cp: u32 = digits.parse().map_err(|_| {
            Error::new(ErrorKind::Value, "EXI4JSON key escape out of range")
        })?;
        let c = char::from_u32(cp).ok_or_else(|| {
            Error::new(ErrorKind::Value, "EXI4JSON key escape is not a Unicode scalar")
        })?;
        out.push(c);
        rest = &after[dot + 1..];
    }
    out.push_str(rest);
    Ok(Cow::Owned(out))
}

/// Encodes JSON text as EXI4JSON using the default [`options`] and a bare
/// header (matching EXIficient-for-JSON).
///
/// ```
/// # #[cfg(feature = "bit-packed")] {
/// let exi = exi::json::to_exi(r#"{"k":1}"#)?;
/// assert_eq!(exi::json::from_exi(&exi)?, r#"{"k":1}"#);
/// # }
/// # Ok::<(), exi::Error>(())
/// ```
pub fn to_exi(json: &str) -> Result<Vec<u8>> {
    to_exi_with(json, options(), Header::Bare { cookie: false })
}

/// Encodes JSON text as EXI4JSON with explicit [`Options`] and [`Header`].
///
/// ```
/// use exi::json::{from_exi_with, to_exi_with, SCHEMA_ID};
/// use exi::{Coding, Header, Options, SchemaId};
/// let opts = Options::builder()
///     .coding(Coding::ByteAligned)
///     .strict(true)
///     .schema_id(SchemaId::Id(SCHEMA_ID.into()))
///     .build()?;
/// let exi = to_exi_with("[1,2]", opts.clone(), Header::Bare { cookie: false })?;
/// assert_eq!(from_exi_with(&exi, Some(opts))?, "[1,2]");
/// # Ok::<(), exi::Error>(())
/// ```
pub fn to_exi_with(
    json: &str,
    options: Options,
    header: Header,
) -> Result<Vec<u8>> {
    let strings = GlobalStrings::new(GlobalConfig::new())?;
    let set = grammars();
    let g = set.attach(&strings)?;
    let mut w =
        Writer::new(Vec::new(), WriterConfig::new(options, &g).header(header))?;
    encode_json(json, &mut w)?;
    Ok(w.into_sink())
}

/// Decodes EXI4JSON bytes to JSON text.
///
/// If the stream header carries options, its `schemaId` must be
/// [`SCHEMA_ID`]. For a bare header, [`options`] is assumed.
///
/// ```
/// # #[cfg(feature = "bit-packed")] {
/// let exi = exi::json::to_exi("true")?;
/// assert_eq!(exi::json::from_exi(&exi)?, "true");
/// # }
/// # Ok::<(), exi::Error>(())
/// ```
pub fn from_exi(exi: &[u8]) -> Result<String> {
    if let Some(h) = crate::header::parse_header(exi, &Limits::new())? {
        if let Some(o) = h.options {
            if !matches!(o.schema_id(), SchemaId::Absent)
                && !matches!(o.schema_id(), SchemaId::Id(id) if id.as_ref() == SCHEMA_ID)
            {
                return Err(Error::new(
                    ErrorKind::Schema,
                    "stream schemaId is not exi4json",
                ));
            }
            return from_exi_with(exi, None);
        }
    }
    from_exi_with(exi, Some(options()))
}

/// Decodes EXI4JSON bytes to JSON text with optional out-of-band
/// [`Options`] for bare headers.
///
/// ```
/// use exi::json::{from_exi_with, to_exi_with, SCHEMA_ID};
/// use exi::{Coding, Header, Options, SchemaId};
/// let opts = Options::builder()
///     .coding(Coding::ByteAligned)
///     .strict(true)
///     .schema_id(SchemaId::Id(SCHEMA_ID.into()))
///     .build()?;
/// let exi = to_exi_with("null", opts.clone(), Header::Bare { cookie: false })?;
/// assert_eq!(from_exi_with(&exi, Some(opts))?, "null");
/// # Ok::<(), exi::Error>(())
/// ```
pub fn from_exi_with(exi: &[u8], options: Option<Options>) -> Result<String> {
    let strings = GlobalStrings::new(GlobalConfig::new())?;
    let set = grammars();
    let g = set.attach(&strings)?;
    let mut cfg = ReaderConfig::new(&g);
    if let Some(o) = options {
        cfg = cfg.options(o);
    }
    let mut r: Reader = Reader::new(cfg)?;
    r.feed(exi);
    r.end_input();
    let mut out = JsonWriter::new(Vec::new());
    transcode(&mut r, &mut out)?;
    String::from_utf8(out.into_sink())
        .map_err(|_| Error::new(ErrorKind::Value, "invalid UTF-8 in JSON output"))
}
