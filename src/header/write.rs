// src/header/write.rs
//
// Writing a header
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

#[cfg(any(
    not(feature = "bare-header-only"),
    feature = "header-options"
))]
use super::options_doc;
#[cfg(all(
    feature = "bare-header-only",
    not(feature = "header-options")
))]
use super::unsupported;
use super::{COOKIE, EXI, OPTIONS, S};
use crate::coding::bits::BitEncoder;
use crate::coding::{Encoder, Sink};
use crate::{Options, Result};

/// The header a writer writes.
///
/// ```
/// use exi::header::write_header;
/// use exi::{Header, Options};
/// let mut bare = Vec::new();
/// write_header(&mut bare, Header::Bare { cookie: false }, &Options::default())?;
/// assert_eq!(bare, [0x80]);
/// let mut cookie = Vec::new();
/// write_header(&mut cookie, Header::Bare { cookie: true }, &Options::default())?;
/// assert_eq!(cookie, b"$EXI\x80");
/// # Ok::<(), exi::Error>(())
/// ```
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Header {
    /// Options in the stream: the stream describes itself.
    WithOptions { cookie: bool },
    /// No options: they are agreed out of band. Without a cookie this
    /// is the octet `0x80`.
    Bare { cookie: bool },
}

impl Default for Header {
    /// `WithOptions { cookie: false }`.
    fn default() -> Self {
        Header::WithOptions { cookie: false }
    }
}

/// Writes a header for `opts` (the options document only with
/// `Header::WithOptions`), including the padding a non-bit-packed body
/// needs.
///
/// # Errors
///
/// `ErrorKind::BufferFull` when the sink is full; nothing is guaranteed
/// about what was written. `ErrorKind::Unsupported` for options this
/// build cannot write.
///
/// ```
/// use exi::header::{write_header, Header};
/// use exi::{Options, Coding};
/// let mut out = Vec::new();
/// write_header(&mut out, Header::Bare { cookie: false }, &Options::default())?;
/// assert_eq!(out, [0x80]);
/// let mut out = Vec::new();
/// write_header(&mut out, Header::Bare { cookie: true }, &Options::default())?;
/// assert_eq!(out, *b"$EXI\x80");
/// let byte = Options::builder().coding(Coding::ByteAligned).build()?;
/// let mut out = Vec::new();
/// write_header(&mut out, Header::WithOptions { cookie: false }, &byte)?;
/// assert_eq!(out, [0xA0, 0x00, 0x4A]);
/// let frag = Options::builder().coding(Coding::ByteAligned).fragment(true).build()?;
/// let mut out = Vec::new();
/// write_header(&mut out, Header::WithOptions { cookie: false }, &frag)?;
/// assert_eq!(out, [0xA0, 0x00, 0x48, 0x70]);
/// // Default options with an options document: <header/> is the bits 0 (SE header) 11 (EE).
/// let mut out = Vec::new();
/// write_header(&mut out, Header::WithOptions { cookie: false }, &Options::default())?;
/// assert_eq!(out, [0xA0, 0b0110_0000]);
/// // schemaId "a": SE(header) 0, SE(common) 01, SE(schemaId) 10, CH 0 (xsi:nil
/// // would be 1), the literal's length + 2 and 'a'; common's EE (no bits), header's EE 1.
/// let sid = Options::builder().schema_id(exi::SchemaId::Id("a".into())).build()?;
/// let mut out = Vec::new();
/// write_header(&mut out, Header::WithOptions { cookie: false }, &sid)?;
/// assert_eq!(out, [0xA0, 0b0011_0000, 0b0000_1101, 0b1000_0110]);
/// # Ok::<(), exi::Error>(())
/// ```
///
/// Every option survives a round trip:
///
/// ```
/// use exi::header::{write_header, parse_header, Header};
/// use exi::{Options, Coding, Preserve, SchemaId, Limits};
/// let all = [
///     Options::builder().coding(Coding::ByteAligned).strict(true).schema_id(SchemaId::Nil).build()?,
///     Options::builder().coding(Coding::ByteAligned).schema_id(SchemaId::BuiltinTypes).build()?,
///     Options::builder().coding(Coding::Compression).block_size(1).build()?,
///     Options::builder().coding(Coding::PreCompression).value_max_length(Some(0)).build()?,
///     Options::builder().coding(Coding::ByteAligned).preserve(Preserve::all()).self_contained(true)
///         .value_partition_capacity(Some(u32::MAX)).schema_id(SchemaId::Id("urn:x:é".into())).build()?,
/// ];
/// for o in all {
///     let mut out = Vec::new();
///     write_header(&mut out, Header::WithOptions { cookie: true }, &o)?;
///     assert_eq!(parse_header(&out, &Limits::new())?.unwrap().options, Some(o));
/// }
/// # Ok::<(), exi::Error>(())
/// ```
pub fn write_header<S: Sink>(
    sink: &mut S,
    h: Header,
    opts: &Options,
) -> Result<()> {
    let mut e = BitEncoder::new(sink);
    write_header_bits(&mut e, h, opts)?;
    // A sink takes whole octets, so the last bits are padded here even
    // for a bit-packed body; the writer continues a bit-packed body in
    // the same octet instead.
    e.align()
}

/// The header's bits, without the padding: the writer of a bit-packed
/// body continues in the same octet.
pub(crate) fn write_header_bits<E: Encoder>(
    e: &mut E,
    h: Header,
    opts: &Options,
) -> Result<()> {
    let (cookie, with_options) = match h {
        Header::WithOptions { cookie } => (cookie, true),
        Header::Bare { cookie } => (cookie, false),
    };
    #[cfg(all(feature = "bare-header-only", not(feature = "header-options")))]
    {
        let _ = opts;
        if with_options {
            return Err(unsupported("options documents are disabled"));
        }
    }
    if cookie {
        e.octets(S, COOKIE)?;
    }
    // A final version, EXI 1.0: the other fields are 0.
    let octet = if with_options { EXI | OPTIONS } else { EXI };
    e.nbit(S, octet.into(), 8)?;
    #[cfg(any(not(feature = "bare-header-only"), feature = "header-options"))]
    if with_options {
        options_doc::write(e, opts, None)?;
    }
    Ok(())
}
