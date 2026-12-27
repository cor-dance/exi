// tests/json.rs
//
// EXI for JSON (W3C Working Group Note 26 July 2018) tests
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
#![cfg(feature = "json")]

#[cfg(feature = "bit-packed")]
use exi::json::to_exi;
use exi::json::{
    JsonWriter, NS, SCHEMA_ID, escape_key, from_exi, from_exi_with, grammars,
    to_exi_with, unescape_key,
};
use exi::strings::{GlobalConfig, GlobalStrings};
use exi::{
    Coding, ErrorKind, Event, EventSink, Float, Header, Name, Options,
    SchemaId, Value, Writer, WriterConfig,
};

fn byte_opts() -> Options {
    Options::builder()
        .coding(Coding::ByteAligned)
        .strict(true)
        .schema_id(SchemaId::Id(SCHEMA_ID.into()))
        .build()
        .unwrap()
}

/// The EXI of JSON text: the same for texts with the same value.
fn canonical(json: &str) -> Vec<u8> {
    to_exi_with(json, byte_opts(), Header::Bare { cookie: false }).unwrap()
}

// ---------------------------------------------------------------------------
// 1. Grammar equivalence against schemas/exi4json.xsd
// ---------------------------------------------------------------------------

#[cfg(feature = "xsd")]
#[test]
fn grammars_match_xsd() {
    let xsd = std::fs::read_to_string("schemas/exi4json.xsd").unwrap();
    let from_xsd = exi::grammar::GrammarSet::from_xsd(xsd.as_bytes()).unwrap();
    let built = grammars();

    assert!(built.is_schema_informed());
    assert!(from_xsd.is_schema_informed());

    let input = std::fs::read_to_string("fixtures/input/json/types.json").unwrap();
    let opts = byte_opts();

    let encode_with_set = |set: &exi::grammar::GrammarSet| {
        let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
        let g = set.attach(&strings).unwrap();
        let mut w = Writer::new(Vec::new(), WriterConfig::new(opts.clone(), &g)).unwrap();
        exi::json::encode_json(&input, &mut w).unwrap();
        w.into_sink()
    };

    assert_eq!(encode_with_set(&built), encode_with_set(&from_xsd));
}

// ---------------------------------------------------------------------------
// 2. EXIficient-for-JSON interoperability fixtures
// ---------------------------------------------------------------------------

#[cfg(feature = "bit-packed")]
const FIXTURES: &[&str] = &[
    "example1",
    "glossary",
    "example3",
    "escaping",
    "types",
    "top_array",
    "top_primitive",
];

#[cfg(feature = "bit-packed")]
#[test]
fn exificient_json_bit_packed_interop() {
    for name in FIXTURES {
        let input = std::fs::read_to_string(format!("fixtures/input/json/{name}.json")).unwrap();
        let expected = std::fs::read(format!("fixtures/exificient/json/{name}.exi")).unwrap();

        let decoded = from_exi(&expected).unwrap_or_else(|e| panic!("{name}: decode failed: {e}"));
        assert_eq!(
            canonical(&decoded),
            canonical(&input),
            "{name}: decoded JSON mismatch"
        );

        let encoded = to_exi(&input).unwrap_or_else(|e| panic!("{name}: encode failed: {e}"));
        assert_eq!(
            encoded, expected,
            "{name}: encoded EXI bytes differ from EXIficient-for-JSON"
        );
    }
}

#[test]
fn exificient_json_byte_aligned_interop() {
    for name in ["example1", "escaping"] {
        let input = std::fs::read_to_string(format!("fixtures/input/json/{name}.json")).unwrap();
        let expected =
            std::fs::read(format!("fixtures/exificient/json/{name}-byte.exi")).unwrap();
        let opts = byte_opts();

        let decoded = from_exi_with(&expected, Some(opts.clone()))
            .unwrap_or_else(|e| panic!("{name}-byte: decode failed: {e}"));
        assert_eq!(
            canonical(&decoded),
            canonical(&input),
            "{name}-byte: decoded JSON mismatch"
        );

        let encoded = to_exi_with(&input, opts, Header::Bare { cookie: false })
            .unwrap_or_else(|e| panic!("{name}-byte: encode failed: {e}"));
        assert_eq!(
            encoded, expected,
            "{name}-byte: encoded EXI bytes differ from EXIficient-for-JSON"
        );
    }
}

#[cfg(feature = "bit-packed")]
#[test]
fn exificient_json_with_options_interop() {
    for name in ["example1", "escaping"] {
        let input = std::fs::read_to_string(format!("fixtures/input/json/{name}.json")).unwrap();
        let expected =
            std::fs::read(format!("fixtures/exificient/json/{name}-options.exi")).unwrap();

        let decoded =
            from_exi(&expected).unwrap_or_else(|e| panic!("{name}-options: decode failed: {e}"));
        assert_eq!(
            canonical(&decoded),
            canonical(&input),
            "{name}-options: decoded JSON mismatch"
        );

        let opts = Options::builder().strict(true).build().unwrap();
        let encoded = to_exi_with(&input, opts, Header::WithOptions { cookie: false })
            .unwrap_or_else(|e| panic!("{name}-options: encode failed: {e}"));
        assert_eq!(
            encoded, expected,
            "{name}-options: encoded EXI bytes differ from EXIficient-for-JSON"
        );
    }
}

// ---------------------------------------------------------------------------
// 3. Key-name escaping & unescaping (§3.1.1)
// ---------------------------------------------------------------------------

#[test]
fn key_escaping_rules() {
    let cases = [
        ("map", "_.map"),
        ("array", "_.array"),
        ("string", "_.string"),
        ("number", "_.number"),
        ("boolean", "_.boolean"),
        ("null", "_.null"),
        ("other", "_.other"),
        ("", "_."),
        ("a_b", "a_95.b"),
        ("_x", "_95.x"),
        ("1 key", "_49._32.key"),
        ("a number", "a_32.number"),
        ("a:b", "a_58.b"),
        ("plain-key.1", "plain-key.1"),
        ("café", "café"),
        ("😀", "😀"),
    ];
    for (raw, escaped) in cases {
        assert_eq!(escape_key(raw), escaped, "escape_key({raw:?})");
        assert_eq!(
            unescape_key(escaped).unwrap(),
            raw,
            "unescape_key({escaped:?})"
        );
    }

    // Malformed escapes must be rejected
    for bad in ["_abc", "_9999999999999.", "_1114112.", "_55296.", "_.", "_"] {
        if bad == "_." {
            // "_." is the valid empty-key escape
            assert_eq!(unescape_key(bad).unwrap(), "");
            continue;
        }
        assert!(
            unescape_key(bad).is_err(),
            "unescape_key({bad:?}) should fail"
        );
    }
}

// ---------------------------------------------------------------------------
// 4. All 6 j:other subtypes on decode (§3.3-3.4)
// ---------------------------------------------------------------------------

#[test]
fn decode_other_subtypes() {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let set = grammars();
    let g = set.attach(&strings).unwrap();
    let opts = byte_opts();
    let mut w = Writer::new(Vec::new(), WriterConfig::new(opts.clone(), &g)).unwrap();

    let j = |local| Name::new(NS, local);
    w.event(&Event::StartDocument).unwrap();
    w.event(&Event::StartElement(j("array"))).unwrap();

    let items: &[(&str, Value<'_>)] = &[
        ("base64Binary", Value::Binary(b"hi!", exi::BinaryKind::Base64)),
        ("dateTime", Value::Str("2026-12-25T12:00:00Z")),
        ("time", Value::Str("12:34:56Z")),
        ("date", Value::Str("2026-12-25")),
        ("integer", Value::Int(42)),
        ("decimal", Value::Decimal(exi::Decimal {
            negative: true,
            integral: 12,
            fraction: 5,
            fraction_digits: 1,
        })),
    ];
    for (tag, val) in items {
        w.event(&Event::StartElement(j("other"))).unwrap();
        w.event(&Event::StartElement(j(tag))).unwrap();
        w.event(&Event::Characters(*val)).unwrap();
        w.event(&Event::EndElement(j(tag))).unwrap();
        w.event(&Event::EndElement(j("other"))).unwrap();
    }

    w.event(&Event::EndElement(j("array"))).unwrap();
    w.event(&Event::EndDocument).unwrap();

    let bytes = w.into_sink();
    let decoded = from_exi_with(&bytes, Some(opts)).unwrap();
    let expected = r#"["aGkh","2026-12-25T12:00:00Z","12:34:56Z","2026-12-25",42,-12.5]"#;
    assert_eq!(canonical(&decoded), canonical(expected));
}

// ---------------------------------------------------------------------------
// 5. Empty string without CH event
// ---------------------------------------------------------------------------

#[test]
fn decode_empty_string_without_ch() {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let set = grammars();
    let g = set.attach(&strings).unwrap();
    let opts = byte_opts();
    let mut w = Writer::new(Vec::new(), WriterConfig::new(opts.clone(), &g)).unwrap();

    let j = |local| Name::new(NS, local);
    w.event(&Event::StartDocument).unwrap();
    w.event(&Event::StartElement(j("string"))).unwrap();
    w.event(&Event::EndElement(j("string"))).unwrap();
    w.event(&Event::EndDocument).unwrap();

    let bytes = w.into_sink();
    assert_eq!(from_exi_with(&bytes, Some(opts)).unwrap(), r#""""#);
}

// ---------------------------------------------------------------------------
// 6. RFC 8259 JSON parse error cases
// ---------------------------------------------------------------------------

#[test]
fn json_parse_errors() {
    let bad_inputs = [
        "",
        "   ",
        "{,}",
        r#"{"a":1,}"#,
        "[1,2,]",
        "{'a':1}",
        "{a:1}",
        "01",
        "-01",
        "1.",
        "1e",
        "1e+",
        ".5",
        "NaN",
        "Infinity",
        "-Infinity",
        "\"\n\"",
        "\"\x00\"",
        r#""\uD800""#,
        r#""\uDC00""#,
        r#""\uD800a""#,
        r#""\x41""#,
        r#""unterminated"#,
        "{",
        "[1, 2",
        "1 2",
        "true false",
        "tru",
    ];
    for bad in bad_inputs {
        let r = to_exi_with(bad, byte_opts(), Header::Bare { cookie: false });
        assert!(r.is_err(), "expected error for invalid JSON: {bad:?}");
    }

    // Excessive nesting depth
    let deep = format!("{}{}", "[".repeat(300), "]".repeat(300));
    assert!(to_exi_with(&deep, byte_opts(), Header::Bare { cookie: false }).is_err());
}

// ---------------------------------------------------------------------------
// 7. Invalid EXI4JSON stream error cases
// ---------------------------------------------------------------------------

#[test]
fn invalid_exi4json_streams() {
    // Wrong namespace
    {
        let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
        let set = exi::grammar::GrammarSet::schemaless();
        let g = set.attach(&strings).unwrap();
        let opts = Options::builder().coding(Coding::ByteAligned).build().unwrap();
        let mut w = Writer::new(Vec::new(), WriterConfig::new(opts.clone(), &g)).unwrap();
        w.event(&Event::StartDocument).unwrap();
        w.event(&Event::StartElement(Name::new("http://example.com", "map")))
            .unwrap();
        w.event(&Event::EndElement(Name::new("http://example.com", "map")))
            .unwrap();
        w.event(&Event::EndDocument).unwrap();
        let bytes = w.into_sink();
        assert!(from_exi_with(&bytes, Some(opts)).is_err());
    }

    // Non-finite float in j:number
    {
        let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
        let set = grammars();
        let g = set.attach(&strings).unwrap();
        let opts = byte_opts();
        let mut w = Writer::new(Vec::new(), WriterConfig::new(opts.clone(), &g)).unwrap();
        let j = |local| Name::new(NS, local);
        w.event(&Event::StartDocument).unwrap();
        w.event(&Event::StartElement(j("number"))).unwrap();
        w.event(&Event::Characters(Value::Float(exi::Float::NAN)))
            .unwrap();
        w.event(&Event::EndElement(j("number"))).unwrap();
        w.event(&Event::EndDocument).unwrap();
        let bytes = w.into_sink();
        let err = from_exi_with(&bytes, Some(opts)).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Value);
    }

    // Mismatched schemaId in header
    {
        let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
        let set = grammars();
        let g = set.attach(&strings).unwrap();
        let opts = Options::builder()
            .coding(Coding::ByteAligned)
            .strict(true)
            .schema_id(SchemaId::Id("urn:other".into()))
            .build()
            .unwrap();
        let mut w = Writer::new(
            Vec::new(),
            WriterConfig::new(opts, &g).header(Header::WithOptions { cookie: false }),
        )
        .unwrap();
        exi::json::encode_json("null", &mut w).unwrap();
        let bytes = w.into_sink();
        assert_eq!(from_exi(&bytes).unwrap_err().kind(), ErrorKind::Schema);
    }

    // Empty document (JsonWriter rejects StartDocument followed by EndDocument)
    {
        let mut jw = exi::json::JsonWriter::new(Vec::new());
        jw.event(&Event::StartDocument).unwrap();
        assert!(jw.event(&Event::EndDocument).is_err());
    }
}

/// Longer than the reader's input buffer.
#[test]
fn long_streams_decode() {
    let json = format!("[{}]", ["1234.5"; 2_000].join(","));
    let exi = canonical(&json);
    assert!(exi.len() > 8_192);
    assert_eq!(from_exi_with(&exi, Some(byte_opts())).unwrap(), json);
}

/// With `Preserve.lexicalValues` a number is any text. It must not
/// become JSON of the sender's choice.
#[test]
fn number_text_must_be_a_json_number() {
    let set = grammars();
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let g = set.attach(&strings).unwrap();
    let opts = Options::builder()
        .coding(Coding::ByteAligned)
        .preserve(exi::Preserve::LEXICAL_VALUES)
        .schema_id(SchemaId::Id(SCHEMA_ID.into()))
        .build()
        .unwrap();
    let decode = |text: &str| {
        let config = WriterConfig::new(opts.clone(), &g);
        let mut w = Writer::new(Vec::new(), config).unwrap();
        let names = ["map", "user", "number"].map(|n| Name::new(NS, n));
        for name in names {
            w.event(&Event::StartElement(name)).unwrap();
        }
        w.event(&Event::Characters(Value::Str(text))).unwrap();
        for name in names.into_iter().rev() {
            w.event(&Event::EndElement(name)).unwrap();
        }
        w.event(&Event::EndDocument).unwrap();
        from_exi_with(&w.into_sink(), Some(opts.clone()))
    };
    assert_eq!(decode("-1.50e3").unwrap(), r#"{"user":-1.50e3}"#);
    for text in [r#"1,"admin":true"#, "INF", "NaN", "+1", "01", ".5", "", " 1"]
    {
        let e = decode(text).unwrap_err();
        assert_eq!(e.kind(), ErrorKind::Value, "{text}");
    }
}

#[test]
fn other_holds_one_value() {
    let write = |inside: &[&str]| {
        let mut w = exi::json::JsonWriter::new(Vec::new());
        let [map, key, other] =
            ["map", "k", "other"].map(|n| Name::new(NS, n));
        for name in [map, key, other] {
            w.event(&Event::StartElement(name))?;
        }
        for local in inside {
            let name = Name::new(NS, local);
            w.event(&Event::StartElement(name))?;
            w.event(&Event::Characters(Value::Int(1)))?;
            w.event(&Event::EndElement(name))?;
        }
        for name in [other, key, map] {
            w.event(&Event::EndElement(name))?;
        }
        Ok::<_, exi::Error>(w.into_sink())
    };
    assert_eq!(write(&["integer"]).unwrap(), br#"{"k":1}"#);
    assert!(write(&[]).is_err());
    assert!(write(&["integer", "integer"]).is_err());
}

// ---------------------------------------------------------------------------
// 8. ByteAligned round-trip tests (always run)
// ---------------------------------------------------------------------------

#[test]
fn byte_aligned_round_trips() {
    let cases = [
        "null",
        "true",
        "false",
        "0",
        "-0",
        "42",
        "-3.14159",
        "1e20",
        r#""""#,
        r#""hello\nworld""#,
        r#""\uD83D\uDE00""#,
        "{}",
        "[]",
        r#"{"a":{"b":{"c":[1,true,false,null,"x"]}}}"#,
        r#"{"map":{"array":{"string":"ok"}}}"#,
        r#"{"a_b":1,"1st":2,"":3}"#,
    ];
    let opts = byte_opts();
    for input in cases {
        let exi = to_exi_with(input, opts.clone(), Header::Bare { cookie: false }).unwrap();
        let out = from_exi_with(&exi, Some(opts.clone())).unwrap();
        assert_eq!(canonical(&out), canonical(input), "round-trip {input}");
    }
}

/// Numbers come back with every digit, whichever EXI type holds them.
#[test]
fn numbers_are_exact() {
    let round = |json: &str| from_exi_with(&canonical(json), Some(byte_opts())).unwrap();
    let digits = "9".repeat(130);
    for number in [
        "0",
        "-1",
        "0.1",
        "-0.000001",
        "0.30000000000000004",
        "9007199254740993",
        "9223372036854775807",
        "9223372036854775808",
        "-9223372036854775809",
        "100000000000000000000",
        "3.141592653589793238",
        "3.14159265358979323846264338327950288",
        "-0.00000000000000000000000000012345678901234567890123",
        "123456789012345678901234567890.5",
        "1e21",
        "-1.5e-7",
        "1e400",
        &digits,
        &format!("-{digits}.{digits}"),
    ] {
        assert_eq!(round(number), number);
    }
    for (number, written) in [
        ("-0", "0"),
        ("1.50", "1.5"),
        ("1E5", "100000"),
        ("0.00000015", "1.5e-7"),
        ("12e+20", "1.2e21"),
    ] {
        assert_eq!(round(number), written);
    }
    // The most digits a reader takes by default.
    let longest = "9".repeat(134);
    for number in [longest.clone(), format!("1.{longest}")] {
        assert_eq!(round(&number), number);
        let e = to_exi_with(&format!("{number}9"), byte_opts(), Header::Bare { cookie: false });
        assert_eq!(e.unwrap_err().kind(), ErrorKind::Limit);
    }
    // Other encoders can leave zeros at the end of a mantissa.
    for (mantissa, exponent, written) in [
        (4160, 25, "4.16e28"),
        (-150, -1, "-15"),
        (100, -4, "0.01"),
        (100, 20, "1e22"),
    ] {
        let mut w = JsonWriter::new(Vec::new());
        w.start_element((NS, "number")).unwrap();
        w.text(Float { mantissa, exponent }).unwrap();
        w.end_element().unwrap();
        assert_eq!(w.into_sink(), written.as_bytes());
    }
}
