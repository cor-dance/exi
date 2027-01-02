// tests/profile.rs
//
// W3C EXI Profile (REC-exi-profile-20140909) tests
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
#![cfg(feature = "profile")]

use exi::grammar::GrammarSet;
use exi::header::{parse_header, write_header};
use exi::strings::{GlobalConfig, GlobalStrings};
#[cfg(any(feature = "exig", feature = "xsd", feature = "json"))]
use exi::SchemaId;
use exi::{
    Coding, ErrorKind, Event, EventSink, ExiProfile, Header, Limits, Name, Options, OwnedEvent,
    Reader, ReaderConfig, Value, Writer, WriterConfig,
};

fn decode_events(bytes: &[u8], set: &GrammarSet, opts: Option<Options>) -> Vec<OwnedEvent> {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let g = set.attach(&strings).unwrap();
    let mut cfg = ReaderConfig::new(&g);
    if let Some(o) = opts {
        cfg = cfg.options(o);
    }
    let mut r: Reader = Reader::new(cfg).unwrap();
    r.feed(bytes);
    r.end_input();
    let mut out = Vec::new();
    exi::transcode(&mut r, &mut out).unwrap();
    out
}

#[test]
fn header_profile_roundtrip_and_exificient_bytes() {
    let cases = [
        ExiProfile::restrictive(),
        ExiProfile { local_value_partitions: false, ..ExiProfile::unbounded() },
        ExiProfile { max_builtin_grammars: Some(2), max_builtin_productions: Some(5), ..ExiProfile::unbounded() },
        ExiProfile { local_value_partitions: false, max_builtin_grammars: Some(0), ..ExiProfile::unbounded() },
        ExiProfile { max_builtin_productions: Some(3), ..ExiProfile::unbounded() },
    ];
    for p in cases {
        let opts = Options::builder()
            .coding(Coding::ByteAligned)
            .value_max_length(Some(16))
            .value_partition_capacity(Some(64))
            .profile(p)
            .build()
            .unwrap();
        let mut buf = Vec::new();
        write_header(&mut buf, Header::WithOptions { cookie: false }, &opts).unwrap();
        let parsed = parse_header(&buf, &Limits::new()).unwrap().unwrap();
        assert_eq!(parsed.options.unwrap(), opts);
    }

    // Exact byte prefix match against EXIficient 1.0.7 INCLUDE_PROFILE_VALUES output
    // for restrictive (1.1), local_only (0.0), g2_p5 (-3.6), g0_p_unb (+1.0), g_unb_p3 (-0.4).
    let exificient_prefixes: &[(ExiProfile, &str)] = &[
        (ExiProfile::restrictive(), "a005a04e0b00c004c020"),
        (
            ExiProfile { local_value_partitions: false, ..ExiProfile::unbounded() },
            "a005a04e0b00c004c000",
        ),
        (
            ExiProfile { max_builtin_grammars: Some(2), max_builtin_productions: Some(5), ..ExiProfile::unbounded() },
            "a005a04e0b00c004e060",
        ),
    ];
    for (p, hex_prefix) in exificient_prefixes {
        let opts = Options::builder().profile(*p).build().unwrap();
        let mut buf = Vec::new();
        write_header(&mut buf, Header::WithOptions { cookie: false }, &opts).unwrap();
        let got_hex: String = buf.iter().map(|b| format!("{b:02x}")).collect();
        assert!(
            got_hex.starts_with(hex_prefix),
            "profile {p:?}: got {got_hex}, expected prefix {hex_prefix}"
        );
    }
}

#[test]
fn header_unbounded_profile_omits_exi_p() {
    let opts = Options::builder()
        .profile(ExiProfile::unbounded())
        .build()
        .unwrap();
    let mut buf = Vec::new();
    write_header(&mut buf, Header::WithOptions { cookie: false }, &opts).unwrap();
    // Same as default options header: 0xa0 0x60 (no <exi:p> emitted)
    assert_eq!(buf.len(), 2);
}

#[test]
fn schemaless_rejects_grammar_capping_allows_local_value_off() {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let set = GrammarSet::schemaless();
    let g = set.attach(&strings).unwrap();

    // localValuePartitions = false is allowed on schema-less streams
    let opts_ok = Options::builder()
        .coding(Coding::ByteAligned)
        .value_partition_capacity(Some(16))
        .profile(ExiProfile { local_value_partitions: false, ..ExiProfile::unbounded() })
        .build()
        .unwrap();
    let mut w = Writer::new(Vec::new(), WriterConfig::new(opts_ok.clone(), &g)).unwrap();
    w.event(&Event::StartDocument).unwrap();
    w.event(&Event::StartElement(Name::local("a"))).unwrap();
    w.event(&Event::Characters(Value::Str("hi"))).unwrap();
    w.event(&Event::EndElement(Name::local("a"))).unwrap();
    w.event(&Event::EndDocument).unwrap();
    let evs = decode_events(&w.into_sink(), &set, Some(opts_ok));
    assert!(evs.iter().any(|e| matches!(e, OwnedEvent::Characters(v) if v == &exi::OwnedValue::Str("hi".into()))));

    // Grammar capping requires schema-informed grammars
    let opts_bad = Options::builder()
        .coding(Coding::ByteAligned)
        .profile(ExiProfile { max_builtin_grammars: Some(0), ..ExiProfile::unbounded() })
        .build()
        .unwrap();
    let err = Writer::new(Vec::new(), WriterConfig::new(opts_bad, &g))
        .err()
        .expect("should reject grammar capping on schema-less stream");
    assert_eq!(err.kind(), ErrorKind::Schema);
}

#[test]
fn local_value_partitions_off_still_decodes_global_hits() {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let set = GrammarSet::schemaless();
    let g = set.attach(&strings).unwrap();

    let opts = Options::builder()
        .coding(Coding::ByteAligned)
        .value_partition_capacity(Some(16))
        .profile(ExiProfile { local_value_partitions: false, ..ExiProfile::unbounded() })
        .build()
        .unwrap();
    let mut w = Writer::new(Vec::new(), WriterConfig::new(opts.clone(), &g)).unwrap();
    w.event(&Event::StartDocument).unwrap();
    w.event(&Event::StartElement(Name::local("root"))).unwrap();
    for _ in 0..4 {
        w.event(&Event::StartElement(Name::local("item"))).unwrap();
        w.event(&Event::Characters(Value::Str("repeated-value"))).unwrap();
        w.event(&Event::EndElement(Name::local("item"))).unwrap();
    }
    w.event(&Event::EndElement(Name::local("root"))).unwrap();
    w.event(&Event::EndDocument).unwrap();
    let bytes = w.into_sink();

    let evs = decode_events(&bytes, &set, Some(opts));
    let count = evs
        .iter()
        .filter(|e| matches!(e, OwnedEvent::Characters(v) if v == &exi::OwnedValue::Str("repeated-value".into())))
        .count();
    assert_eq!(count, 4);
}

#[cfg(any(feature = "exig", feature = "xsd"))]
#[test]
fn max_builtin_grammars_zero_roundtrips_and_is_exi10_compatible() {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let set = GrammarSet::builtin_types().unwrap();
    let g = set.attach(&strings).unwrap();

    let profile_opts = Options::builder()
        .coding(Coding::ByteAligned)
        .schema_id(SchemaId::BuiltinTypes)
        .value_partition_capacity(Some(0))
        .profile(ExiProfile::restrictive())
        .build()
        .unwrap();

    let mut w = Writer::new(
        Vec::new(),
        WriterConfig::new(profile_opts.clone(), &g).header(Header::Bare { cookie: false }),
    )
    .unwrap();
    w.event(&Event::StartDocument).unwrap();
    w.event(&Event::StartElement(Name::local("root"))).unwrap();
    for tag in ["a", "b", "c", "a", "d"] {
        w.event(&Event::StartElement(Name::local(tag))).unwrap();
        w.event(&Event::Characters(Value::Str("val"))).unwrap();
        w.event(&Event::EndElement(Name::local(tag))).unwrap();
    }
    w.event(&Event::EndElement(Name::local("root"))).unwrap();
    w.event(&Event::EndDocument).unwrap();
    let bytes = w.into_sink();

    // Decode with EXI Profile reader
    let evs_profile = decode_events(&bytes, &set, Some(profile_opts));
    assert_eq!(evs_profile.iter().filter(|e| matches!(e, OwnedEvent::StartElement(_))).count(), 6);

    // Decode with plain EXI 1.0 reader (no profile set) — proves wire compatibility!
    let plain_opts = Options::builder()
        .coding(Coding::ByteAligned)
        .schema_id(SchemaId::BuiltinTypes)
        .value_partition_capacity(Some(0))
        .build()
        .unwrap();
    let evs_plain = decode_events(&bytes, &set, Some(plain_opts));
    assert_eq!(evs_profile, evs_plain);
}

#[cfg(any(feature = "exig", feature = "xsd"))]
#[test]
fn max_builtin_grammars_partial_cap_and_productions_cap() {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let set = GrammarSet::builtin_types().unwrap();
    let g = set.attach(&strings).unwrap();

    let opts = Options::builder()
        .coding(Coding::ByteAligned)
        .schema_id(SchemaId::BuiltinTypes)
        .profile(
            ExiProfile { max_builtin_grammars: Some(2), max_builtin_productions: Some(4), ..ExiProfile::unbounded() },
        )
        .build()
        .unwrap();

    let mut w = Writer::new(Vec::new(), WriterConfig::new(opts.clone(), &g)).unwrap();
    w.event(&Event::StartDocument).unwrap();
    w.event(&Event::StartElement(Name::local("root"))).unwrap();
    for i in 0..8 {
        let name = format!("el{i}");
        w.event(&Event::StartElement(Name::local(&name))).unwrap();
        w.event(&Event::Characters(Value::Str("x"))).unwrap();
        w.event(&Event::EndElement(Name::local(&name))).unwrap();
    }
    w.event(&Event::EndElement(Name::local("root"))).unwrap();
    w.event(&Event::EndDocument).unwrap();
    let bytes = w.into_sink();

    let evs = decode_events(&bytes, &set, Some(opts));
    assert_eq!(evs.iter().filter(|e| matches!(e, OwnedEvent::StartElement(_))).count(), 9);
}

#[cfg(feature = "json")]
#[test]
fn exi4json_with_restrictive_profile() {
    let opts = Options::builder()
        .coding(Coding::ByteAligned)
        .strict(true)
        .schema_id(SchemaId::Id(exi::json::SCHEMA_ID.into()))
        .value_partition_capacity(Some(0))
        .profile(ExiProfile::restrictive())
        .build()
        .unwrap();

    let json = r#"{"k1":"v1","k2":42,"k3":true,"k4":null,"k5":[1,2,3]}"#;
    let exi = exi::json::to_exi_with(json, opts.clone(), Header::Bare { cookie: false }).unwrap();
    let out = exi::json::from_exi_with(&exi, Some(opts)).unwrap();
    assert_eq!(out, json);
}

/// Small documents of repeating elements, attributes and text.
#[cfg(all(feature = "xml", any(feature = "exig", feature = "xsd")))]
fn small_document(seed: &mut u32, depth: u32, out: &mut String) {
    let mut pick = |n: u32| {
        *seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (*seed >> 16) % n
    };
    let name = ["a", "b", "c"][pick(3) as usize];
    let (attrs, children) = (pick(4), pick(5));
    out.push_str(&format!("<{name}"));
    if attrs & 1 != 0 {
        out.push_str(" p=\"1\"");
    }
    if attrs & 2 != 0 {
        out.push_str(" q=\"2\"");
    }
    out.push('>');
    for i in 0..children {
        if *seed & (1 << 20) == 0 {
            out.push_str("text");
        }
        if depth < 4 {
            small_document(seed, depth + 1, out);
        }
        out.push_str(if i % 2 == 0 { "" } else { "<!--c-->" });
    }
    out.push_str(&format!("</{name}>"));
}

/// Productions past the limit are not stored, but still count in the
/// event codes (§3.1): a reader with the profile and an EXI 1.0 reader
/// without it read the same events.
#[cfg(all(feature = "xml", any(feature = "exig", feature = "xsd")))]
#[test]
fn production_limits_keep_event_codes() {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let set = GrammarSet::builtin_types().unwrap();
    let g = set.attach(&strings).unwrap();
    let mut seed = 1;
    for round in 0..400 {
        let mut xml = String::new();
        small_document(&mut seed, 0, &mut xml);
        let grammars = [None, Some(1), Some(2)][round % 3];
        let productions = Some(round as u32 % 13);
        let options = || {
            Options::builder()
                .coding(Coding::ByteAligned)
                .preserve(exi::Preserve::COMMENTS)
                .schema_id(SchemaId::BuiltinTypes)
        };
        let profile = ExiProfile {
            max_builtin_grammars: grammars,
            max_builtin_productions: productions,
            ..ExiProfile::unbounded()
        };
        let limited = options().profile(profile).build().unwrap();
        let config = WriterConfig::new(limited.clone(), &g).header(Header::Bare { cookie: false });
        let mut w = Writer::new(Vec::new(), config).unwrap();
        let mut x: exi::xml::XmlReader =
            exi::xml::XmlReader::new(exi::xml::XmlConfig::new(), &g);
        assert_eq!(x.feed(xml.as_bytes()), xml.len());
        x.end_input();
        exi::transcode(&mut x, &mut w).unwrap();
        let bytes = w.into_sink();
        let events = decode_events(&bytes, &set, Some(limited));
        let plain = decode_events(&bytes, &set, Some(options().build().unwrap()));
        assert_eq!(events, plain, "{xml} {profile:?}");
        let starts = events.iter().filter(|e| matches!(e, OwnedEvent::StartElement(_))).count();
        assert_eq!(starts, xml.matches("</").count());
    }
}

/// Past the production limit an encoder may leave out `xsi:type`.
#[cfg(any(feature = "exig", feature = "xsd"))]
#[test]
fn production_limit_does_not_require_xsi_type() {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let set = GrammarSet::builtin_types().unwrap();
    let g = set.attach(&strings).unwrap();
    let options = || Options::builder().coding(Coding::ByteAligned).schema_id(SchemaId::BuiltinTypes);
    // No name or kind of event repeats, so no learned code is used.
    let config = WriterConfig::new(options().build().unwrap(), &g).header(Header::Bare { cookie: false });
    let mut w = Writer::new(Vec::new(), config).unwrap();
    w.start_element("r").unwrap();
    w.start_element("x").unwrap();
    w.text("t").unwrap();
    w.end_element().unwrap();
    w.start_element("y").unwrap();
    w.end_element().unwrap();
    w.end_element().unwrap();
    w.end_document().unwrap();
    let bytes = w.into_sink();
    let none = ExiProfile { max_builtin_productions: Some(0), ..ExiProfile::unbounded() };
    let limited = options().profile(none).build().unwrap();
    assert_eq!(
        decode_events(&bytes, &set, Some(limited)),
        decode_events(&bytes, &set, Some(options().build().unwrap())),
    );
}

/// The third `y` would use a learned code. A reader with the profile
/// has no such production.
#[cfg(any(feature = "exig", feature = "xsd"))]
#[test]
fn learned_codes_past_the_limit_are_errors() {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let set = GrammarSet::builtin_types().unwrap();
    let g = set.attach(&strings).unwrap();
    let options = || Options::builder().coding(Coding::ByteAligned).schema_id(SchemaId::BuiltinTypes);
    let config = WriterConfig::new(options().build().unwrap(), &g).header(Header::Bare { cookie: false });
    let mut w = Writer::new(Vec::new(), config).unwrap();
    w.start_element("r").unwrap();
    for _ in 0..3 {
        w.start_element("y").unwrap();
        w.end_element().unwrap();
    }
    w.end_element().unwrap();
    w.end_document().unwrap();
    let bytes = w.into_sink();
    let one = ExiProfile { max_builtin_productions: Some(1), ..ExiProfile::unbounded() };
    let config = ReaderConfig::new(&g).options(options().profile(one).build().unwrap());
    let mut r: Reader = Reader::new(config).unwrap();
    let e = r.decode_all(&bytes, &mut Vec::<OwnedEvent>::new()).unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Grammar);
}

/// A complete tag is the same as one event for each attribute: a capped
/// element gets an `xsi:type` only when the tag has none.
#[cfg(feature = "xsd")]
#[test]
fn a_complete_tag_has_one_xsi_type() -> exi::Result<()> {
    let strings = GlobalStrings::new(GlobalConfig::new())?;
    let set = GrammarSet::from_xsd(
        br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"><xs:element name="x"/></xs:schema>"#,
    )?;
    let g = set.attach(&strings)?;
    let xsi = "http://www.w3.org/2001/XMLSchema-instance";
    let any = Name::new("http://www.w3.org/2001/XMLSchema", "anyType");
    let attrs = [
        (Name::new(xsi, "type"), Value::QName(any)),
        (Name::local("a"), Value::Str("1")),
    ];
    for attrs in [&attrs[..], &attrs[1..]] {
        let encode = |whole: bool| -> exi::Result<Vec<u8>> {
            let opts = Options::builder()
                .profile(ExiProfile::restrictive())
                .build()?;
            let mut w = Writer::new(Vec::new(), WriterConfig::new(opts, &g))?;
            if whole {
                w.write_tag(Name::local("r"), &[], attrs)?;
            } else {
                w.start_element("r")?;
                for (n, v) in attrs {
                    w.attribute(*n, *v)?;
                }
            }
            w.end_element()?;
            w.end_document()?;
            Ok(w.into_sink())
        };
        assert_eq!(encode(true)?, encode(false)?);
    }
    Ok(())
}
