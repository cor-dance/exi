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
    NS, SCHEMA_ID, escape_key, from_exi, from_exi_with, grammars, to_exi_with,
    unescape_key,
};
use exi::strings::{GlobalConfig, GlobalStrings};
use exi::{
    Coding, ErrorKind, Event, EventSink, Header, Name, Options, SchemaId,
    Value, Writer, WriterConfig,
};

// ---------------------------------------------------------------------------
// Minimal JSON value parser for semantic equality checks (no extra dev-deps)
// ---------------------------------------------------------------------------

#[derive(Debug)]
enum JVal {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<JVal>),
    Obj(Vec<(String, JVal)>),
}

impl PartialEq for JVal {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (JVal::Null, JVal::Null) => true,
            (JVal::Bool(a), JVal::Bool(b)) => a == b,
            (JVal::Num(a), JVal::Num(b)) => a == b || (a.is_nan() && b.is_nan()),
            (JVal::Str(a), JVal::Str(b)) => a == b,
            (JVal::Arr(a), JVal::Arr(b)) => a == b,
            (JVal::Obj(a), JVal::Obj(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .all(|(k, v)| b.iter().any(|(k2, v2)| k == k2 && v == v2))
            }
            _ => false,
        }
    }
}

fn parse_jval(s: &str) -> JVal {
    struct P<'a> {
        b: &'a [u8],
        i: usize,
    }
    impl<'a> P<'a> {
        fn ws(&mut self) {
            while self.i < self.b.len()
                && matches!(self.b[self.i], b' ' | b'\t' | b'\r' | b'\n')
            {
                self.i += 1;
            }
        }
        fn peek(&self) -> u8 {
            self.b[self.i]
        }
        fn str(&mut self) -> String {
            assert_eq!(self.b[self.i], b'"');
            self.i += 1;
            let mut out = String::new();
            while self.b[self.i] != b'"' {
                let c = self.b[self.i];
                self.i += 1;
                if c == b'\\' {
                    let e = self.b[self.i];
                    self.i += 1;
                    match e {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\x08'),
                        b'f' => out.push('\x0c'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let h = std::str::from_utf8(&self.b[self.i..self.i + 4]).unwrap();
                            let u = u16::from_str_radix(h, 16).unwrap();
                            self.i += 4;
                            if (0xD800..=0xDBFF).contains(&u) {
                                assert_eq!(&self.b[self.i..self.i + 2], b"\\u");
                                let h2 =
                                    std::str::from_utf8(&self.b[self.i + 2..self.i + 6]).unwrap();
                                let lo = u16::from_str_radix(h2, 16).unwrap();
                                self.i += 6;
                                let cp =
                                    0x10000 + (((u - 0xD800) as u32) << 10) + ((lo - 0xDC00) as u32);
                                out.push(char::from_u32(cp).unwrap());
                            } else {
                                out.push(char::from_u32(u as u32).unwrap());
                            }
                        }
                        _ => panic!("bad escape \\{}", e as char),
                    }
                } else {
                    let start = self.i - 1;
                    while self.i < self.b.len()
                        && self.b[self.i] != b'"'
                        && self.b[self.i] != b'\\'
                    {
                        self.i += 1;
                    }
                    out.push_str(std::str::from_utf8(&self.b[start..self.i]).unwrap());
                }
            }
            self.i += 1;
            out
        }
        fn val(&mut self) -> JVal {
            self.ws();
            match self.peek() {
                b'{' => {
                    self.i += 1;
                    self.ws();
                    let mut m = Vec::new();
                    if self.peek() == b'}' {
                        self.i += 1;
                        return JVal::Obj(m);
                    }
                    loop {
                        self.ws();
                        let k = self.str();
                        self.ws();
                        assert_eq!(self.b[self.i], b':');
                        self.i += 1;
                        let v = self.val();
                        m.push((k, v));
                        self.ws();
                        match self.peek() {
                            b',' => self.i += 1,
                            b'}' => {
                                self.i += 1;
                                break;
                            }
                            other => panic!("unexpected byte {} in object", other as char),
                        }
                    }
                    JVal::Obj(m)
                }
                b'[' => {
                    self.i += 1;
                    self.ws();
                    let mut a = Vec::new();
                    if self.peek() == b']' {
                        self.i += 1;
                        return JVal::Arr(a);
                    }
                    loop {
                        a.push(self.val());
                        self.ws();
                        match self.peek() {
                            b',' => self.i += 1,
                            b']' => {
                                self.i += 1;
                                break;
                            }
                            other => panic!("unexpected byte {} in array", other as char),
                        }
                    }
                    JVal::Arr(a)
                }
                b'"' => JVal::Str(self.str()),
                b't' => {
                    assert_eq!(&self.b[self.i..self.i + 4], b"true");
                    self.i += 4;
                    JVal::Bool(true)
                }
                b'f' => {
                    assert_eq!(&self.b[self.i..self.i + 5], b"false");
                    self.i += 5;
                    JVal::Bool(false)
                }
                b'n' => {
                    assert_eq!(&self.b[self.i..self.i + 4], b"null");
                    self.i += 4;
                    JVal::Null
                }
                _ => {
                    let start = self.i;
                    while self.i < self.b.len()
                        && matches!(
                            self.b[self.i],
                            b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E'
                        )
                    {
                        self.i += 1;
                    }
                    let num: f64 = std::str::from_utf8(&self.b[start..self.i])
                        .unwrap()
                        .parse()
                        .unwrap();
                    JVal::Num(num)
                }
            }
        }
    }
    let mut p = P {
        b: s.as_bytes(),
        i: 0,
    };
    let v = p.val();
    p.ws();
    assert_eq!(p.i, p.b.len(), "trailing bytes in JSON: {s:?}");
    v
}

fn byte_opts() -> Options {
    Options::builder()
        .coding(Coding::ByteAligned)
        .strict(true)
        .schema_id(SchemaId::Id(SCHEMA_ID.into()))
        .build()
        .unwrap()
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
            parse_jval(&decoded),
            parse_jval(&input),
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
            parse_jval(&decoded),
            parse_jval(&input),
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
            parse_jval(&decoded),
            parse_jval(&input),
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
    assert_eq!(parse_jval(&decoded), parse_jval(expected));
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
        assert_eq!(parse_jval(&out), parse_jval(input), "round-trip {input}");
    }
}
