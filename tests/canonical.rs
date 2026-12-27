// tests/canonical.rs
//
// Canonical EXI tests
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Canonical EXI: one stream for given events, options and grammars. `tests/fixtures.rs`
//! compares the writer's canonical streams with EXIficient's; these tests check the
//! properties that make a stream canonical.
#![cfg(feature = "xml")]

use exi::grammar::{GrammarSet, Grammars};
use exi::strings::{GlobalConfig, GlobalStrings};
use exi::xml::{XmlConfig, XmlReader};
use exi::{
    Coding, ErrorKind, Event, EventSink, Header, Options, OwnedEvent, OwnedName, Preserve, Reader,
    ReaderConfig, Step, Value, Writer, WriterConfig,
};

fn events_of_xml(g: &Grammars<'_>, xml: &[u8], comments: bool) -> Vec<OwnedEvent> {
    let mut r: XmlReader = XmlReader::new(
        XmlConfig::new()
            .report_comments(comments)
            .report_pis(comments),
        g,
    );
    let mut out = Vec::new();
    let mut rest = xml;
    loop {
        rest = &rest[r.feed(rest)..];
        if rest.is_empty() {
            r.end_input();
        }
        loop {
            match r.next().unwrap() {
                Step::Event(e, _) => out.push(e.to_owned()),
                Step::NeedInput => break,
                Step::End => return out,
            }
        }
    }
}

fn canonical(g: &Grammars<'_>, opts: &Options, evs: &[OwnedEvent]) -> Vec<u8> {
    let mut w = Writer::new(
        Vec::new(),
        WriterConfig::new(opts.clone(), g).canonical(true),
    )
    .unwrap();
    for e in evs {
        w.event(&e.as_event()).unwrap();
    }
    w.into_sink()
}

fn decode(g: &Grammars<'_>, exi: &[u8]) -> Vec<OwnedEvent> {
    let mut r: Reader<'_> = Reader::new(ReaderConfig::new(g)).unwrap();
    let mut out = Vec::new();
    let mut at = 0;
    loop {
        at += r.feed(&exi[at..]);
        if at == exi.len() {
            r.end_input();
        }
        loop {
            match r.next().unwrap() {
                Step::Event(e, _) => out.push(e.to_owned()),
                Step::NeedInput => break,
                Step::End => return out,
            }
        }
    }
}

/// Writing a canonical stream's events again gives the same octets, in every coding but
/// compression (which Canonical EXI does not use).
#[test]
fn canonical_streams_are_fixed_points() {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let set = GrammarSet::schemaless();
    let g = set.attach(&strings).unwrap();
    let docs = [
        "canon-text.xml",
        "channels.xml",
        "prefixes.xml",
        "comments-pis.xml",
        "values.xml",
        "hits.xml",
        "infer/logo.svg",
    ];
    let codings: Vec<Coding> = [
        Coding::ByteAligned,
        Coding::BitPacked,
        Coding::PreCompression,
    ]
    .into_iter()
    .filter(|c| {
        (*c != Coding::BitPacked || cfg!(feature = "bit-packed"))
            && (*c != Coding::PreCompression || cfg!(feature = "compression"))
    })
    .collect();
    for doc in docs {
        let xml = std::fs::read(format!("fixtures/input/{doc}")).unwrap();
        for keep in [
            Preserve::empty(),
            Preserve::PREFIXES | Preserve::COMMENTS | Preserve::PIS,
        ] {
            let evs = events_of_xml(&g, &xml, keep.contains(Preserve::COMMENTS));
            for &c in &codings {
                let opts = Options::builder()
                    .coding(c)
                    .preserve(keep)
                    .block_size(7)
                    .build()
                    .unwrap();
                let once = canonical(&g, &opts, &evs);
                let twice = canonical(&g, &opts, &decode(&g, &once));
                assert_eq!(once, twice, "{doc} {c:?} {keep:?}");
            }
        }
    }
}

/// The order of attributes and namespace declarations, and how text is split, do not show
/// in the stream.
#[test]
fn order_and_splitting_do_not_matter() {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let set = GrammarSet::schemaless();
    let g = set.attach(&strings).unwrap();
    let opts = Options::builder()
        .coding(Coding::ByteAligned)
        .preserve(Preserve::PREFIXES)
        .build()
        .unwrap();
    let a = events_of_xml(
        &g,
        br#"<r xmlns:b="urn:b" xmlns:a="urn:a" z="1" a:y="2" b:y="3" x="4"><p>one two</p></r>"#,
        false,
    );
    let b = events_of_xml(&g, br#"<r xmlns:a="urn:a" xmlns:b="urn:b" x="4" b:y="3" z="1" a:y="2"><p>one<![CDATA[ two]]></p></r>"#, false);
    assert_eq!(canonical(&g, &opts, &a), canonical(&g, &opts, &b));
    // Whitespace between elements is not content; inside xml:space="preserve" it is.
    let tight = events_of_xml(&g, b"<r><p>x</p><q/></r>", false);
    let loose = events_of_xml(&g, b"<r>\n  <p>x</p>\n  <q/>\n</r>", false);
    assert_eq!(canonical(&g, &opts, &tight), canonical(&g, &opts, &loose));
    let kept = events_of_xml(
        &g,
        b"<r xml:space='preserve'>\n  <p>x</p>\n  <q/>\n</r>",
        false,
    );
    let tight_kept = events_of_xml(&g, b"<r xml:space='preserve'><p>x</p><q/></r>", false);
    assert_ne!(
        canonical(&g, &opts, &kept),
        canonical(&g, &opts, &tight_kept)
    );
    // Text alone in an element is content, whitespace or not.
    let blank = events_of_xml(&g, b"<r><p>  </p></r>", false);
    let empty = events_of_xml(&g, b"<r><p/></r>", false);
    assert_ne!(canonical(&g, &opts, &blank), canonical(&g, &opts, &empty));
}

/// An event the options leave out does not split the text around it.
#[test]
fn text_around_dropped_events_is_one() {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let set = GrammarSet::schemaless();
    let g = set.attach(&strings).unwrap();
    let opts =
        Options::builder().coding(Coding::ByteAligned).build().unwrap();
    let write = |between: Option<Event<'_>>| {
        let a = OwnedName::new("", "a");
        let mut evs = vec![OwnedEvent::StartElement(a.clone())];
        evs.push(Event::Characters(Value::Str("x")).to_owned());
        evs.extend(between.map(|e| e.to_owned()));
        evs.push(Event::Characters(Value::Str("y")).to_owned());
        evs.push(OwnedEvent::EndElement(a));
        evs.push(OwnedEvent::EndDocument);
        canonical(&g, &opts, &evs)
    };
    for e in [
        Event::Comment("c"),
        Event::ProcessingInstruction { target: "p", data: "" },
        Event::EntityReference("e"),
        Event::SelfContained,
    ] {
        assert!(write(Some(e)) == write(None), "{e:?}");
    }
}

#[test]
fn what_canonical_exi_refuses() {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let set = GrammarSet::schemaless();
    let g = set.attach(&strings).unwrap();
    let byte = Options::builder()
        .coding(Coding::ByteAligned)
        .build()
        .unwrap();
    let cookie = WriterConfig::new(byte, &g)
        .canonical(true)
        .header(Header::WithOptions { cookie: true });
    assert_eq!(
        Writer::new(Vec::new(), cookie).err().map(|e| e.kind()),
        Some(ErrorKind::Arg)
    );
    if cfg!(feature = "compression") {
        let opts = Options::builder()
            .coding(Coding::Compression)
            .build()
            .unwrap();
        let z = WriterConfig::new(opts, &g).canonical(true);
        assert_eq!(
            Writer::new(Vec::new(), z).err().map(|e| e.kind()),
            Some(ErrorKind::Arg)
        );
    }
}

#[cfg(feature = "xsd")]
#[test]
fn typed_values_take_one_form() {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let xsd = br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
      <xs:element name="r"><xs:complexType><xs:sequence>
        <xs:element name="f" type="xs:double"/><xs:element name="d" type="xs:decimal"/><xs:element name="t" type="xs:dateTime"/>
      </xs:sequence></xs:complexType></xs:element></xs:schema>"#;
    let set = exi::xsd::XsdCompiler::new()
        .document("s.xsd", xsd)
        .compile("s.xsd")
        .unwrap();
    let g = set.attach(&strings).unwrap();
    let opts = Options::builder()
        .coding(Coding::ByteAligned)
        .strict(true)
        .build()
        .unwrap();
    let doc = |f: &str, d: &str, t: &str| {
        events_of_xml(
            &g,
            format!("<r><f>{f}</f><d>{d}</d><t>{t}</t></r>").as_bytes(),
            false,
        )
    };
    let a = canonical(
        &g,
        &opts,
        &doc("1.2300E2", "-0.0", "2015-08-11T24:00:00-07:30"),
    );
    let b = canonical(&g, &opts, &doc("123", "0", "2015-08-12T00:00:00-07:30"));
    assert_eq!(a, b);
    // utcTime: the same instant written in UTC.
    let utc = |evs: &[OwnedEvent]| {
        let mut w = Writer::new(
            Vec::new(),
            WriterConfig::new(opts.clone(), &g)
                .canonical(true)
                .utc_time(true),
        )
        .unwrap();
        for e in evs {
            w.event(&e.as_event()).unwrap();
        }
        w.into_sink()
    };
    assert_eq!(
        utc(&doc("1", "1", "2015-08-11T24:00:00-07:30")),
        utc(&doc("1", "1", "2015-08-12T07:30:00Z"))
    );
}

/// Outside Canonical EXI, 24:00:00 is written as it is: EXI §7.1.8
/// allows hours 0–24. Only Canonical EXI (§4.5.5) moves it to 00:00:00
/// of the next day.
#[cfg(feature = "xsd")]
#[test]
fn hour_24_stays_outside_canonical_exi() {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let xsd = br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
      <xs:element name="t" type="xs:dateTime"/></xs:schema>"#;
    let set = exi::xsd::XsdCompiler::new()
        .document("s.xsd", xsd)
        .compile("s.xsd")
        .unwrap();
    let g = set.attach(&strings).unwrap();
    let opts = Options::builder()
        .coding(Coding::ByteAligned)
        .strict(true)
        .build()
        .unwrap();
    let doc = events_of_xml(&g, b"<t>2015-08-11T24:00:00-07:30</t>", false);
    let mut w = Writer::new(Vec::new(), WriterConfig::new(opts.clone(), &g)).unwrap();
    for e in &doc {
        w.event(&e.as_event()).unwrap();
    }
    let hour = |evs: &[OwnedEvent]| {
        evs.iter().find_map(|e| match e {
            OwnedEvent::Characters(v) => match v.as_value() {
                Value::DateTime(d) => Some((d.day, d.hour)),
                _ => None,
            },
            _ => None,
        })
    };
    assert_eq!(hour(&decode(&g, &w.into_sink())), Some((11, 24)));
    assert_eq!(hour(&decode(&g, &canonical(&g, &opts, &doc))), Some((12, 0)));
}

/// Empty text is left out, whatever kind of value it is given as.
#[cfg(feature = "xsd")]
#[test]
fn empty_values_are_empty_text() {
    use exi::{BinaryKind, OwnedValue};
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let informed = GrammarSet::from_xsd(
        br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
        <xs:element name="ints"><xs:simpleType>
          <xs:list itemType="xs:int"/></xs:simpleType></xs:element>
        <xs:element name="hex" type="xs:hexBinary"/>
        </xs:schema>"#,
    )
    .unwrap();
    for (set, strict) in [
        (&GrammarSet::schemaless(), false),
        (&informed, false),
        (&informed, true),
    ] {
        let g = set.attach(&strings).unwrap();
        let opts = Options::builder()
            .coding(Coding::ByteAligned)
            .strict(strict)
            .build()
            .unwrap();
        for (name, value) in [
            ("ints", OwnedValue::List(Vec::new())),
            ("ints", OwnedValue::BigInt("".into())),
            ("hex", OwnedValue::Binary([].into(), BinaryKind::Hex)),
        ] {
            let name = OwnedName::new("", name);
            let write = |text: Option<OwnedValue>| {
                let mut evs = vec![OwnedEvent::StartElement(name.clone())];
                evs.extend(text.map(OwnedEvent::Characters));
                evs.push(OwnedEvent::EndElement(name.clone()));
                evs.push(OwnedEvent::EndDocument);
                canonical(&g, &opts, &evs)
            };
            let none = write(None);
            assert_eq!(write(Some(OwnedValue::Str("".into()))), none);
            assert_eq!(write(Some(value)), none, "{name:?} {strict}");
        }
    }
}

/// C14N §4.5.6: text takes the form the `whiteSpace` facet of its type
/// gives it. Other streams, and lexical values, keep it as given.
#[cfg(feature = "xsd")]
#[test]
fn white_space_facet() {
    let set = GrammarSet::from_xsd(
        br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
        <xs:simpleType name="Tight"><xs:restriction base="xs:string">
          <xs:whiteSpace value="collapse"/></xs:restriction></xs:simpleType>
        <xs:simpleType name="Still"><xs:restriction base="Tight">
          <xs:maxLength value="9"/></xs:restriction></xs:simpleType>
        <xs:element name="string" type="xs:string"/>
        <xs:element name="line" type="xs:normalizedString"/>
        <xs:element name="token" type="xs:token"/>
        <xs:element name="uri" type="xs:anyURI"/>
        <xs:element name="still" type="Still"/>
        <xs:element name="union"><xs:simpleType>
          <xs:union memberTypes="xs:int xs:token"/></xs:simpleType></xs:element>
        <xs:element name="attr"><xs:complexType>
          <xs:attribute name="a" type="xs:token"/></xs:complexType></xs:element>
        </xs:schema>"#,
    )
    .unwrap();
    white_space_forms(&set);
    #[cfg(feature = "exig")]
    white_space_forms(
        &GrammarSet::from_exig(&set.to_exig().unwrap()).unwrap(),
    );
}

#[cfg(feature = "xsd")]
fn white_space_forms(set: &GrammarSet) {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let g = set.attach(&strings).unwrap();
    let given = " a\t\n b ";
    for strict in [false, true] {
        let opts = Options::builder()
            .coding(Coding::ByteAligned)
            .strict(strict)
            .build()
            .unwrap();
        let text = |evs: Vec<OwnedEvent>| {
            evs.into_iter().find_map(|e| match e {
                OwnedEvent::Characters(v) | OwnedEvent::Attribute(_, v) => {
                    Some(v.as_value().as_str().unwrap().to_string())
                }
                _ => None,
            })
        };
        let doc = |name: &str, text: &str| {
            let n = OwnedName::new("", name);
            let v = exi::OwnedValue::Str(text.into());
            vec![
                OwnedEvent::StartElement(n.clone()),
                match name {
                    "attr" => {
                        OwnedEvent::Attribute(OwnedName::new("", "a"), v)
                    }
                    _ => OwnedEvent::Characters(v),
                },
                OwnedEvent::EndElement(n),
                OwnedEvent::EndDocument,
            ]
        };
        for (name, form) in [
            ("string", given),
            ("line", " a   b "),
            ("token", "a b"),
            ("uri", "a b"),
            ("still", "a b"),
            ("union", given),
            ("attr", "a b"),
        ] {
            let doc = doc(name, given);
            let exi = canonical(&g, &opts, &doc);
            assert_eq!(text(decode(&g, &exi)).unwrap(), form, "{name}");
            assert_eq!(canonical(&g, &opts, &decode(&g, &exi)), exi);
            let mut w =
                Writer::new(Vec::new(), WriterConfig::new(opts.clone(), &g))
                    .unwrap();
            for e in &doc {
                w.event(&e.as_event()).unwrap();
            }
            let plain = decode(&g, &w.into_sink());
            assert_eq!(text(plain).unwrap(), given, "{name}");
        }
        // Text that becomes empty is empty text.
        let blank = canonical(&g, &opts, &doc("token", " \n "));
        assert_eq!(blank, canonical(&g, &opts, &doc("token", "")));
    }
    let lexical = Options::builder()
        .coding(Coding::ByteAligned)
        .preserve(Preserve::LEXICAL_VALUES)
        .build()
        .unwrap();
    let evs = events_of_xml(&g, b"<token> a  b </token>", false);
    let kept = decode(&g, &canonical(&g, &lexical, &evs));
    assert!(kept.contains(&OwnedEvent::Characters(
        exi::OwnedValue::Str(" a  b ".into())
    )));
}
