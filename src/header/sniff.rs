// src/header/sniff.rs
//
// Telling EXI from other input
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use super::{COOKIE, EXI};

/// What the start of some input looks like.
///
/// ```
/// use exi::header::{sniff, Sniff};
/// assert_eq!(sniff(b"$EXI\x80"), Sniff::Exi { cookie: true });
/// assert_eq!(sniff(b"<?xml"), Sniff::NotExi);
/// assert_eq!(sniff(b"$E"), Sniff::NeedMoreData);
/// ```
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Sniff {
    /// EXI. Certain with the cookie; without it, only the
    /// distinguishing bits say so.
    Exi {
        cookie: bool,
    },
    NotExi,
    /// Too short to tell.
    NeedMoreData,
}

/// Tells EXI from other input.
///
/// | Input | Result |
/// |---|---|
/// | starts with `$EXI` | `Exi { cookie: true }` |
/// | a proper prefix of `$EXI`, or empty | `NeedMoreData` |
/// | first octet `0b10xx_xxxx` | `Exi { cookie: false }` |
/// | anything else | `NotExi` |
///
/// Text in UTF-8, UTF-16 or ASCII never starts with an octet
/// `0x80`–`0xBF`, so the second rule never mistakes XML or HTML text
/// for EXI.
///
/// ```
/// use exi::header::{sniff, Sniff};
/// assert_eq!(sniff(b"$EXI\xA0"), Sniff::Exi { cookie: true });
/// assert_eq!(sniff(b"$EX"), Sniff::NeedMoreData);
/// assert_eq!(sniff(b""), Sniff::NeedMoreData);
/// assert_eq!(sniff(&[0x80]), Sniff::Exi { cookie: false });
/// assert_eq!(sniff(&[0xBF]), Sniff::Exi { cookie: false });
/// assert_eq!(sniff(b"<html>"), Sniff::NotExi);
/// assert_eq!(sniff(&[0xEF, 0xBB, 0xBF]), Sniff::NotExi);   // UTF-8 byte order mark
/// assert_eq!(sniff(&[0xFF, 0xFE]), Sniff::NotExi);         // UTF-16 byte order mark
/// assert_eq!(sniff(b"$EXJ"), Sniff::NotExi);
/// ```
pub fn sniff(input: &[u8]) -> Sniff {
    let n = input.len().min(4);
    if input[..n] == COOKIE[..n] {
        return if n == 4 {
            Sniff::Exi { cookie: true }
        } else {
            Sniff::NeedMoreData
        };
    }
    match input.first() {
        Some(b) if b & (0b11 << 6) == EXI => Sniff::Exi { cookie: false },
        _ => Sniff::NotExi,
    }
}
