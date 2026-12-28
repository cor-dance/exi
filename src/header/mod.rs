// src/header/mod.rs
//
// EXI Header Struct
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! # Layout
//!
//! A header is, in order:
//!
//! | Part | Bits | Content |
//! |---|---|---|
//! | Cookie | 0 or 32 | optional: the four octets `$EXI` (`24 45 58 49`) |
//! | Distinguishing bits | 2 | `1`, `0` |
//! | Options present | 1 | `1` when an options document follows |
//! | Version | 5 or more | a preview bit (`0` = final version), then 4-bit groups: each group's value is added to the version; a group of 15 means another group follows, any other value ends the number. The version is the sum plus 1. EXI 1.0 is `0 0000` |
//! | Options document | variable | when present (below) |
//! | Padding | 0–7 | zero bits to the next octet boundary, when the body's coding is not `BitPacked` |
//!
//! All of these are written most significant bit first, packed with no
//! alignment, whatever the body's coding. So without a cookie, the
//! first octet of an EXI 1.0 header is `0x80` without options and
//! `0xA0` with them, and a header with neither cookie nor options is
//! the single octet `0x80`.
//!
//! The fields of that octet:
//!
//! ```text
//!   7   6   5   4   3   2   1   0
//! +---+---+---+---+---+---+---+---+
//! | 1   0 | O | P |    version    |
//! +---+---+---+---+---+---+---+---+
//!     |     |   |         |
//!     |     |   |         the version less one
//!     |     |   preview
//!     |     options present
//!     distinguishing bits
//! ```
//!
//! # Rules for readers
//!
//! | Input | Result |
//! |---|---|
//! | Distinguishing bits other than `10` | `ErrorKind::Header` |
//! | Preview bit 1 | `ErrorKind::Header`: preview versions are rejected |
//! | A version other than 1 | `ErrorKind::Unsupported` |
//! | No options in the stream and none given out of band | `ErrorKind::Header` (reader) |
//! | An options document longer than `Limits::max_options_bytes` | `ErrorKind::Limit` |
//! | An options document with user meta-data or `datatypeRepresentationMap` | `ErrorKind::Unsupported` (this build) |
//! | Options that [`OptionsBuilder::build`](crate::OptionsBuilder::build) rejects | `ErrorKind::Header` |
//!
//! Padding bits are ignored when read.
//!
//! # The options document
//!
//! The options are an XML document in the namespace `http://www.w3.org/2009/exi`, encoded
//! as an EXI body (no header of its own) with these fixed settings:
//! schema-informed by the options schema, `strict`, and otherwise
//! default options, which makes it **bit-packed** even when the
//! stream's body is byte-aligned. Its string tables are its own and
//! start from the initial entries of a schema-informed stream.
//!
//! The document's structure, with every element optional and in this
//! order:
//!
//! ```text
//! header
//!   lesscommon
//!     uncommon
//!       (user meta-data: elements in other namespaces, any number)
//!       alignment          one of: byte | pre-compress   (both empty elements)
//!       selfContained      empty
//!       valueMaxLength     unsignedInt
//!       valuePartitionCapacity   unsignedInt
//!       datatypeRepresentationMap   (any number)
//!     preserve
//!       dtd prefixes lexicalValues comments pis      (each empty)
//!     blockSize            unsignedInt, at least 1
//!   common
//!     compression          empty
//!     fragment             empty
//!     schemaId             string, nillable
//!   strict                 empty
//! ```
//!
//! `Coding::Compression` is `<common><compression/></common>`;
//! `ByteAligned` is `<alignment><byte/></alignment>`; `PreCompression`
//! is `<alignment><pre-compress/></alignment>`; `BitPacked` is neither.
//! Writers write only options that differ from their defaults.
//!
//! ## Its grammar
//!
//! Each state lists its productions in event-code order; the code is
//! the position. The code takes `ceil(log2 n)` bits for `n` productions
//! (0 bits for one). Every production has a one-part code. `→ X` names
//! the next state; an SE production also enters the child's grammar,
//! and the state after the child's EE is the one named.
//!
//! | State | Productions | Bits |
//! |---|---|---|
//! | Doc | SE(header) → DocEnd; SE(\*) → DocEnd | 1 |
//! | DocEnd | ED | 0 |
//! | Header0 | SE(lesscommon) → Header1; SE(common) → Header2; SE(strict) → Header3; EE | 2 |
//! | Header1 | SE(common) → Header2; SE(strict) → Header3; EE | 2 |
//! | Header2 | SE(strict) → Header3; EE | 1 |
//! | Header3 | EE | 0 |
//! | Less0 | SE(uncommon) → Less1; SE(preserve) → Less2; SE(blockSize) → Less3; EE | 2 |
//! | Less1 | SE(preserve) → Less2; SE(blockSize) → Less3; EE | 2 |
//! | Less2 | SE(blockSize) → Less3; EE | 1 |
//! | Less3 | EE | 0 |
//! | Unc0 | SE(alignment) → Unc1; SE(selfContained) → Unc2; SE(valueMaxLength) → Unc3; SE(valuePartitionCapacity) → Unc4; SE(datatypeRepresentationMap) → Unc5; SE(\*) → Unc0; EE | 3 |
//! | Unc1 | SE(selfContained) → Unc2; SE(valueMaxLength) → Unc3; SE(valuePartitionCapacity) → Unc4; SE(datatypeRepresentationMap) → Unc5; EE | 3 |
//! | Unc2 | SE(valueMaxLength) → Unc3; SE(valuePartitionCapacity) → Unc4; SE(datatypeRepresentationMap) → Unc5; EE | 2 |
//! | Unc3 | SE(valuePartitionCapacity) → Unc4; SE(datatypeRepresentationMap) → Unc5; EE | 2 |
//! | Unc4, Unc5 | SE(datatypeRepresentationMap) → Unc5; EE | 1 |
//! | Align0 | SE(byte) → Align1; SE(pre-compress) → Align1 | 1 |
//! | Align1 | EE | 0 |
//! | Pres0 | SE(dtd); SE(prefixes); SE(lexicalValues); SE(comments); SE(pis); EE — each SE → the state after that flag | 3 |
//! | after dtd | SE(prefixes); SE(lexicalValues); SE(comments); SE(pis); EE | 3 |
//! | after prefixes | SE(lexicalValues); SE(comments); SE(pis); EE | 2 |
//! | after lexicalValues | SE(comments); SE(pis); EE | 2 |
//! | after comments | SE(pis); EE | 1 |
//! | after pis | EE | 0 |
//! | Common0 | SE(compression) → Common1; SE(fragment) → Common2; SE(schemaId) → Common3; EE | 2 |
//! | Common1 | SE(fragment) → Common2; SE(schemaId) → Common3; EE | 2 |
//! | Common2 | SE(schemaId) → Common3; EE | 1 |
//! | Common3 | EE | 0 |
//! | Empty element (byte, pre-compress, selfContained, the preserve flags, compression, fragment, strict) | EE | 0 |
//! | UInt0 (valueMaxLength, valuePartitionCapacity, blockSize) | CH → UInt1 | 0 |
//! | UInt1 | EE | 0 |
//! | Sid0 (schemaId) | CH → Sid1; AT(xsi:nil) → Sid0n | 1 |
//! | Sid0n | if the nil value was true: EE; if false: as Sid0 | 0; 1 |
//! | Sid1 | EE | 0 |
//!
//! Values: an unsignedInt is an EXI unsigned integer. A blockSize of 0
//! is `ErrorKind::Header`. The `xsi:nil` value is one bit (1 = true).
//! The schemaId string is coded as a string value in the value tables
//! of the options document: an unsigned integer `L + 2` for a literal
//! of `L` characters, then each character as an unsigned integer code
//! point. (In the options document's fresh tables a schemaId is always
//! a literal.)
//!
//! An SE(\*) in Doc or Unc0, or any SE(datatypeRepresentationMap), is
//! `ErrorKind::Unsupported` in this build.
//!
//! With `bare-header-only` and without `header-options`, the header
//! codec accepts bare headers with or without the cookie. Options come
//! from the application. A header carrying an options document returns
//! `ErrorKind::Unsupported`.
//!
//! These tables were derived by hand from the options schema.
//! `tests/fixtures.rs` checks headers with options against streams
//! EXIficient wrote.

use crate::coding::Channel;
use crate::{Error, ErrorKind};

#[cfg(any(not(feature = "bare-header-only"), feature = "header-options"))]
mod options_doc;
mod read;
mod sniff;
#[cfg(test)]
mod tests;
mod write;

#[cfg(feature = "exi2")]
pub(crate) use options_doc::{
    Exi2, read as read_options, write as write_options,
};
pub(crate) use read::parse_header_split;
pub use read::{ParsedHeader, parse_header};
pub use sniff::{Sniff, sniff};
pub(crate) use write::write_header_bits;
pub use write::{Header, write_header};

const S: Channel = Channel::Structure;

// The fields of the first octet, which the module docs draw. OR
// combines them.
pub(crate) const EXI: u8 = 0b10 << 6;
pub(crate) const OPTIONS: u8 = 1 << 5;
pub(crate) const PREVIEW: u8 = 1 << 4;
/// A mask: the version less one, or 15 when another group follows.
pub(crate) const VERSION: u8 = 0b1111;
const COOKIE: &[u8; 4] = b"$EXI";

fn header_err(detail: &'static str) -> Error {
    Error::new(ErrorKind::Header, detail)
}

fn unsupported(detail: &'static str) -> Error {
    Error::new(ErrorKind::Unsupported, detail)
}
