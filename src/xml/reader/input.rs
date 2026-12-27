// src/xml/reader/input.rs
//
// XML byte decoding, source positions and input buffers
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use super::*;

// ----- Portable 8-byte SWAR helpers -----

const SWAR_LO: u64 = 0x0101_0101_0101_0101;
const SWAR_HI: u64 = 0x8080_8080_8080_8080;

#[inline]
fn has_zero(w: u64) -> u64 {
    w.wrapping_sub(SWAR_LO) & !w & SWAR_HI
}

#[inline]
fn has_byte(w: u64, b: u8) -> u64 {
    has_zero(w ^ (SWAR_LO * b as u64))
}

/// Exact per-lane equality mask for 7-bit ASCII word `w` (`w & SWAR_HI == 0`)
/// and 7-bit byte `b < 0x80`. Never borrows across lanes.
#[inline]
fn eq_ascii(w: u64, b: u8) -> u64 {
    let x = w ^ (SWAR_LO * b as u64);
    !((x | SWAR_HI).wrapping_sub(SWAR_LO)) & SWAR_HI
}

/// Length of the leading run of valid ASCII XML bytes excluding `\r`:
/// `(0x20..0x80) | '\t' | '\n'`.
#[inline]
fn scan_ascii_xml_run(slice: &[u8]) -> usize {
    let mut i = 0;
    let len = slice.len();
    while i + 8 <= len {
        let w = u64::from_ne_bytes(slice[i..i + 8].try_into().unwrap());
        if (w & SWAR_HI) != 0 {
            break;
        }
        // Every byte is < 0x80, so adding 0x60 sets bit 7 iff byte >= 0x20
        // with no cross-lane carry (max 0x7F + 0x60 = 0xDF).
        let ctrl = !(w + 0x6060_6060_6060_6060) & SWAR_HI;
        if ctrl != 0 {
            let bad = ctrl & !eq_ascii(w, b'\n') & !eq_ascii(w, b'\t');
            if bad != 0 {
                break;
            }
        }
        i += 8;
    }
    while i < len {
        let c = slice[i];
        if (0x20..0x80).contains(&c) || c == b'\t' || c == b'\n' {
            i += 1;
        } else {
            break;
        }
    }
    i
}

/// The character of a windows-1252 byte; five bytes have none.
fn windows_1252(b: u8) -> Option<char> {
    const HIGH: [u16; 32] = [
        0x20AC, 0, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6,
        0x2030, 0x0160, 0x2039, 0x0152, 0, 0x017D, 0, 0, 0x2018, 0x2019,
        0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161,
        0x203A, 0x0153, 0, 0x017E, 0x0178,
    ];
    match b {
        0x80..=0x9F => match HIGH[usize::from(b - 0x80)] {
            0 => None,
            u => char::from_u32(u.into()),
        },
        _ => Some(char::from(b)),
    }
}

impl<'g, const N: usize> XmlReader<'g, N> {
    pub(super) fn pos_now(&self) -> Position {
        Position {
            byte: self.bytes,
            bit: 0,
            event: self.events,
            line: self.line,
            column: self.col,
        }
    }

    /// Decodes the ring into `text`, stopping at a malformed or
    /// forbidden character (kept in `decode_err` until the parser
    /// reaches it).
    pub(super) fn decode_input(&mut self) {
        #[inline]
        fn push_char(
            text: &mut String,
            pending_cr: &mut bool,
            xml11: bool,
            c: char,
        ) {
            if *pending_cr {
                *pending_cr = false;
                text.push('\n');
                if c == '\n' || (xml11 && c == '\u{85}') {
                    return;
                }
            }
            match c {
                '\r' => *pending_cr = true,
                '\u{85}' | '\u{2028}' if xml11 => text.push('\n'),
                _ => text.push(c),
            }
        }
        /// Whether `c` can stand in the document as itself.
        #[inline]
        fn literal(c: char, xml11: bool) -> bool {
            is_char(c) && !(xml11 && is_restricted_char(c))
        }
        if self.decode_err.is_some() {
            return;
        }
        if self.ring.is_empty() {
            if self.ended && self.pending_cr {
                self.pending_cr = false;
                self.text.to_mut().push('\n');
            }
            return;
        }
        let (a, b) = self.ring.filled();
        let total = a.len() + b.len();
        let byte_at = |idx: usize| -> u8 {
            if idx < a.len() { a[idx] } else { b[idx - a.len()] }
        };
        let mut i = 0;
        if self.enc == Enc::Unknown {
            let mut head = [0u8; 3];
            let hlen = total.min(3);
            for (k, slot) in head[..hlen].iter_mut().enumerate() {
                *slot = byte_at(k);
            }
            let p = &head[..hlen];
            let bom_prefix =
                [&[0xEF, 0xBB, 0xBF][..], &[0xFF, 0xFE], &[0xFE, 0xFF]]
                    .iter()
                    .any(|bom| bom.starts_with(p) || p.starts_with(bom));
            if !self.ended && total < 3 && bom_prefix {
                return;
            }
            if p.starts_with(&[0xEF, 0xBB, 0xBF]) {
                self.enc = Enc::Utf8;
                i = 3;
            } else if p.starts_with(&[0xFF, 0xFE]) {
                self.enc = Enc::Utf16Le;
                i = 2;
            } else if p.starts_with(&[0xFE, 0xFF]) {
                self.enc = Enc::Utf16Be;
                i = 2;
            } else {
                self.enc = Enc::Utf8;
            }
            // A byte order mark says the encoding already.
            self.in_decl = Some(i == 0 && !self.cfg.ignore_encoding);
        }
        let text = self.text.to_mut();
        text.reserve(total - i);
        loop {
            // Only ASCII comes before the version and encoding a
            // declaration names, so decode up to the first `>` and then
            // look at it.
            if let Some(names_encoding) = self.in_decl {
                if text.ends_with('>') {
                    self.in_decl = None;
                    let (xml11, encoding) = sniff_decl(text.as_bytes());
                    self.dtd.xml11 = xml11;
                    if let Some(enc) = encoding.filter(|_| names_encoding) {
                        self.enc = enc;
                    }
                }
            }
            let xml11 = self.dtd.xml11;
            if i == total {
                break;
            }
            if !self.enc.utf16() && !self.pending_cr {
                let slice =
                    if i < a.len() { &a[i..] } else { &b[i - a.len()..] };
                let mut run = scan_ascii_xml_run(slice);
                if self.in_decl.is_some() {
                    let end = slice[..run].iter().position(|&b| b == b'>');
                    run = end.map_or(run, |end| end + 1);
                } else if xml11 {
                    run = scan::find_any(&slice[..run], [0x7F]);
                }
                if run > 0 {
                    // SAFETY: every byte in `slice[..run]` is 7-bit ASCII.
                    text.push_str(unsafe {
                        core::str::from_utf8_unchecked(&slice[..run])
                    });
                    i += run;
                    continue;
                }
            }
            match self.enc {
                Enc::Latin1 | Enc::Windows1252 => {
                    let b = byte_at(i);
                    let c = match self.enc {
                        Enc::Windows1252 => windows_1252(b),
                        _ => Some(char::from(b)),
                    };
                    let Some(c) = c.filter(|&c| literal(c, xml11)) else {
                        self.decode_err = Some(xml_err(
                            "a byte that is no character in the declared encoding",
                        ));
                        break;
                    };
                    push_char(text, &mut self.pending_cr, xml11, c);
                    i += 1;
                }
                Enc::Utf8 | Enc::Unknown => {
                    let b0 = byte_at(i);
                    let n = match b0 {
                        0x00..=0x7F => 1,
                        0xC2..=0xDF => 2,
                        0xE0..=0xEF => 3,
                        0xF0..=0xF4 => 4,
                        _ => 0,
                    };
                    if n == 0 {
                        self.decode_err = Some(xml_err("malformed UTF-8"));
                        break;
                    }
                    if i + n > total {
                        if self.ended {
                            self.decode_err = Some(xml_err(
                                "malformed UTF-8 at the end of the input",
                            ));
                        }
                        break;
                    }
                    let c = if n == 1 {
                        b0 as char
                    } else {
                        let mut buf = [0u8; 4];
                        for (k, slot) in buf[..n].iter_mut().enumerate() {
                            *slot = byte_at(i + k);
                        }
                        match core::str::from_utf8(&buf[..n]) {
                            Ok(s) => s.chars().next().expect("one character"),
                            Err(_) => {
                                self.decode_err =
                                    Some(xml_err("malformed UTF-8"));
                                break;
                            }
                        }
                    };
                    if !literal(c, xml11) {
                        self.decode_err =
                            Some(xml_err("a character outside XML Char"));
                        break;
                    }
                    push_char(text, &mut self.pending_cr, xml11, c);
                    i += n;
                }
                Enc::Utf16Le | Enc::Utf16Be => {
                    let unit = |j: usize| -> Option<u16> {
                        if j + 2 > total {
                            return None;
                        }
                        let (p0, p1) = (byte_at(j), byte_at(j + 1));
                        Some(if self.enc == Enc::Utf16Le {
                            u16::from_le_bytes([p0, p1])
                        } else {
                            u16::from_be_bytes([p0, p1])
                        })
                    };
                    let Some(u) = unit(i) else {
                        if self.ended {
                            self.decode_err = Some(xml_err(
                                "an odd number of octets in UTF-16",
                            ));
                        }
                        break;
                    };
                    let (c, n) = if (0xD800..0xDC00).contains(&u) {
                        let Some(l) = unit(i + 2) else {
                            if self.ended {
                                self.decode_err = Some(xml_err(
                                    "a lone surrogate in UTF-16",
                                ));
                            }
                            break;
                        };
                        match char::decode_utf16([u, l]).next() {
                            Some(Ok(c)) => (c, 4),
                            _ => {
                                self.decode_err = Some(xml_err(
                                    "a lone surrogate in UTF-16",
                                ));
                                break;
                            }
                        }
                    } else {
                        match char::from_u32(u as u32) {
                            Some(c) => (c, 2),
                            None => {
                                self.decode_err = Some(xml_err(
                                    "a lone surrogate in UTF-16",
                                ));
                                break;
                            }
                        }
                    };
                    if !literal(c, xml11) {
                        self.decode_err =
                            Some(xml_err("a character outside XML Char"));
                        break;
                    }
                    push_char(text, &mut self.pending_cr, xml11, c);
                    i += n;
                }
            }
        }
        self.ring.consume(i);
        self.bytes += i as u64;
        if self.ended && self.ring.is_empty() && self.pending_cr {
            self.pending_cr = false;
            text.push('\n');
        }
    }

    // ----- Sources -----

    /// The text the parser reads now, and whether no more will come
    /// after it.
    pub(super) fn peek(&self) -> (&str, bool) {
        match self.ents.last() {
            Some(e) => (&e.text[e.pos..], true),
            None => {
                let fin =
                    self.ended && self.ring.is_empty() && !self.pending_cr;
                (&self.text[self.cur..], fin || self.decode_err.is_some())
            }
        }
    }

    pub(super) fn adv(&mut self, n: usize) {
        self.searched = 0;
        self.doctype_at = (9, false);
        if let Some(e) = self.ents.last_mut() {
            e.pos += n;
            return;
        }
        let end = self.cur + n;
        let mut bytes = &self.text.as_bytes()[self.cur..end];
        self.cur = end;
        let mut col = self.col;
        while let Some(word) = bytes.first_chunk::<8>() {
            let w = u64::from_ne_bytes(*word);
            if (w & SWAR_HI) | has_byte(w, b'\n') != 0 {
                break;
            }
            col += 8;
            bytes = &bytes[8..];
        }
        // Input is validated. Each UTF-8 leading byte starts one column.
        for &b in bytes {
            if b == b'\n' {
                self.line += 1;
                col = 1;
            } else {
                col += u32::from(b & 0xc0 != 0x80);
            }
        }
        self.col = col;
    }

    /// The whole document, when it came from
    /// [`from_slice`](Self::from_slice) and none of it has been read:
    /// what `whole::Events` may read instead, and its length in bytes.
    pub(super) fn whole_text(&self) -> Option<(&'g str, u64)> {
        if self.poisoned
            || self.started
            || self.cur != 0
            || !whole::within(&self.cfg.limits)
        {
            return None;
        }
        match self.text {
            Cow::Borrowed(s) if self.rest.is_empty() => Some((s, self.bytes)),
            // Longer than one token, so not borrowed, but still one
            // slice.
            Cow::Owned(ref t) if t.is_empty() && self.ring.is_empty() => {
                let xml = self.rest;
                let bytes =
                    xml.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(xml);
                if bytes.contains(&b'\r') || sniff_decl(bytes) != (false, None)
                {
                    return None;
                }
                Some((scan::xml_utf8(bytes)?, xml.len() as u64))
            }
            _ => None,
        }
    }

    /// Reclaim the parsed prefix only after all spans have been delivered.
    #[inline]
    pub(super) fn compact_text(&mut self) {
        let Cow::Owned(text) = &mut self.text else { return };
        if self.cur > 0 && self.cur >= text.len() - self.cur {
            text.drain(..self.cur);
            self.cur = 0;
        }
    }
}
