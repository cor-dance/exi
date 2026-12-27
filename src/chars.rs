// src/chars.rs
//
// Characters, names and escaping of XML 1.0
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! The character classes of XML 1.0 (fifth edition) and Namespaces in
//! XML 1.0, and escaping for text and attribute values. They need no
//! feature, so code without the XML reader can check names too. XML 1.1
//! has the same names and more characters.

use alloc::borrow::Cow;
use alloc::string::String;

/// `Char`: `#x9 | #xA | #xD | [#x20-#xD7FF] | [#xE000-#xFFFD] |
/// [#x10000-#x10FFFF]`.
///
/// ```
/// use exi::chars::is_char;
/// assert!(is_char('é') && !is_char('\u{0}'));
/// ```
pub fn is_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
}

/// `Char` of XML 1.1: every character but U+0000, U+FFFE and U+FFFF.
///
/// ```
/// use exi::chars::is_char_1_1;
/// assert!(is_char_1_1('\u{1}') && !is_char_1_1('\u{0}'));
/// ```
pub fn is_char_1_1(c: char) -> bool {
    !matches!(c, '\0' | '\u{FFFE}' | '\u{FFFF}')
}

/// `RestrictedChar` of XML 1.1: the control characters a document can
/// hold only as character references. Tab, LF, CR and NEL (U+0085) are
/// not among them.
///
/// ```
/// use exi::chars::is_restricted_char;
/// assert!(is_restricted_char('\u{1}') && is_restricted_char('\u{7F}'));
/// assert!(!is_restricted_char('\n') && !is_restricted_char('\u{85}'));
/// ```
pub fn is_restricted_char(c: char) -> bool {
    c.is_control() && !matches!(c, '\0' | '\t' | '\n' | '\r' | '\u{85}')
}

/// `NameStartChar`.
///
/// ```
/// use exi::chars::is_name_start;
/// assert!(is_name_start('_') && !is_name_start('-'));
/// ```
pub fn is_name_start(c: char) -> bool {
    matches!(c,
        ':' | 'A'..='Z' | '_' | 'a'..='z' | '\u{C0}'..='\u{D6}' | '\u{D8}'..='\u{F6}' | '\u{F8}'..='\u{2FF}'
        | '\u{370}'..='\u{37D}' | '\u{37F}'..='\u{1FFF}' | '\u{200C}'..='\u{200D}' | '\u{2070}'..='\u{218F}'
        | '\u{2C00}'..='\u{2FEF}' | '\u{3001}'..='\u{D7FF}' | '\u{F900}'..='\u{FDCF}' | '\u{FDF0}'..='\u{FFFD}'
        | '\u{10000}'..='\u{EFFFF}')
}

/// `NameChar`.
///
/// ```
/// use exi::chars::is_name_char;
/// assert!(is_name_char('-') && !is_name_char(' '));
/// ```
pub fn is_name_char(c: char) -> bool {
    is_name_start(c)
        || matches!(c, '-' | '.' | '0'..='9' | '\u{B7}' | '\u{300}'..='\u{36F}' | '\u{203F}'..='\u{2040}')
}

/// `Name`.
///
/// ```
/// use exi::chars::is_name;
/// assert!(is_name("a:b") && !is_name("1a"));
/// ```
pub fn is_name(s: &str) -> bool {
    let mut it = s.chars();
    it.next().is_some_and(is_name_start) && it.all(is_name_char)
}

/// `NCName`: a `Name` without `:`.
///
/// ```
/// use exi::chars::is_ncname;
/// assert!(is_ncname("a-1") && !is_ncname("a:b"));
/// ```
pub fn is_ncname(s: &str) -> bool {
    let Some((&first, rest)) = s.as_bytes().split_first() else {
        return false;
    };
    if (first.is_ascii_alphabetic() || first == b'_')
        && rest.iter().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_')
        })
    {
        return true;
    }
    is_name(s) && !s.contains(':')
}

/// `PubidChar`: `#x20 | #xD | #xA | [a-zA-Z0-9] |
/// [-'()+,./:=?;!*#@$_%]`.
///
/// ```
/// use exi::chars::is_pubid_char;
/// assert!(is_pubid_char('/') && !is_pubid_char('"'));
/// ```
pub fn is_pubid_char(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(c, ' ' | '\r' | '\n')
        || "-'()+,./:=?;!*#@$_%".contains(c)
}

/// `S`.
///
/// ```
/// use exi::chars::is_space;
/// assert!(is_space('\t') && !is_space('\u{a0}'));
/// ```
pub fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

/// Splits a `QName` into its prefix and local name. `None` when `s` is
/// not a `QName`.
///
/// ```
/// use exi::chars::split_qname;
/// assert_eq!(split_qname("svg:g"), Some((Some("svg"), "g")));
/// assert_eq!(split_qname("g"), Some((None, "g")));
/// assert_eq!(split_qname("a:b:c"), None);
/// assert_eq!(split_qname(":g"), None);
/// ```
pub fn split_qname(s: &str) -> Option<(Option<&str>, &str)> {
    let (prefix, local) = match s.split_once(':') {
        Some((p, l)) => (Some(p), l),
        None => (None, s),
    };
    (prefix.is_none_or(is_ncname) && is_ncname(local))
        .then_some((prefix, local))
}

/// Text for element content: `&`, `<` and `>` as entities, and CR as
/// `&#13;`, since a parser turns a bare CR into LF.
///
/// ```
/// use exi::chars::escape_text;
/// assert_eq!(escape_text("a < b & c\r"), "a &lt; b &amp; c&#13;");
/// assert_eq!(escape_text("plain \"text\""), "plain \"text\"");
/// ```
pub fn escape_text(s: &str) -> Cow<'_, str> {
    escape(s, |b| match b {
        b'&' => "&amp;",
        b'<' => "&lt;",
        b'>' => "&gt;",
        b'\r' => "&#13;",
        _ => "",
    })
}

/// An attribute value to go between double quotes: `&`, `<` and `"` as
/// entities, and tab, LF and CR as character references, so the value
/// survives attribute normalization.
///
/// ```
/// use exi::chars::escape_attribute;
/// assert_eq!(escape_attribute("a\"b\n<c>&"), "a&quot;b&#10;&lt;c>&amp;");
/// ```
pub fn escape_attribute(s: &str) -> Cow<'_, str> {
    escape(s, |b| match b {
        b'&' => "&amp;",
        b'<' => "&lt;",
        b'"' => "&quot;",
        b'\t' => "&#9;",
        b'\n' => "&#10;",
        b'\r' => "&#13;",
        _ => "",
    })
}

/// `s` with each byte `with` gives text for replaced. The bytes are
/// ASCII, so `s` is cut between characters.
fn escape(s: &str, with: impl Fn(u8) -> &'static str) -> Cow<'_, str> {
    let mut out = String::new();
    let mut done = 0;
    for (i, &b) in s.as_bytes().iter().enumerate() {
        let t = with(b);
        if !t.is_empty() {
            out.push_str(&s[done..i]);
            out.push_str(t);
            done = i + 1;
        }
    }
    if done == 0 {
        return Cow::Borrowed(s);
    }
    out.push_str(&s[done..]);
    Cow::Owned(out)
}
