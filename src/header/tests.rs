// src/header/tests.rs
//
// Tests of the header codec
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use super::*;
use crate::options::Coding;
use crate::{ErrorKind, Limits, Options, Result};

#[cfg(all(feature = "bare-header-only", not(feature = "header-options")))]
#[test]
fn bare_build_rejects_options_without_writing() -> Result<()> {
    let opts = Options::builder().coding(Coding::ByteAligned).build()?;
    let mut bytes = alloc::vec::Vec::new();
    let error =
        write_header(&mut bytes, Header::WithOptions { cookie: true }, &opts)
            .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unsupported);
    assert!(bytes.is_empty());
    let limits = Limits::new();
    assert_eq!(
        parse_header(&[0xA0], &limits).unwrap_err().kind(),
        ErrorKind::Unsupported
    );
    for cookie in [false, true] {
        bytes.clear();
        write_header(&mut bytes, Header::Bare { cookie }, &opts)?;
        let h = parse_header(&bytes, &limits)?.unwrap();
        assert_eq!(h.cookie, cookie);
        assert!(h.options.is_none());
        assert_eq!(h.body_offset_bits as usize, bytes.len() * 8);
    }
    Ok(())
}

#[cfg(any(not(feature = "bare-header-only"), feature = "header-options"))]
#[test]
fn header_can_wrap_at_any_octet() -> Result<()> {
    use crate::options::SchemaId;

    let limits = Limits::new();
    let opts = Options::builder()
        .coding(Coding::ByteAligned)
        .schema_id(SchemaId::Id("urn:example:wrapped".into()))
        .build()?;
    let mut bytes = alloc::vec::Vec::new();
    write_header(&mut bytes, Header::WithOptions { cookie: true }, &opts)?;
    let header_len = bytes.len();
    bytes.extend_from_slice(&[0xFF; 256]);
    let expected = parse_header(&bytes, &limits)?.unwrap();
    assert_eq!(expected.options, Some(opts));
    for end in 0..=header_len {
        let parsed = parse_header(&bytes[..end], &limits)?;
        assert_eq!(parsed.is_some(), end == header_len);
        for split in 0..=end {
            assert_eq!(
                parse_header_split(
                    &bytes[..split],
                    &bytes[split..end],
                    &limits
                )?,
                parsed,
            );
        }
    }
    for split in 0..=bytes.len() {
        assert_eq!(
            parse_header_split(&bytes[..split], &bytes[split..], &limits)?,
            Some(expected.clone()),
        );
    }
    assert_eq!(
        parse_header_split(b"$E", b"XJ", &limits).unwrap_err().kind(),
        ErrorKind::Header,
    );
    Ok(())
}
