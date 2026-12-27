// src/xml/reader/cursor.rs
//
// Shared XML token cursor, declarations and qualified names
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use super::*;

/// Cursor shared by the streaming reader and the whole-document builder.
pub(crate) struct Cur<'a> {
    pub(crate) s: &'a str,
    pub(crate) i: usize,
}

impl<'a> Cur<'a> {
    #[inline]
    pub(crate) fn rest(&self) -> &'a str {
        &self.s[self.i..]
    }
    pub(super) fn done(&self) -> bool {
        self.i >= self.s.len()
    }
    #[inline]
    pub(crate) fn ws(&mut self) -> bool {
        let start = self.i;
        while matches!(
            self.s.as_bytes().get(self.i),
            Some(b' ' | b'\t' | b'\n' | b'\r')
        ) {
            self.i += 1;
        }
        self.i != start
    }

    #[inline]
    pub(crate) fn eat(&mut self, lit: &str) -> bool {
        if self.s.as_bytes()[self.i..].starts_with(lit.as_bytes()) {
            self.i += lit.len();
            true
        } else {
            false
        }
    }

    #[inline]
    fn name_span(&mut self) -> Option<Span> {
        // XML 1.0 §2.3. The first byte must be a NameStartChar.
        const START: u8 = 2;
        static CLASS: [u8; 256] = {
            let mut table = [0; 256];
            let mut i = 0;
            while i < 128 {
                let b = i as u8;
                if b.is_ascii_alphabetic() || matches!(b, b'_' | b':') {
                    table[i] = START;
                } else if b.is_ascii_digit() || matches!(b, b'-' | b'.') {
                    table[i] = 1;
                }
                i += 1;
            }
            table
        };
        let start = self.i;
        let bytes = self.s.as_bytes();
        let &first = bytes.get(start)?;
        if first.is_ascii() && CLASS[first as usize] != START {
            return None;
        }
        let mut end = start;
        while end < bytes.len() && CLASS[bytes[end] as usize] != 0 {
            end += 1;
        }
        if matches!(bytes.get(end), Some(0x80..)) {
            let tail = &self.s[end..];
            if end == start && !tail.starts_with(is_name_start) {
                return None;
            }
            end += tail.find(|c| !is_name_char(c)).unwrap_or(tail.len());
        }
        self.i = end;
        Some((start, end))
    }
    pub(super) fn name(&mut self) -> Option<&'a str> {
        let (a, b) = self.name_span()?;
        Some(&self.s[a..b])
    }
    /// Reads a complete start tag with at most `max` attributes and
    /// declarations from decoded input. Attribute spans stay valid
    /// until the tag's events have been delivered.
    #[inline]
    pub(crate) fn start_tag(
        &mut self,
        attrs: &mut Vec<AttrSpan>,
        max: u32,
    ) -> Result<(Span, bool)> {
        let name = self
            .name_span()
            .ok_or_else(|| xml_err("a start tag without a name"))?;
        loop {
            let spaced = self.ws();
            if self.eat(">") {
                return Ok((name, false));
            }
            if self.eat("/>") {
                return Ok((name, true));
            }
            if !spaced {
                return Err(xml_err(
                    "attributes must be separated by white space",
                ));
            }
            if attrs.len() >= max as usize {
                return Err(limit("more attributes than max_attributes"));
            }
            let attr = self
                .name_span()
                .ok_or_else(|| xml_err("a malformed attribute"))?;
            self.ws();
            if !self.eat("=") {
                return Err(xml_err("an attribute without a value"));
            }
            self.ws();
            let bytes = &self.s.as_bytes()[self.i..];
            let Some(&quote @ (b'\'' | b'"')) = bytes.first() else {
                return Err(xml_err("an attribute value without quotes"));
            };
            let value = &bytes[1..];
            let stop =
                scan::find_any(value, [quote, b'<', b'&', b'\t', b'\n']);
            let clean = value.get(stop) == Some(&quote);
            let end = if clean {
                stop
            } else {
                stop + scan::find_any(&value[stop..], [quote])
            };
            if end == value.len() {
                return Err(xml_err("an attribute value without quotes"));
            }
            // Ordinary attributes are checked once, by expanded name.
            let spelling = &self.s.as_bytes()[attr.0..attr.1];
            let declaration =
                spelling == b"xmlns" || spelling.starts_with(b"xmlns:");
            if declaration
                && attrs.iter().any(|a| {
                    &self.s.as_bytes()[a.name.0..a.name.1] == spelling
                })
            {
                return Err(xml_err("an attribute given twice"));
            }
            let start = self.i + 1;
            attrs.push(AttrSpan {
                name: attr,
                value: (start, start + end),
                clean,
                declaration,
            });
            self.i = start + end + 1;
        }
    }

    fn quoted_span(&mut self) -> Option<Span> {
        let r = self.rest();
        let bytes = r.as_bytes();
        let q = *bytes.first().filter(|&&b| b == b'"' || b == b'\'')?;
        let end = scan::find_any(&bytes[1..], [q]);
        if end == bytes.len() - 1 {
            return None;
        }
        let start = self.i + 1;
        self.i += end + 2;
        Some((start, start + end))
    }
    pub(super) fn quoted(&mut self) -> Option<&'a str> {
        let (a, b) = self.quoted_span()?;
        Some(&self.s[a..b])
    }
    pub(crate) fn until(&mut self, lit: &str) -> Option<&'a str> {
        let r = self.rest();
        let end = r.find(lit)?;
        self.i += end + lit.len();
        Some(&r[..end])
    }
    /// Skips to the `>` that ends a declaration, past quoted text.
    pub(super) fn skip_decl(&mut self) -> Option<()> {
        loop {
            let c = self.rest().chars().next()?;
            match c {
                '"' | '\'' => {
                    self.quoted()?;
                }
                '>' => {
                    self.i += 1;
                    return Some(());
                }
                _ => self.i += c.len_utf8(),
            }
        }
    }
}

/// `name="value"` in an XML declaration, if it is next.
fn decl_attr<'a>(c: &mut Cur<'a>, name: &str) -> Result<Option<&'a str>> {
    let save = c.i;
    c.ws();
    if !c.eat(name) {
        c.i = save;
        return Ok(None);
    }
    c.ws();
    if !c.eat("=") {
        return Err(xml_err("a malformed XML declaration"));
    }
    c.ws();
    c.quoted()
        .map(Some)
        .ok_or_else(|| xml_err("a malformed XML declaration"))
}

/// The encoding with this name, if the reader has it. UTF-16 stands for
/// both byte orders.
fn encoding_named(name: &str) -> Option<Enc> {
    let known = [
        ("utf-8", Enc::Utf8),
        ("us-ascii", Enc::Utf8),
        ("ascii", Enc::Utf8),
        ("utf-16", Enc::Utf16Le),
        ("iso-8859-1", Enc::Latin1),
        ("latin1", Enc::Latin1),
        ("windows-1252", Enc::Windows1252),
        ("cp1252", Enc::Windows1252),
    ];
    let found = known.iter().find(|(n, _)| n.eq_ignore_ascii_case(name));
    found.map(|(_, e)| *e)
}

/// What decoding needs from the XML declaration `xml` starts with:
/// whether the version is 1.1, and the encoding when it is a
/// single-byte one. The bytes of a declaration are ASCII.
pub(super) fn sniff_decl(xml: &[u8]) -> (bool, Option<Enc>) {
    let decl = xml.strip_prefix(b"<?xml").and_then(|decl| {
        let end = decl.iter().position(|&b| b == b'>')?;
        core::str::from_utf8(&decl[..end]).ok()
    });
    let mut c = Cur { s: decl.unwrap_or(""), i: 0 };
    let version = decl_attr(&mut c, "version").ok().flatten();
    let encoding = decl_attr(&mut c, "encoding").ok().flatten();
    let encoding = encoding
        .and_then(encoding_named)
        .filter(|e| matches!(e, Enc::Latin1 | Enc::Windows1252));
    (version == Some("1.1"), encoding)
}

/// Checks the inside of an XML declaration, and that the encoding it
/// names is `enc`, unless that is `None`. Returns whether the version
/// is 1.1, and whether the document is standalone.
pub(crate) fn xml_decl(data: &str, enc: Option<Enc>) -> Result<(bool, bool)> {
    let mut c = Cur { s: data, i: 0 };
    let version = decl_attr(&mut c, "version")?
        .ok_or_else(|| xml_err("an XML declaration without a version"))?;
    let encoding = decl_attr(&mut c, "encoding")?;
    let standalone = decl_attr(&mut c, "standalone")?;
    c.ws();
    if !c.done() {
        return Err(xml_err("a malformed XML declaration"));
    }
    let xml11 = version == "1.1";
    if !xml11 && version != "1.0" {
        return Err(xml_err("an XML version other than 1.0 and 1.1"));
    }
    if let (Some(name), Some(enc)) = (encoding, enc) {
        let declared = encoding_named(name).ok_or_else(|| {
            Error::new(
                ErrorKind::Unsupported,
                "an encoding other than UTF-8, UTF-16, ISO-8859-1 and windows-1252",
            )
        })?;
        if declared != enc && !(declared.utf16() && enc.utf16()) {
            return Err(xml_err(
                "the declared encoding does not match the octets",
            ));
        }
    }
    match standalone {
        None | Some("no") => Ok((xml11, false)),
        Some("yes") => Ok((xml11, true)),
        Some(_) => Err(xml_err("standalone must be yes or no")),
    }
}

/// Splits a name already validated by `Cur::name_span` (or `is_name`) into
/// `(prefix, local)`.
#[inline]
pub(crate) fn split_qname(q: &str) -> Result<(&str, &str)> {
    match q.as_bytes().iter().position(|&b| b == b':') {
        None => Ok(("", q)),
        Some(i) => {
            let p = &q[..i];
            let l = &q[i + 1..];
            if !p.is_empty()
                && !l.is_empty()
                && !l.as_bytes().contains(&b':')
                && l.chars().next().is_some_and(is_name_start)
            {
                Ok((p, l))
            } else {
                Err(xml_err("a name that is not a QName"))
            }
        }
    }
}
