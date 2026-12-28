// src/header/read.rs
//
// Reading a header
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
use super::{
    COOKIE, EXI, OPTIONS, PREVIEW, S, Sniff, VERSION, header_err, sniff,
    unsupported,
};
use crate::coding::Decoder;
use crate::coding::bits::BitDecoder;
use crate::options::Coding;
use crate::{Error, ErrorKind, Limits, Options, Result};

/// A header that was read.
///
/// ```
/// use exi::header::{parse_header, write_header};
/// use exi::{Coding, Header, Limits, Options};
/// let opts = Options::builder().coding(Coding::ByteAligned).build()?;
/// let mut out = Vec::new();
/// write_header(&mut out, Header::WithOptions { cookie: true }, &opts)?;
/// let h = parse_header(&out, &Limits::new())?.unwrap();
/// assert!(h.cookie);
/// assert_eq!(h.options, Some(opts));
/// assert_eq!(h.body_offset_bits, 8 * out.len() as u64);
/// # Ok::<(), exi::Error>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedHeader {
    pub cookie: bool,
    /// `None` when the header carried no options.
    pub options: Option<Options>,
    /// Where the body starts, in bits from the start of the input: a
    /// multiple of 8 unless the body is bit-packed.
    pub body_offset_bits: u64,
}

/// Reads a header from the start of `input`. Returns `Ok(None)` when
/// `input` ends before the header does; call again with more input.
///
/// When the header has no options, padding cannot be known from the
/// header alone: the body offset assumes a byte-aligned body (the
/// reader corrects it once it knows the options).
///
/// # Errors
///
/// As in the module's "Rules for readers".
///
/// ```
/// use exi::header::parse_header;
/// use exi::{Limits, Coding};
/// let l = Limits::new();
/// let h = parse_header(&[0x80], &l)?.unwrap();
/// assert_eq!((h.cookie, h.options.is_none(), h.body_offset_bits), (false, true, 8));
/// let h = parse_header(b"$EXI\x80", &l)?.unwrap();
/// assert_eq!((h.cookie, h.body_offset_bits), (true, 40));
/// // Options: byte-aligned. Bits after 0xA0: 0 00 00 000 0 100 10 10 (see the grammar).
/// let h = parse_header(&[0xA0, 0x00, 0x4A], &l)?.unwrap();
/// assert_eq!(h.options.unwrap().coding(), Coding::ByteAligned);
/// assert_eq!(h.body_offset_bits, 24);
/// // Options: byte-aligned and fragment; 20 bits, padded to 24.
/// let h = parse_header(&[0xA0, 0x00, 0x48, 0x70], &l)?.unwrap();
/// let o = h.options.unwrap();
/// assert!(o.fragment() && o.coding() == Coding::ByteAligned);
/// assert_eq!(h.body_offset_bits, 32);
/// // Too short: ask for more.
/// assert_eq!(parse_header(&[], &l)?, None);
/// assert_eq!(parse_header(b"$EX", &l)?, None);
/// assert_eq!(parse_header(&[0xA0, 0x00], &l)?, None);
/// # Ok::<(), exi::Error>(())
/// ```
///
/// Malformed headers:
///
/// ```
/// use exi::header::parse_header;
/// use exi::{Limits, ErrorKind};
/// let l = Limits::new();
/// let kind = |b: &[u8]| parse_header(b, &l).unwrap_err().kind();
/// assert_eq!(kind(&[0x00]), ErrorKind::Header);          // distinguishing bits 00
/// assert_eq!(kind(&[0xC0]), ErrorKind::Header);          // distinguishing bits 11
/// assert_eq!(kind(&[0x90]), ErrorKind::Header);          // preview version
/// assert_eq!(kind(&[0x81]), ErrorKind::Unsupported);     // version 2
/// assert_eq!(kind(&[0x8F, 0x00]), ErrorKind::Unsupported); // version 16: 1111 then 0000
/// assert_eq!(kind(b"$EXJ\x80"), ErrorKind::Header);      // not a cookie, not 10
/// ```
pub fn parse_header(
    input: &[u8],
    limits: &Limits,
) -> Result<Option<ParsedHeader>> {
    parse_header_split(input, &[], limits)
}

/// Reads a header across the two slices of an input ring.
pub(crate) fn parse_header_split(
    first: &[u8],
    second: &[u8],
    limits: &Limits,
) -> Result<Option<ParsedHeader>> {
    #[cfg(all(feature = "bare-header-only", not(feature = "header-options")))]
    let _ = limits;
    let mut prefix = [0; COOKIE.len()];
    let sniffed = if first.len() >= prefix.len() || second.is_empty() {
        sniff(first)
    } else {
        let tail = second.len().min(prefix.len() - first.len());
        let len = first.len() + tail;
        prefix[..first.len()].copy_from_slice(first);
        prefix[first.len()..len].copy_from_slice(&second[..tail]);
        sniff(&prefix[..len])
    };
    let cookie = match sniffed {
        Sniff::NeedMoreData => return Ok(None),
        Sniff::NotExi => {
            return Err(header_err(
                "not an EXI stream: distinguishing bits are not 10",
            ));
        }
        Sniff::Exi { cookie } => cookie,
    };
    let start = if cookie { 32 } else { 0 };
    let mut d = BitDecoder::split(first, second, start);
    let result = (|| -> Result<ParsedHeader> {
        let octet = d.nbit(S, 8)? as u8;
        if octet & (0b11 << 6) != EXI {
            return Err(header_err("distinguishing bits are not 10"));
        }
        let has_options = octet & OPTIONS != 0;
        if octet & PREVIEW != 0 {
            return Err(header_err("preview version"));
        }
        let mut group = u32::from(octet & VERSION);
        let mut version = 1 + group;
        while group == 15 {
            group = d.nbit(S, 4)?;
            version = version.saturating_add(group);
        }
        if version != 1 {
            return Err(unsupported("EXI version other than 1"));
        }
        #[cfg(all(
            feature = "bare-header-only",
            not(feature = "header-options")
        ))]
        let options: Option<Options> = {
            if has_options {
                return Err(unsupported("options documents are disabled"));
            }
            None
        };
        #[cfg(any(
            not(feature = "bare-header-only"),
            feature = "header-options"
        ))]
        let doc_start = d.bit_position();
        #[cfg(any(
            not(feature = "bare-header-only"),
            feature = "header-options"
        ))]
        let options = if has_options {
            let o = options_doc::read(&mut d, limits, None)?;
            if (d.bit_position() - doc_start).div_ceil(8)
                > limits.get_max_options_bytes() as u64
            {
                return Err(Error::new(
                    ErrorKind::Limit,
                    "options document longer than max_options_bytes",
                ));
            }
            Some(o)
        } else {
            None
        };
        let mut offset = d.bit_position();
        if options.as_ref().is_none_or(|o| o.coding() != Coding::BitPacked) {
            offset = offset.div_ceil(8) * 8;
            if offset > 8 * (first.len() + second.len()) as u64 {
                return Err(Error::new(
                    ErrorKind::Truncated,
                    "input ends inside the header padding",
                ));
            }
        }
        Ok(ParsedHeader { cookie, options, body_offset_bits: offset })
    })();
    match result {
        Ok(h) => Ok(Some(h)),
        Err(e) if e.kind() == ErrorKind::Truncated => Ok(None),
        Err(e) => Err(e),
    }
}
