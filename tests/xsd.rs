// tests/xsd.rs
//
// XML Schema compiler tests
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! The XSD compiler on small schemas written here, so nothing needs `fixtures/w3c`:
//! documents and namespaces, the content models a strict stream accepts, and the
//! representation each simple type gets (the table in `exi::xsd`).
#![cfg(feature = "xsd")]

#[cfg(feature = "exig")]
use exi::grammar::exig::exig_grammars;
use exi::grammar::{GrammarSet, Grammars};
use exi::strings::{GlobalConfig, GlobalStrings};
use exi::xml::{XmlConfig, XmlReader};
#[cfg(feature = "exig")]
use exi::xml::{XmlWriter, XmlWriterConfig};
use exi::xsd::XsdCompiler;
use exi::xsd::regex::char_set;
use exi::{
    Coding, ErrorKind, EventSink, EventSource, Options, OwnedEvent, OwnedValue, Reader, ReaderConfig, Status, Step, Writer,
    WriterConfig,
};

/// `xs:schema` with the XSD namespace bound to `xs`, these attributes, and this content.
fn schema(attrs: &str, body: &str) -> Vec<u8> {
    format!(r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" {attrs}>{body}</xs:schema>"#)
        .into_bytes()
}

/// Whether `xml` can be written to a strict stream with these grammars.
fn fits(set: &GrammarSet, xml: &str) -> bool {
    let s = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let g = set.attach(&s).unwrap();
    let opts = Options::builder()
        .coding(Coding::ByteAligned)
        .strict(true)
        .build()
        .unwrap();
    let mut w = Writer::new(Vec::new(), WriterConfig::new(opts, &g)).unwrap();
    let mut x: XmlReader = XmlReader::new(XmlConfig::new(), &g);
    let mut rest = xml.as_bytes();
    loop {
        rest = &rest[x.feed(rest)..];
        if rest.is_empty() {
            x.end_input();
        }
        match exi::transcode(&mut x, &mut w) {
            Ok(Status::End) => return true,
            Ok(_) => {}
            Err(_) => return false,
        }
    }
}

#[cfg(feature = "exig")]
/// The grammars in the XML form of `.exig`, as `exi exig` prints it.
fn exig_text(set: &GrammarSet) -> String {
    let exig = set.to_exig().unwrap();
    let gs = exi::grammar::exig::exig_grammars().unwrap();
    let s = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let g = gs.attach(&s).unwrap();
    let mut r: Reader = Reader::new(ReaderConfig::new(&g)).unwrap();
    r.feed(&exig);
    r.end_input();
    let mut w = XmlWriter::new(Vec::new(), XmlWriterConfig::new());
    exi::transcode(&mut r, &mut w).unwrap();
    String::from_utf8(w.into_sink()).unwrap()
}

#[cfg(feature = "exig")]
/// That text read back without a schema, so every value is a string.
fn exig_xml(set: &GrammarSet) -> Vec<exi::OwnedEvent> {
    let s = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let none = GrammarSet::schemaless();
    let g = none.attach(&s).unwrap();
    let mut x: XmlReader = XmlReader::new(XmlConfig::new(), &g);
    let text = exig_text(set);
    let mut rest = text.as_bytes();
    let mut out = Vec::new();
    loop {
        rest = &rest[x.feed(rest)..];
        if rest.is_empty() {
            x.end_input();
        }
        loop {
            match x.next().unwrap() {
                Step::Event(e, _) => out.push(e.to_owned()),
                Step::NeedInput => break,
                Step::End => return out,
            }
        }
    }
}

#[cfg(feature = "exig")]
/// A string value's text.
fn text(v: &exi::OwnedValue) -> String {
    match v {
        exi::OwnedValue::Str(s) => s.to_string(),
        v => panic!("not text: {v:?}"),
    }
}

#[cfg(feature = "exig")]
/// The representation of the named simple type `local` in the schema's one target
/// namespace, as its element name in the `.exig` XML form (`boundedInteger`, `string`…).
fn rep(set: &GrammarSet, local: &str) -> String {
    use exi::OwnedEvent::*;
    let evs = exig_xml(set);
    let attr = |i: usize, name: &str| -> Option<String> {
        evs[i + 1..]
            .iter()
            .take_while(|e| matches!(e, Attribute(..)))
            .find_map(|e| match e {
                Attribute(n, v) if n.as_name().local_name() == name => {
                    Some(text(v))
                }
                _ => None,
            })
    };
    let start = |e: &exi::OwnedEvent| match e {
        StartElement(n) => Some(n.as_name().local_name().to_string()),
        _ => None,
    };
    // Local names of the first URI after the built-in four, in order; simple types in
    // order; then the named type whose name is (4, local).
    let mut locals = Vec::new();
    let mut simple = Vec::new();
    let (mut in_uri, mut in_simple, mut depth) = (0, false, 0);
    for (i, e) in evs.iter().enumerate() {
        match (start(e).as_deref(), e) {
            (Some("uri"), _) => in_uri += 1,
            (Some("local"), _) if in_uri == 1 => {
                if let Some(Characters(v)) = evs.get(i + 1) {
                    locals.push(text(v));
                }
            }
            (Some("simpleTypes"), _) => in_simple = true,
            (Some(n), _) if in_simple => {
                if depth == 0 {
                    simple.push(n.to_string());
                }
                depth += 1;
            }
            (_, EndElement(n)) if in_simple => {
                if n.as_name().local_name() == "simpleTypes" {
                    in_simple = false;
                } else {
                    depth -= 1;
                }
            }
            _ => {}
        }
    }
    let want = locals.iter().position(|l| l == local).expect("a local name").to_string();
    for (i, e) in evs.iter().enumerate() {
        if start(e).as_deref() == Some("type")
            && attr(i, "uri").as_deref() == Some("4")
            && attr(i, "local").as_deref() == Some(want.as_str())
        {
            let scalar = evs[i..]
                .iter()
                .position(|e| start(e).as_deref() == Some("scalar"))
                .unwrap();
            let n: usize = attr(i + scalar, "type").unwrap().parse().unwrap();
            // The 46 built-in types come first, listed or not.
            let short = evs.iter().any(|e| {
                matches!(e, Attribute(n, _) if n.as_name().local_name() == "builtinTypes")
            });
            return simple[if short { n - 46 } else { n }].clone();
        }
    }
    panic!("no type {local}")
}

#[cfg(feature = "exig")]
#[test]
fn integer_and_boolean_representations() {
    let restrict = |name: &str, base: &str, facets: &str| {
        format!(
            r#"<xs:simpleType name="{name}"><xs:restriction base="xs:{base}">{facets}</xs:restriction></xs:simpleType>"#
        )
    };
    let range = |lo: i64, hi: i64| {
        format!(r#"<xs:minInclusive value="{lo}"/><xs:maxInclusive value="{hi}"/>"#)
    };
    let body = [
        restrict("v4096", "int", &range(0, 4095)), // 4096 values: n-bit
        restrict("v4097", "int", &range(0, 4096)), // one more: unsigned
        restrict("shifted", "int", &range(-2048, 2047)), // 4096 values below zero
        restrict("shifted1", "int", &range(-2049, 2047)), // one more: signed
        restrict("plus", "int", r#"<xs:minInclusive value="+10"/><xs:maxInclusive value="+20"/>"#),
        restrict("wide", "int", &range(-5000, 0)), // signed
        restrict("excl", "int", r#"<xs:minExclusive value="-1"/><xs:maxExclusive value="4096"/>"#),
        restrict("plain", "boolean", ""),
        restrict("pat", "boolean", r#"<xs:pattern value="true|false"/>"#),
    ]
    .concat();
    let set = GrammarSet::from_xsd(&schema(r#"targetNamespace="urn:t""#, &body)).unwrap();
    for (name, want) in [
        ("v4096", "boundedInteger"),
        ("v4097", "unsignedInteger"),
        ("shifted", "boundedInteger"),
        ("shifted1", "integer"),
        ("plus", "boundedInteger"), // a leading + is part of the lexical form
        ("wide", "integer"),
        ("excl", "boundedInteger"),
        ("plain", "boolean"),
        ("pat", "booleanPattern"),
    ] {
        assert_eq!(rep(&set, name), want, "{name}");
    }
}

#[test]
fn documents_and_namespaces() {
    let main = schema(
        r#"targetNamespace="urn:m" xmlns:m="urn:m""#,
        r#"<xs:include schemaLocation="parts/c.xsd"/><xs:element name="root" type="m:C"/>"#,
    );
    // No target namespace: a chameleon, which takes the includer's.
    let chameleon = schema(
        "",
        r#"<xs:complexType name="C"><xs:sequence><xs:element name="x" type="xs:string"/></xs:sequence></xs:complexType>"#,
    );
    let set = XsdCompiler::new()
        .document("s/main.xsd", &main)
        .document("s/parts/c.xsd", &chameleon)
        .compile("s/main.xsd")
        .unwrap();
    assert!(set.name_id("urn:m", "C").is_some());
    // Its local element is unqualified: in no namespace.
    assert!(fits(&set, r#"<m:root xmlns:m="urn:m"><x>1</x></m:root>"#));
    assert!(!fits(&set, r#"<root xmlns="urn:m"><x>1</x></root>"#));

    // An included document with another target namespace.
    let other = schema(r#"targetNamespace="urn:other""#, r#"<xs:complexType name="C"/>"#);
    let e = XsdCompiler::new()
        .document("s/main.xsd", &main)
        .document("s/parts/c.xsd", &other)
        .compile("s/main.xsd")
        .unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Schema, "{e}");

    // Cycles of includes and of imports end.
    let a = schema(r#"targetNamespace="urn:m""#, r#"<xs:include schemaLocation="b.xsd"/><xs:element name="a"/>"#);
    let b = schema(r#"targetNamespace="urn:m""#, r#"<xs:include schemaLocation="a.xsd"/><xs:element name="b"/>"#);
    let set = XsdCompiler::new().document("a.xsd", &a).document("b.xsd", &b).compile("a.xsd").unwrap();
    assert!(set.name_id("urn:m", "a").is_some() && set.name_id("urn:m", "b").is_some());
    let a = schema(
        r#"targetNamespace="urn:a""#,
        r#"<xs:import namespace="urn:b" schemaLocation="b.xsd"/><xs:element name="a"/>"#,
    );
    let b = schema(
        r#"targetNamespace="urn:b""#,
        r#"<xs:import namespace="urn:a" schemaLocation="a.xsd"/><xs:element name="b"/>"#,
    );
    let set = XsdCompiler::new().document("a.xsd", &a).document("b.xsd", &b).compile("a.xsd").unwrap();
    assert!(set.name_id("urn:b", "b").is_some());

    // An import without a location finds a document by its namespace.
    let a = schema(
        r#"targetNamespace="urn:a" xmlns:b="urn:b""#,
        r#"<xs:import namespace="urn:b"/><xs:element name="a" type="b:T"/>"#,
    );
    let b = schema(r#"targetNamespace="urn:b""#, r#"<xs:complexType name="T"/>"#);
    let set = XsdCompiler::new()
        .document("a.xsd", &a)
        .document("elsewhere/b.xsd", &b)
        .compile("a.xsd")
        .unwrap();
    assert!(set.name_id("urn:b", "T").is_some());

    let m = schema("", r#"<xs:redefine schemaLocation="c.xsd"/>"#);
    let e = XsdCompiler::new()
        .document("m.xsd", &m)
        .document("c.xsd", &chameleon)
        .compile("m.xsd")
        .unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Unsupported, "{e}");
}

/// Derivation by extension and restriction, of simple and complex content.
#[test]
fn derived_types() {
    let set = GrammarSet::from_xsd(&schema(
        "",
        r#"
        <xs:complexType name="Base">
          <xs:sequence><xs:element name="a" type="xs:string"/></xs:sequence>
          <xs:attribute name="id" type="xs:int"/>
          <xs:attribute name="note" type="xs:string"/>
        </xs:complexType>
        <xs:complexType name="Longer"><xs:complexContent><xs:extension base="Base">
          <xs:sequence><xs:element name="b" type="xs:string"/></xs:sequence>
        </xs:extension></xs:complexContent></xs:complexType>
        <xs:complexType name="Quiet"><xs:complexContent><xs:restriction base="Base">
          <xs:sequence><xs:element name="a" type="xs:string"/></xs:sequence>
          <xs:attribute name="note" use="prohibited"/>
        </xs:restriction></xs:complexContent></xs:complexType>
        <xs:complexType name="Price"><xs:simpleContent><xs:extension base="xs:decimal">
          <xs:attribute name="cur" type="xs:string" use="required"/>
        </xs:extension></xs:simpleContent></xs:complexType>
        <xs:complexType name="Euro"><xs:simpleContent><xs:restriction base="Price">
          <xs:maxInclusive value="100"/>
        </xs:restriction></xs:simpleContent></xs:complexType>
        <xs:element name="longer" type="Longer"/>
        <xs:element name="quiet" type="Quiet"/>
        <xs:element name="price" type="Price"/>
        <xs:element name="euro" type="Euro"/>
        "#,
    ))
    .unwrap();
    // Extension appends to the base's content and keeps its attributes.
    assert!(fits(&set, r#"<longer id="1" note="n"><a>x</a><b>y</b></longer>"#));
    assert!(!fits(&set, r#"<longer><b>y</b></longer>"#));
    // Restriction can drop an attribute.
    assert!(fits(&set, r#"<quiet id="1"><a>x</a></quiet>"#));
    assert!(!fits(&set, r#"<quiet note="n"><a>x</a></quiet>"#));
    // Simple content: typed text with attributes.
    assert!(fits(&set, r#"<price cur="EUR">9.50</price>"#));
    assert!(!fits(&set, r#"<price>9.50</price>"#)); // cur is required
    assert!(!fits(&set, r#"<price cur="EUR">nine</price>"#));
    assert!(fits(&set, r#"<euro cur="EUR">9.50</euro>"#));
}

/// The content models a strict stream accepts.
#[test]
fn content_models() {
    let set = GrammarSet::from_xsd(&schema(
        r#"targetNamespace="urn:t" xmlns:t="urn:t" elementFormDefault="qualified""#,
        r###"
        <xs:group name="pair"><xs:sequence>
          <xs:element name="k" type="xs:string"/><xs:element name="v" type="xs:string"/>
        </xs:sequence></xs:group>
        <xs:attributeGroup name="common">
          <xs:attribute name="id" type="xs:int"/><xs:attribute name="lang" type="xs:string"/>
        </xs:attributeGroup>
        <xs:element name="all"><xs:complexType><xs:all>
          <xs:element name="x" type="xs:int"/><xs:element name="y" type="xs:int" minOccurs="0"/>
        </xs:all></xs:complexType></xs:element>
        <xs:element name="grouped"><xs:complexType>
          <xs:sequence><xs:group ref="t:pair" maxOccurs="2"/></xs:sequence>
          <xs:attributeGroup ref="t:common"/>
        </xs:complexType></xs:element>
        <xs:element name="mixed"><xs:complexType mixed="true">
          <xs:sequence><xs:element name="b" type="xs:string" minOccurs="0"/></xs:sequence>
        </xs:complexType></xs:element>
        <xs:element name="other"><xs:complexType>
          <xs:sequence><xs:any namespace="##other" processContents="skip"/></xs:sequence>
          <xs:anyAttribute namespace="urn:x" processContents="skip"/>
        </xs:complexType></xs:element>
        <xs:element name="local"><xs:complexType>
          <xs:sequence><xs:any namespace="##local ##targetNamespace" processContents="skip"/></xs:sequence>
        </xs:complexType></xs:element>
        <xs:element name="head" type="xs:string"/>
        <xs:element name="mid" type="xs:string" substitutionGroup="t:head"/>
        <xs:element name="leaf" type="xs:string" substitutionGroup="t:mid"/>
        <xs:element name="holder"><xs:complexType>
          <xs:sequence><xs:element ref="t:head" maxOccurs="unbounded"/></xs:sequence>
        </xs:complexType></xs:element>
        "###,
    ))
    .unwrap();
    let t =|body: &str| format!(r#"<{body}"#).replace("NS", r#"xmlns="urn:t""#);
    // xs:all: any order, optional members may be left out.
    assert!(fits(&set, &t(r#"all NS><y>2</y><x>1</x></all>"#)));
    assert!(fits(&set, &t(r#"all NS><x>1</x></all>"#)));
    // Groups by reference.
    assert!(fits(&set, &t(r#"grouped NS id="1" lang="en"><k>a</k><v>b</v><k>c</k><v>d</v></grouped>"#)));
    assert!(!fits(&set, &t(r#"grouped NS><k>a</k><k>c</k></grouped>"#)));
    assert!(!fits(&set, &t(r#"grouped NS other="1"><k>a</k><v>b</v></grouped>"#)));
    // Mixed content: text anywhere.
    assert!(fits(&set, &t(r#"mixed NS>one<b>two</b>three</mixed>"#)));
    // Wildcards. EXI makes ##any and ##other one SE(*) (§8.5.4.1.6): a strict stream
    // does not validate, so any element fits. A list of URIs is SE(uri:*) for each, and
    // AT(uri:*) for attributes.
    assert!(fits(&set, &t(r#"other NS xmlns:x="urn:x" x:a="1"><x:e/></other>"#)));
    assert!(fits(&set, &t(r#"other NS><e/></other>"#)));
    assert!(!fits(&set, &t(r#"other NS xmlns:y="urn:y" y:a="1"><y:e/></other>"#)));
    assert!(fits(&set, &t(r#"local NS><e xmlns=""/></local>"#)));
    assert!(fits(&set, &t(r#"local NS><e/></local>"#)));
    assert!(!fits(&set, &t(r#"local NS><y:e xmlns:y="urn:y"/></local>"#)));
    // Substitution groups are transitive: leaf stands in for mid, which stands in for head.
    assert!(fits(&set, &t(r#"holder NS><head>a</head><mid>b</mid><leaf>c</leaf></holder>"#)));
}

#[cfg(feature = "exig")]
/// The XML form `exi exig` prints, written as text: a quick look at a compiled schema.
#[test]
fn compiled_schemas_have_an_xml_form() {
    let set = GrammarSet::from_xsd(&schema(
        r#"targetNamespace="urn:t""#,
        r#"<xs:element name="e" type="xs:int"/>"#,
    ))
    .unwrap();
    let text = exig_text(&set);
    assert!(text.starts_with("<grammars "), "{text}");
    assert!(text.contains(r#"<uri value="urn:t"><local>e</local></uri>"#), "{text}");
}

#[test]
fn schema_errors() {
    let compile = |body: &str| GrammarSet::from_xsd(&schema("", body));
    let not_schema = br#"<xs:element xmlns:xs="http://www.w3.org/2001/XMLSchema" name="a"/>"#;
    assert_eq!(GrammarSet::from_xsd(not_schema).unwrap_err().kind(), ErrorKind::Schema);
    assert_eq!(GrammarSet::from_xsd(b"<xs:schema").unwrap_err().kind(), ErrorKind::Xml);
    for body in [
        r#"<xs:element type="xs:int"/>"#,           // a global without a name
        r#"<xs:complexType/>"#,
        r#"<xs:element name="a" type="nope:T"/>"#, // an undeclared prefix
        r#"<xs:element name="a" type="Missing"/>"#,
        r#"<xs:element name="a"><xs:complexType><xs:sequence><xs:element ref="b"/></xs:sequence></xs:complexType></xs:element>"#,
        // A complex type where a simple type is needed.
        r#"<xs:complexType name="C"/><xs:element name="e"><xs:complexType><xs:attribute name="a" type="C"/></xs:complexType></xs:element>"#,
        r#"<xs:complexType name="C"/><xs:simpleType name="S"><xs:restriction base="C"/></xs:simpleType>"#,
        // maxOccurs below minOccurs.
        r#"<xs:element name="a"><xs:complexType><xs:sequence minOccurs="3" maxOccurs="2"><xs:element name="b"/></xs:sequence></xs:complexType></xs:element>"#,
        r#"<xs:element name="a"><xs:complexType><xs:sequence><xs:element name="b" maxOccurs="0"/></xs:sequence></xs:complexType></xs:element>"#,
    ] {
        let e = compile(body).unwrap_err();
        assert_eq!(e.kind(), ErrorKind::Schema, "{body}: {e}");
    }
}

/// `xsi:type` selects a type derived from the declared one.
#[test]
fn xsi_type_names_a_derived_type() {
    let set = GrammarSet::from_xsd(&schema(
        "",
        r#"<xs:complexType name="Base"><xs:sequence><xs:element name="a"/></xs:sequence></xs:complexType>
           <xs:complexType name="Derived"><xs:complexContent><xs:extension base="Base">
             <xs:sequence><xs:element name="b"/></xs:sequence>
           </xs:extension></xs:complexContent></xs:complexType>
           <xs:element name="e" type="Base"/>"#,
    ))
    .unwrap();
    let xsi = r#"xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance""#;
    assert!(fits(&set, &format!(r#"<e {xsi} xsi:type="Derived"><a/><b/></e>"#)));
    assert!(!fits(&set, "<e><a/><b/></e>"));
}

/// Under `Preserve.lexicalValues`, `xsi:type` is a string (EXI §7, Table
/// 7-1). A strict stream carries no namespace declarations, so a reader
/// can resolve only a name in no namespace: a type in a namespace is
/// refused.
#[test]
fn strict_lexical_xsi_type_names_types_in_no_namespace() {
    let body = r#"<xs:complexType name="Base"><xs:sequence><xs:element name="a"/></xs:sequence></xs:complexType>
           <xs:complexType name="Derived"><xs:complexContent><xs:extension base="{p}Base">
             <xs:sequence><xs:element name="b"/></xs:sequence>
           </xs:extension></xs:complexContent></xs:complexType>
           <xs:element name="e" type="{p}Base"/>"#;
    let write = |attrs: &str, p: &str, xml: &str| {
        let set = GrammarSet::from_xsd(&schema(attrs, &body.replace("{p}", p))).unwrap();
        let s = GlobalStrings::new(GlobalConfig::new()).unwrap();
        let g = set.attach(&s).unwrap();
        let opts = Options::builder()
            .coding(Coding::ByteAligned)
            .strict(true)
            .preserve(exi::Preserve::LEXICAL_VALUES)
            .build()
            .unwrap();
        let mut w = Writer::new(Vec::new(), WriterConfig::new(opts, &g)).unwrap();
        let mut x: XmlReader = XmlReader::new(XmlConfig::new(), &g);
        x.feed(xml.as_bytes());
        x.end_input();
        exi::transcode(&mut x, &mut w).map(|_| w.into_sink())
    };
    let xsi = r#"xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance""#;
    let exi = write(
        "",
        "",
        &format!(r#"<e {xsi} xsi:type="Derived"><a/><b/></e>"#),
    )
    .unwrap();
    assert!(exi.windows(7).any(|w| w == b"Derived"), "a string");
    let e = write(
        r#"xmlns:t="urn:t" targetNamespace="urn:t""#,
        "t:",
        &format!(r#"<t:e xmlns:t="urn:t" {xsi} xsi:type="t:Derived"><a/><b/></t:e>"#),
    )
    .unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Unencodable, "{e}");
}

/// A self-contained element in a schema-informed document starts a
/// schema-informed fragment (EXI §8.5.4.4.1): its name comes from
/// FragmentContent, and it keeps its declared type.
#[test]
fn self_contained_elements_with_a_schema() {
    let set = GrammarSet::from_xsd(&schema(
        "",
        r#"<xs:element name="doc"><xs:complexType><xs:sequence maxOccurs="unbounded">
             <xs:element name="note" type="xs:int"/>
           </xs:sequence></xs:complexType></xs:element>"#,
    ))
    .unwrap();
    let s = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let g = set.attach(&s).unwrap();
    let opts = Options::builder()
        .coding(Coding::ByteAligned)
        .self_contained(true)
        .build()
        .unwrap();
    let mut w =
        Writer::new(Vec::new(), WriterConfig::new(opts.clone(), &g)).unwrap();
    w.start_element("doc").unwrap();
    w.start_element("note").unwrap();
    w.event(&exi::Event::SelfContained).unwrap();
    w.text("42").unwrap();
    w.end_element().unwrap();
    w.start_element("note").unwrap();
    w.text("7").unwrap();
    w.end_element().unwrap();
    w.end_element().unwrap();
    w.end_document().unwrap();
    let mut r: Reader =
        Reader::new(ReaderConfig::new(&g).options(opts)).unwrap();
    r.feed(&w.into_sink());
    r.end_input();
    let mut got = Vec::new();
    while let Step::Event(e, _) = r.next().unwrap() {
        got.push(match e.to_owned() {
            OwnedEvent::StartElement(n) => {
                n.as_name().local_name().to_string()
            }
            OwnedEvent::SelfContained => "SC".into(),
            OwnedEvent::Characters(OwnedValue::Int(i)) => i.to_string(),
            OwnedEvent::EndElement(_) => "/".into(),
            _ => continue,
        });
    }
    assert_eq!(got, ["doc", "note", "SC", "42", "/", "note", "7", "/", "/"]);
}

/// An attribute AT(*) matches takes the type of its global declaration
/// (EXI §8.5.4.4.1), whether the wildcard is declared or undeclared. A
/// value the type cannot hold goes untyped. Grammars read from `.exig`
/// do the same.
#[test]
fn wildcard_attributes_take_global_types() {
    let compiled = GrammarSet::from_xsd(&schema(
        "",
        r#"<xs:attribute name="n" type="xs:int"/>
           <xs:element name="open"><xs:complexType><xs:anyAttribute processContents="lax"/></xs:complexType></xs:element>
           <xs:element name="closed"><xs:complexType/></xs:element>"#,
    ))
    .unwrap();
    #[cfg(feature = "exig")]
    {
        let exig = compiled.to_exig().unwrap();
        let read = GrammarSet::from_exig(&exig).unwrap();
        assert_eq!(read.to_exig().unwrap(), exig);
        global_types_apply(&read);
    }
    global_types_apply(&compiled);
}

fn global_types_apply(set: &GrammarSet) {
    let s = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let g = set.attach(&s).unwrap();
    let value = |strict: bool, xml: &str| -> exi::Result<OwnedValue> {
        let opts = Options::builder()
            .coding(Coding::ByteAligned)
            .strict(strict)
            .build()?;
        let mut x: XmlReader = XmlReader::new(XmlConfig::new(), &g);
        let mut w = Writer::new(Vec::new(), WriterConfig::new(opts, &g))?;
        x.feed(xml.as_bytes());
        x.end_input();
        exi::transcode(&mut x, &mut w)?;
        let mut r: Reader = Reader::new(ReaderConfig::new(&g))?;
        r.feed(&w.into_sink());
        r.end_input();
        loop {
            match r.next()? {
                Step::Event(e, _) => {
                    if let OwnedEvent::Attribute(_, v) = e.to_owned() {
                        return Ok(v);
                    }
                }
                _ => panic!("no attribute"),
            }
        }
    };
    let int = |v: &OwnedValue| matches!(v, OwnedValue::Int(5));
    assert!(int(&value(true, r#"<open n="5"/>"#).unwrap()));
    assert!(int(&value(false, r#"<open n="5"/>"#).unwrap()));
    assert!(int(&value(false, r#"<closed n="5"/>"#).unwrap()));
    let five = value(false, r#"<open n="five"/>"#).unwrap();
    assert!(matches!(five, OwnedValue::Str(ref s) if &**s == "five"));
    let e = value(true, r#"<open n="five"/>"#).unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Unencodable);
}

/// In a strict stream, xsi:type may name a type that does not derive
/// from the element's, or no type at all (EXI §8.5.4.4.2): the first
/// replaces the element's grammar, the second leaves it.
#[test]
fn strict_xsi_type_names_any_type() {
    let set = GrammarSet::from_xsd(&schema(
        "",
        r#"<xs:simpleType name="IntOrWord"><xs:union memberTypes="xs:int xs:NCName"/></xs:simpleType>
           <xs:complexType name="Pair"><xs:sequence><xs:element name="a"/></xs:sequence></xs:complexType>
           <xs:complexType name="Triple"><xs:complexContent><xs:extension base="Pair">
             <xs:sequence><xs:element name="b"/></xs:sequence>
           </xs:extension></xs:complexContent></xs:complexType>
           <xs:element name="u" type="IntOrWord"/>
           <xs:element name="p" type="Pair"/>"#,
    ))
    .unwrap();
    let s = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let g = set.attach(&s).unwrap();
    let xsi = r#"xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance""#;
    let xs = r#"xmlns:xs="http://www.w3.org/2001/XMLSchema""#;
    for xml in [
        format!(r#"<u {xsi} {xs} xsi:type="xs:integer">12345</u>"#),
        format!(r#"<p {xsi} xsi:type="Missing"><a/></p>"#),
    ] {
        let exi = encode(&g, &xml).unwrap();
        assert!(
            decode(&g, &exi).iter().any(|e| e.starts_with("@{http")),
            "{xml}"
        );
    }
    // A type that replaces the grammar governs the content.
    let e = encode(
        &g,
        &format!(r#"<u {xsi} {xs} xsi:type="xs:integer">word</u>"#),
    );
    assert_eq!(e.unwrap_err().kind(), ErrorKind::Unencodable);
}

#[test]
fn schema_order_follows_each_particle() {
    // a occurs in two particles. After c, SE(a) comes from the later
    // one, so its code follows SE(c) (EXI §8.5.4.3).
    let set = compile(
        "",
        r#"<xs:element name="r"><xs:complexType><xs:sequence>
             <xs:choice minOccurs="0" maxOccurs="unbounded">
               <xs:element name="a"/><xs:element name="b"/>
             </xs:choice>
             <xs:sequence minOccurs="0" maxOccurs="unbounded">
               <xs:element name="c"/>
               <xs:element name="a" minOccurs="0" maxOccurs="unbounded"/>
             </xs:sequence>
           </xs:sequence></xs:complexType></xs:element>"#,
    )
    .unwrap();
    let s = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let g = set.attach(&s).unwrap();
    let after_c = |next: &str| {
        let e = encode(&g, &format!("<r><c/><{next}/></r>")).unwrap();
        e[e.len() - 3]
    };
    // SE(c) 0, SE(a) 1, EE 2: one byte each when byte-aligned.
    assert_eq!((after_c("c"), after_c("a")), (0, 1));
}

/// In a fragment, a name declared with two types uses the element
/// fragment grammar (EXI §8.5.3): its text, and an attribute declared
/// with two types, are Strings, and it may be nil.
#[test]
fn fragments_relax_names_declared_twice() {
    let set = GrammarSet::from_xsd(&schema(
        "",
        r#"<xs:attribute name="a" type="xs:int"/>
           <xs:element name="e" type="xs:int"/>
           <xs:element name="holder"><xs:complexType><xs:sequence>
             <xs:element name="e" type="xs:string"/>
           </xs:sequence><xs:attribute name="a" type="xs:date"/></xs:complexType></xs:element>"#,
    ))
    .unwrap();
    let s = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let g = set.attach(&s).unwrap();
    let xml = r#"<e xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" a="neither">text<e xsi:nil="true" a="x"/></e>"#;
    let opts = Options::builder()
        .coding(Coding::ByteAligned)
        .strict(true)
        .fragment(true)
        .build()
        .unwrap();
    let mut x: XmlReader = XmlReader::new(XmlConfig::new(), &g);
    let mut w = Writer::new(Vec::new(), WriterConfig::new(opts, &g)).unwrap();
    x.feed(xml.as_bytes());
    x.end_input();
    assert!(matches!(exi::transcode(&mut x, &mut w), Ok(Status::End)));
    let xsi = "http://www.w3.org/2001/XMLSchema-instance";
    assert_eq!(
        decode(&g, &w.into_sink()),
        [
            "<{}e".to_string(),
            "@{}a=neither".into(),
            "text".into(),
            "<{}e".into(),
            format!("@{{{xsi}}}nil=true"),
            "@{}a=x".into(),
            ">".into(),
            ">".into(),
        ]
    );
}

/// A member of a substitution group without a type takes the head's.
#[test]
fn substitution_members_inherit_the_head_type() {
    let set = GrammarSet::from_xsd(&schema(
        "",
        r#"<xs:complexType name="T"><xs:attribute name="v" use="required"/></xs:complexType>
           <xs:element name="head" type="T"/>
           <xs:element name="mid" substitutionGroup="head"/>
           <xs:element name="leaf" substitutionGroup="mid"/>
           <xs:element name="r"><xs:complexType><xs:sequence>
             <xs:element ref="head" maxOccurs="unbounded"/>
           </xs:sequence></xs:complexType></xs:element>"#,
    ))
    .unwrap();
    assert!(fits(&set, r#"<r><head v="1"/><leaf v="3"/></r>"#));
    assert!(!fits(&set, "<r><leaf/></r>")); // T needs v
}

#[test]
fn element_and_attribute_forms() {
    let set = GrammarSet::from_xsd(&schema(
        r#"targetNamespace="urn:f""#,
        r#"<xs:element name="r"><xs:complexType><xs:sequence>
             <xs:element name="u"/><xs:element name="q" form="qualified"/>
           </xs:sequence>
           <xs:attribute name="a"/><xs:attribute name="b" form="qualified"/>
           </xs:complexType></xs:element>"#,
    ))
    .unwrap();
    assert!(set.name_id("", "u").is_some() && set.name_id("urn:f", "u").is_none());
    assert!(set.name_id("urn:f", "q").is_some());
    assert!(set.name_id("", "a").is_some() && set.name_id("urn:f", "b").is_some());
    assert!(fits(&set, r#"<f:r xmlns:f="urn:f" a="1" f:b="2"><u/><f:q/></f:r>"#));
    assert!(!fits(&set, r#"<f:r xmlns:f="urn:f"><f:u/><f:q/></f:r>"#));

    let qualified = GrammarSet::from_xsd(&schema(
        r#"targetNamespace="urn:f" elementFormDefault="qualified" attributeFormDefault="qualified""#,
        r#"<xs:element name="r"><xs:complexType><xs:sequence><xs:element name="u"/></xs:sequence>
           <xs:attribute name="a"/></xs:complexType></xs:element>"#,
    ))
    .unwrap();
    assert!(qualified.name_id("urn:f", "u").is_some());
    assert!(qualified.name_id("urn:f", "a").is_some());
}

#[test]
fn enumeration_matches_the_base_value() {
    for (base, facet, equivalent, different) in [
        ("integer", "0", "-0", "2"),
        ("int", "+01", "1", "10"),
        ("float", "1.0", "1.000", "1.01"),
        ("double", "1", "1.0e0", "9223372036854775808"),
        ("decimal", "1.00", "+01", "1.001"),
        ("boolean", "true", "1", "2"),
        ("string", "1", "1", "+1"),
    ] {
        let first = if base == "boolean" { "false" } else { "3" };
        let set = compile("", &format!(
            r#"<xs:element name="n"><xs:simpleType><xs:restriction base="xs:{base}">
                <xs:enumeration value="{first}"/><xs:enumeration value="{facet}"/>
               </xs:restriction></xs:simpleType></xs:element>"#
        )).unwrap();
        let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
        let g = set.attach(&strings).unwrap();
        let write = |s| encode(&g, &format!("<n>{s}</n>"));
        assert_eq!(write(equivalent).unwrap(), write(facet).unwrap(), "{base}");
        assert_eq!(kind(write(different)), ErrorKind::Unencodable, "{base}");
    }
}

#[test]
fn signed_integers_beyond_i64() {
    let set = compile("", r#"<xs:element name="n" type="xs:integer"/>"#).unwrap();
    check(&set, &[
        ("<n>9223372036854775808</n>", true),
        ("<n>-9223372036854775809</n>", true),
        ("<n>-100000000000000000000000</n>", true),
        ("<n>-68168168468468435168168468468468846</n>", true),
    ]);
}

#[cfg(feature = "exig")]
#[test]
fn enumerations_on_special_bases() {
    let set = GrammarSet::from_xsd(&schema(
        r#"targetNamespace="urn:t" xmlns:t="urn:t""#,
        r#"<xs:simpleType name="U"><xs:union memberTypes="xs:int xs:date"/></xs:simpleType>
           <xs:simpleType name="L"><xs:list itemType="xs:int"/></xs:simpleType>
           <xs:simpleType name="onInt"><xs:restriction base="xs:int">
             <xs:enumeration value="1"/><xs:enumeration value="2"/></xs:restriction></xs:simpleType>
           <xs:simpleType name="onUnion"><xs:restriction base="t:U">
             <xs:enumeration value="1"/><xs:enumeration value="2"/></xs:restriction></xs:simpleType>
           <xs:simpleType name="onQName"><xs:restriction base="xs:QName">
             <xs:enumeration value="t:a"/></xs:restriction></xs:simpleType>
           <xs:simpleType name="onList"><xs:restriction base="t:L">
             <xs:enumeration value="1 2"/></xs:restriction></xs:simpleType>"#,
    ))
    .unwrap();
    for (name, want) in [
        ("onInt", "enumeration"),
        ("onUnion", "string"),
        ("onQName", "string"),
        ("onList", "list"),
    ] {
        assert_eq!(rep(&set, name), want, "{name}");
    }
}

#[cfg(feature = "exig")]
/// An enumeration restricted again has only its own values.
#[test]
fn enumeration_restricted_again() {
    let set = GrammarSet::from_xsd(&schema(
        r#"targetNamespace="urn:t" xmlns:t="urn:t""#,
        r#"<xs:simpleType name="A"><xs:restriction base="xs:string">
             <xs:enumeration value="x"/><xs:enumeration value="y"/><xs:enumeration value="z"/>
           </xs:restriction></xs:simpleType>
           <xs:simpleType name="B"><xs:restriction base="t:A">
             <xs:enumeration value="x"/><xs:enumeration value="z"/>
           </xs:restriction></xs:simpleType>
           <xs:element name="b" type="t:B"/>"#,
    ))
    .unwrap();
    let text = exig_text(&set);
    assert!(text.contains("<value>x</value><value>z</value></enumeration>"), "{text}");
    assert!(fits(&set, r#"<t:b xmlns:t="urn:t">z</t:b>"#));
    assert!(!fits(&set, r#"<t:b xmlns:t="urn:t">y</t:b>"#));
}

#[cfg(feature = "exig")]
/// A pattern that allows few characters gives the string a restricted character set.
#[test]
fn patterns_give_restricted_character_sets() {
    let with = |pattern: &str| {
        exig_text(
            &GrammarSet::from_xsd(&schema(
                r#"targetNamespace="urn:t""#,
                &format!(
                    r#"<xs:simpleType name="S"><xs:restriction base="xs:string">
                         <xs:pattern value="{pattern}"/></xs:restriction></xs:simpleType>"#
                ),
            ))
            .unwrap(),
        )
    };
    assert!(with("[0-9]{3}").contains("0123456789"));
    assert!(!with(".*").contains("0123456789"));
}

#[test]
fn cyclic_definitions_return_schema_error() {
    let compile = |body: &str| GrammarSet::from_xsd(&schema("", body));
    for body in [
        // Cyclic model group (direct and mutual).
        r#"<xs:group name="G"><xs:sequence><xs:group ref="G"/></xs:sequence></xs:group>
           <xs:element name="r"><xs:complexType><xs:group ref="G"/></xs:complexType></xs:element>"#,
        r#"<xs:group name="A"><xs:sequence><xs:group ref="B"/></xs:sequence></xs:group>
           <xs:group name="B"><xs:sequence><xs:group ref="A"/></xs:sequence></xs:group>
           <xs:element name="r"><xs:complexType><xs:group ref="A"/></xs:complexType></xs:element>"#,
        // Cyclic attribute group (direct and mutual).
        r#"<xs:attributeGroup name="AG"><xs:attributeGroup ref="AG"/></xs:attributeGroup>
           <xs:element name="r"><xs:complexType><xs:attributeGroup ref="AG"/></xs:complexType></xs:element>"#,
        r#"<xs:attributeGroup name="A"><xs:attributeGroup ref="B"/></xs:attributeGroup>
           <xs:attributeGroup name="B"><xs:attributeGroup ref="A"/></xs:attributeGroup>
           <xs:element name="r"><xs:complexType><xs:attributeGroup ref="A"/></xs:complexType></xs:element>"#,
        // Cyclic complexType derivation.
        r#"<xs:complexType name="A"><xs:complexContent><xs:extension base="B"/></xs:complexContent></xs:complexType>
           <xs:complexType name="B"><xs:complexContent><xs:extension base="A"/></xs:complexContent></xs:complexType>"#,
        r#"<xs:complexType name="A"><xs:simpleContent><xs:extension base="A"/></xs:simpleContent></xs:complexType>"#,
        // Cyclic simpleType restriction and list.
        r#"<xs:simpleType name="S"><xs:restriction base="S"/></xs:simpleType>"#,
        r#"<xs:simpleType name="L"><xs:list itemType="L"/></xs:simpleType>"#,
        // Cyclic substitutionGroup.
        r#"<xs:element name="a" substitutionGroup="b"/>
           <xs:element name="b" substitutionGroup="a"/>"#,
    ] {
        let e = compile(body).unwrap_err();
        assert_eq!(e.kind(), ErrorKind::Schema, "{body}: {e}");
    }

    // Non-cyclic diamond/repeated group references still succeed.
    let dag = compile(
        r#"<xs:group name="Leaf"><xs:sequence><xs:element name="x" type="xs:int"/></xs:sequence></xs:group>
           <xs:attributeGroup name="BaseAttr"><xs:attribute name="id" type="xs:int"/></xs:attributeGroup>
           <xs:attributeGroup name="A1"><xs:attributeGroup ref="BaseAttr"/></xs:attributeGroup>
           <xs:attributeGroup name="A2"><xs:attributeGroup ref="BaseAttr"/></xs:attributeGroup>
           <xs:element name="r"><xs:complexType>
             <xs:sequence><xs:group ref="Leaf"/><xs:group ref="Leaf"/></xs:sequence>
             <xs:attributeGroup ref="A1"/><xs:attributeGroup ref="A2"/>
           </xs:complexType></xs:element>"#,
    )
    .unwrap();
    assert!(fits(&dag, r#"<r id="1"><x>1</x><x>2</x></r>"#));
}

#[test]
fn all_with_group_and_wildcard() {
    let set = GrammarSet::from_xsd(&schema(
        "",
        r#"<xs:group name="Pair"><xs:sequence>
             <xs:element name="a" type="xs:int"/>
             <xs:element name="b" type="xs:int"/>
           </xs:sequence></xs:group>
           <xs:element name="r"><xs:complexType><xs:all>
             <xs:group ref="Pair"/>
             <xs:element name="c" type="xs:int"/>
           </xs:all></xs:complexType></xs:element>"#,
    ))
    .unwrap();
    assert!(fits(&set, "<r><c>3</c><a>1</a><b>2</b></r>"));
    assert!(fits(&set, "<r><b>2</b><c>3</c></r>"));
}

#[cfg(feature = "exig")]
#[test]
fn recursive_type_survives_compiled_grammar_reload() {
    let source = schema(
        "",
        r#"
        <xs:complexType name="Tree">
          <xs:sequence><xs:element name="leaf" type="Tree" minOccurs="0" maxOccurs="unbounded"/></xs:sequence>
          <xs:attribute name="label" type="xs:string" use="required"/>
        </xs:complexType>
        <xs:element name="tree" type="Tree"/>
    "#,
    );
    let set = GrammarSet::from_xsd(&source).unwrap();
    let loaded = GrammarSet::from_exig(&set.to_exig().unwrap()).unwrap();
    assert!(fits(
        &loaded,
        "<tree label='r'><leaf label='a'/><leaf label='b'><leaf label='c'/></leaf></tree>"
    ));
    assert!(!fits(&loaded, "<tree label='r'><leaf/></tree>"));
    assert!(!fits(&loaded, "<tree label='r'><other label='x'/></tree>"));
}

// Tests from the first XSD test branch (57a2600): includes and imports,
// derivations and content models through strict streams, representations
// read from the compiled grammars, and regex::char_set.

fn compile(attrs: &str, body: &str) -> exi::Result<GrammarSet> {
    GrammarSet::from_xsd(&schema(attrs, body))
}

fn kind<T>(r: exi::Result<T>) -> ErrorKind {
    match r {
        Ok(_) => panic!("expected an error"),
        Err(e) => e.kind(),
    }
}

/// XML text to a strict byte-aligned stream under `g`.
fn encode(g: &Grammars<'_>, xml: &str) -> exi::Result<Vec<u8>> {
    let opts =
        Options::builder().coding(Coding::ByteAligned).strict(true).build()?;
    let mut x: XmlReader = XmlReader::new(XmlConfig::new(), g);
    let mut w = Writer::new(Vec::new(), WriterConfig::new(opts, g))?;
    x.feed(xml.as_bytes());
    x.end_input();
    match exi::transcode(&mut x, &mut w)? {
        Status::End => Ok(w.into_sink()),
        Status::NeedInput => panic!("all input given"),
    }
}

/// Elements, attributes and non-blank text of a stream, as `<name`,
/// `@name=value`, text and `>`.
fn decode(g: &Grammars<'_>, exi: &[u8]) -> Vec<String> {
    let mut r: Reader = Reader::new(ReaderConfig::new(g)).unwrap();
    r.feed(exi);
    r.end_input();
    essence(&mut r)
}

/// What a strict stream keeps of a document, as `decode` writes it:
/// names with their namespace, attributes sorted, and text that is not
/// blank, trimmed.
fn essence(src: &mut impl EventSource) -> Vec<String> {
    let mut out = Vec::new();
    let mut attrs: Vec<String> = Vec::new();
    let mut buf = vec![0u8; 4096];
    loop {
        let e = match src.next().unwrap() {
            Step::Event(e, _) => e.to_owned(),
            Step::End => break,
            Step::NeedInput => panic!("all input given"),
        };
        if !matches!(e, OwnedEvent::Attribute(..)) {
            attrs.sort();
            out.append(&mut attrs);
        }
        match e {
            OwnedEvent::StartElement(n) => {
                let n = n.as_name();
                out.push(format!("<{{{}}}{}", n.uri(), n.local_name()))
            }
            OwnedEvent::Attribute(n, v) => {
                let n = n.as_name();
                attrs.push(format!(
                    "@{{{}}}{}={}",
                    n.uri(),
                    n.local_name(),
                    v.as_value().write_lexical(&mut buf).unwrap()
                ))
            }
            OwnedEvent::Characters(v) => {
                let t = v.as_value().write_lexical(&mut buf).unwrap().trim();
                if !t.is_empty() {
                    out.push(t.to_string());
                }
            }
            OwnedEvent::EndElement(_) => out.push(">".into()),
            _ => {}
        }
    }
    out
}

/// The elements, attributes and text of XML text, as `decode` writes
/// them.
fn xml_essence(g: &Grammars<'_>, xml: &str) -> Vec<String> {
    let mut x: XmlReader = XmlReader::new(XmlConfig::new(), g);
    x.feed(xml.as_bytes());
    x.end_input();
    essence(&mut x)
}

/// Checks each document against the schema: `true` ones must encode
/// strictly and read back with the elements and text they had, `false`
/// ones must be refused.
fn check(set: &GrammarSet, cases: &[(&str, bool)]) {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let g = set.attach(&strings).unwrap();
    for &(xml, ok) in cases {
        match (encode(&g, xml), ok) {
            (Ok(exi), true) => {
                assert_eq!(decode(&g, &exi), xml_essence(&g, xml), "{xml}")
            }
            (Err(e), false) => assert!(
                matches!(
                    e.kind(),
                    ErrorKind::Unencodable
                        | ErrorKind::State
                        | ErrorKind::Grammar
                ),
                "{xml}: {e}"
            ),
            (Ok(_), false) => panic!("accepted, should be refused: {xml}"),
            (Err(e), true) => {
                panic!("refused, should be accepted: {xml}: {e}")
            }
        }
    }
}

#[cfg(feature = "exig")]
/// The simple type representations of a set, as `.exig` XML elements,
/// in order. Types a schema declares come after the built-in ones.
fn reps(set: &GrammarSet) -> Vec<String> {
    let exig = set.to_exig().unwrap();
    let meta = exig_grammars().unwrap();
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let g = meta.attach(&strings).unwrap();
    let mut r: Reader = Reader::new(ReaderConfig::new(&g)).unwrap();
    r.feed(&exig);
    r.end_input();
    let mut w = XmlWriter::new(Vec::new(), XmlWriterConfig::new());
    assert_eq!(exi::transcode(&mut r, &mut w).unwrap(), Status::End);
    let xml = String::from_utf8(w.into_sink()).unwrap();
    let start = xml.find("<simpleTypes>").unwrap() + "<simpleTypes>".len();
    let end = xml.find("</simpleTypes>").unwrap();
    // Split the children at each top-level `<`; nested elements stay
    // with their parent.
    let mut out = Vec::new();
    let mut depth = 0;
    let mut cur = String::new();
    let body = &xml[start..end];
    let mut i = 0;
    while i < body.len() {
        let rest = &body[i..];
        let tag_end = rest.find('>').unwrap() + 1;
        let tag = &rest[..tag_end];
        if !tag.starts_with('<') {
            let lt = rest.find('<').unwrap();
            cur.push_str(&rest[..lt]);
            i += lt;
            continue;
        }
        cur.push_str(tag);
        if tag.starts_with("</") {
            depth -= 1;
        } else if !tag.ends_with("/>") {
            depth += 1;
        }
        if depth == 0 {
            out.push(std::mem::take(&mut cur));
        }
        i += tag_end;
    }
    out
}

#[cfg(feature = "exig")]
/// The representation of the one simple type the schema declares, which
/// `.exig` lists last. With several declared types the order is not the
/// declaration order: use [`reps`].
fn last_rep(attrs: &str, body: &str) -> String {
    reps(&compile(attrs, body).unwrap()).pop().unwrap()
}

// ----- documents
// -------------------------------------------------------------------------

#[test]
fn chameleon_include_takes_the_target_namespace() {
    let main = schema(
        r#"targetNamespace="urn:m" xmlns="urn:m" elementFormDefault="qualified""#,
        r#"<xs:include schemaLocation="parts.xsd"/><xs:element name="m" type="T"/>"#,
    );
    let parts = schema(
        "",
        r#"<xs:complexType name="T"><xs:sequence><xs:element name="c"/></xs:sequence></xs:complexType>"#,
    );
    let set = XsdCompiler::new()
        .document("main.xsd", &main)
        .document("parts.xsd", &parts)
        .compile("main.xsd")
        .unwrap();
    assert!(set.name_id("urn:m", "T").is_some());
    // The included document's elementFormDefault (unqualified) applies
    // to its locals.
    assert!(
        set.name_id("", "c").is_some() && set.name_id("urn:m", "c").is_none()
    );
    check(
        &set,
        &[
            (r#"<m xmlns="urn:m"><c xmlns=""/></m>"#, true),
            (r#"<m xmlns="urn:m"><c/></m>"#, false),
        ],
    );
}

#[test]
fn include_with_another_target_namespace_is_an_error() {
    let main = schema(
        r#"targetNamespace="urn:m""#,
        r#"<xs:include schemaLocation="o.xsd"/>"#,
    );
    let other = schema(r#"targetNamespace="urn:o""#, "");
    let r = XsdCompiler::new()
        .document("main.xsd", &main)
        .document("o.xsd", &other)
        .compile("main.xsd");
    assert_eq!(kind(r), ErrorKind::Schema);
}

#[test]
fn import_without_location_finds_the_namespace() {
    let main = schema(
        r#"targetNamespace="urn:m" xmlns:t="urn:t""#,
        r#"<xs:import namespace="urn:t"/><xs:element name="m" type="t:T"/>"#,
    );
    let types =
        schema(r#"targetNamespace="urn:t""#, r#"<xs:complexType name="T"/>"#);
    let set = XsdCompiler::new()
        .document("main.xsd", &main)
        .document("anywhere/types.xsd", &types)
        .compile("main.xsd")
        .unwrap();
    assert!(set.name_id("urn:t", "T").is_some());
}

#[test]
fn circular_includes_load_each_document_once() {
    let a = schema(
        r#"targetNamespace="urn:c""#,
        r#"<xs:include schemaLocation="b.xsd"/><xs:element name="a"/>"#,
    );
    let b = schema(
        r#"targetNamespace="urn:c""#,
        r#"<xs:include schemaLocation="a.xsd"/><xs:element name="b"/>"#,
    );
    let set = XsdCompiler::new()
        .document("a.xsd", &a)
        .document("b.xsd", &b)
        .compile("a.xsd")
        .unwrap();
    assert!(
        set.name_id("urn:c", "a").is_some()
            && set.name_id("urn:c", "b").is_some()
    );
}

#[test]
fn simple_content_extension_and_restriction() {
    let set = compile(
        "",
        r#"<xs:complexType name="Price"><xs:simpleContent><xs:extension base="xs:int">
             <xs:attribute name="currency" type="xs:string" use="required"/>
           </xs:extension></xs:simpleContent></xs:complexType>
           <xs:complexType name="Small"><xs:simpleContent><xs:restriction base="Price">
             <xs:maxInclusive value="9"/>
           </xs:restriction></xs:simpleContent></xs:complexType>
           <xs:element name="r"><xs:complexType><xs:sequence>
             <xs:element name="price" type="Price" minOccurs="0"/>
             <xs:element name="small" type="Small" minOccurs="0"/>
           </xs:sequence></xs:complexType></xs:element>"#,
    )
    .unwrap();
    check(
        &set,
        &[
            (r#"<r><price currency="EUR">12</price></r>"#, true),
            (r#"<r><price>12</price></r>"#, false), // required attribute
            (r#"<r><price currency="EUR">x</price></r>"#, false), // not an int
            (r#"<r><small currency="EUR">9</small></r>"#, true),
        ],
    );
}

#[test]
fn complex_content_extension_appends_to_the_base() {
    let set = compile(
        "",
        r#"<xs:complexType name="Base"><xs:sequence><xs:element name="a"/></xs:sequence>
             <xs:attribute name="x"/></xs:complexType>
           <xs:complexType name="Derived"><xs:complexContent><xs:extension base="Base">
             <xs:sequence><xs:element name="b"/></xs:sequence><xs:attribute name="y"/>
           </xs:extension></xs:complexContent></xs:complexType>
           <xs:element name="d" type="Derived"/>"#,
    )
    .unwrap();
    check(
        &set,
        &[
            (r#"<d x="1" y="2"><a/><b/></d>"#, true),
            (r#"<d><b/><a/></d>"#, false), // the base's particles come first
            (r#"<d><a/></d>"#, false),
        ],
    );
}

#[test]
fn complex_content_restriction_prohibits_attributes() {
    let set = compile(
        "",
        r#"<xs:complexType name="Base"><xs:sequence><xs:element name="a" minOccurs="0"/></xs:sequence>
             <xs:attribute name="x"/><xs:attribute name="y"/></xs:complexType>
           <xs:complexType name="R"><xs:complexContent><xs:restriction base="Base">
             <xs:sequence><xs:element name="a" minOccurs="0"/></xs:sequence>
             <xs:attribute name="y" use="prohibited"/>
           </xs:restriction></xs:complexContent></xs:complexType>
           <xs:element name="r" type="R"/>"#,
    )
    .unwrap();
    check(&set, &[(r#"<r x="1"><a/></r>"#, true), (r#"<r y="1"/>"#, false)]);
}

#[test]
fn all_accepts_any_order() {
    let set = compile(
        "",
        r#"<xs:element name="r"><xs:complexType><xs:all>
             <xs:element name="a"/><xs:element name="b"/>
           </xs:all></xs:complexType></xs:element>"#,
    )
    .unwrap();
    check(
        &set,
        &[
            ("<r><a/><b/></r>", true),
            ("<r><b/><a/></r>", true),
            ("<r><c/></r>", false),
        ],
    );
}

#[test]
fn group_and_attribute_group_references() {
    let set = compile(
        "",
        r#"<xs:group name="G"><xs:sequence><xs:element name="a"/><xs:element name="b"/></xs:sequence></xs:group>
           <xs:attributeGroup name="AG"><xs:attribute name="x" use="required"/></xs:attributeGroup>
           <xs:element name="r"><xs:complexType><xs:group ref="G"/><xs:attributeGroup ref="AG"/></xs:complexType></xs:element>"#,
    )
    .unwrap();
    check(
        &set,
        &[
            (r#"<r x="1"><a/><b/></r>"#, true),
            ("<r><a/><b/></r>", false),
            (r#"<r x="1"><b/></r>"#, false),
        ],
    );
}

#[test]
fn wildcard_namespaces() {
    let any = |ns: &str| {
        compile(
            r#"targetNamespace="urn:t" elementFormDefault="qualified""#,
            &format!(
                r#"<xs:element name="r"><xs:complexType><xs:sequence>
                     <xs:any namespace="{ns}" processContents="skip" minOccurs="0"/>
                   </xs:sequence><xs:anyAttribute namespace="{ns}" processContents="skip"/></xs:complexType></xs:element>"#
            ),
        )
        .unwrap()
    };
    let tns = r#"<r xmlns="urn:t"><x/></r>"#;
    let local = r#"<r xmlns="urn:t"><x xmlns=""/></r>"#;
    let other = r#"<r xmlns="urn:t"><x xmlns="urn:o"/></r>"#;
    let at_other = r#"<r xmlns="urn:t" xmlns:o="urn:o" o:a="1"/>"#;
    let at_local = r#"<r xmlns="urn:t" a="1"/>"#;
    // EXI codes a negated constraint (##other) as SE(*) and AT(*), like
    // ##any, so a strict stream accepts every namespace there.
    for ns in ["##any", "##other"] {
        check(
            &any(ns),
            &[
                (tns, true),
                (local, true),
                (other, true),
                (at_other, true),
                (at_local, true),
            ],
        );
    }
    check(
        &any("##local"),
        &[
            (tns, false),
            (local, true),
            (other, false),
            (at_local, true),
            (at_other, false),
        ],
    );
    check(
        &any("##targetNamespace"),
        &[(tns, true), (local, false), (other, false)],
    );
    check(
        &any("urn:o ##local"),
        &[(tns, false), (local, true), (other, true), (at_other, true)],
    );
}

#[test]
fn substitution_groups_are_transitive() {
    let set = compile(
        "",
        r#"<xs:complexType name="T"><xs:attribute name="v" use="required"/></xs:complexType>
           <xs:element name="head" type="T"/>
           <xs:element name="mid" substitutionGroup="head"/>
           <xs:element name="leaf" substitutionGroup="mid"/>
           <xs:element name="r"><xs:complexType><xs:sequence>
             <xs:element ref="head" maxOccurs="unbounded"/>
           </xs:sequence></xs:complexType></xs:element>"#,
    )
    .unwrap();
    check(
        &set,
        &[
            (r#"<r><head v="1"/><mid v="2"/><leaf v="3"/></r>"#, true),
            ("<r><leaf/></r>", false), /* `leaf` has the head's type, which
                                        * needs `v` */
        ],
    );
}

#[test]
fn mixed_content() {
    let set = compile(
        "",
        r#"<xs:element name="p"><xs:complexType mixed="true"><xs:sequence>
             <xs:element name="b" minOccurs="0"/>
           </xs:sequence></xs:complexType></xs:element>
           <xs:element name="q"><xs:complexType><xs:sequence>
             <xs:element name="b" minOccurs="0"/>
           </xs:sequence></xs:complexType></xs:element>
           <xs:element name="e"><xs:complexType mixed="true"/></xs:element>"#,
    )
    .unwrap();
    check(
        &set,
        &[
            ("<p>one <b/> two</p>", true),
            ("<q>one <b/></q>", false),
            ("<e>text</e>", true),
        ],
    );
}

#[cfg(feature = "exig")]
fn int_rep(facets: &str) -> String {
    last_rep(
        "",
        &format!(
            r#"<xs:simpleType name="S"><xs:restriction base="xs:integer">{facets}</xs:restriction></xs:simpleType>"#
        ),
    )
}

#[cfg(feature = "exig")]
#[test]
fn integers_of_4096_values_or_fewer_are_n_bit() {
    let range = |lo: &str, hi: &str| {
        int_rep(&format!(
            r#"<xs:minInclusive value="{lo}"/><xs:maxInclusive value="{hi}"/>"#
        ))
    };
    assert_eq!(
        range("0", "4095"),
        r#"<boundedInteger maxInclusive="4095" minInclusive="0"/>"#
    );
    assert_eq!(range("0", "4096"), "<unsignedInteger/>");
    assert_eq!(
        range("-2048", "2047"),
        r#"<boundedInteger maxInclusive="2047" minInclusive="-2048"/>"#
    );
    assert_eq!(range("-2049", "2047"), "<integer/>");
    assert_eq!(
        range("+10", "+20"),
        r#"<boundedInteger maxInclusive="20" minInclusive="10"/>"#
    );
    let exclusive = int_rep(
        r#"<xs:minExclusive value="-1"/><xs:maxExclusive value="10"/>"#,
    );
    assert_eq!(
        exclusive,
        r#"<boundedInteger maxInclusive="9" minInclusive="0"/>"#
    );
    assert_eq!(
        int_rep(r#"<xs:minInclusive value="5"/>"#),
        "<unsignedInteger/>"
    );
    assert_eq!(int_rep(r#"<xs:maxInclusive value="5"/>"#), "<integer/>");
}

#[cfg(feature = "exig")]
#[test]
fn boolean_with_a_pattern_has_two_bits() {
    let pattern = last_rep(
        "",
        r#"<xs:simpleType name="S"><xs:restriction base="xs:boolean"><xs:pattern value="true|false"/></xs:restriction></xs:simpleType>"#,
    );
    assert_eq!(pattern, "<booleanPattern/>");
    let plain = last_rep(
        "",
        r#"<xs:simpleType name="S"><xs:restriction base="xs:boolean"><xs:whiteSpace value="collapse"/></xs:restriction></xs:simpleType>"#,
    );
    assert_eq!(plain, "<boolean/>");
}

#[cfg(feature = "exig")]
#[test]
fn enumeration_restricted_again_keeps_its_values() {
    let set = compile(
        "",
        r#"<xs:simpleType name="A"><xs:restriction base="xs:string">
             <xs:enumeration value="x"/><xs:enumeration value="y"/><xs:enumeration value="z"/>
           </xs:restriction></xs:simpleType>
           <xs:simpleType name="B"><xs:restriction base="A">
             <xs:enumeration value="x"/><xs:enumeration value="z"/>
           </xs:restriction></xs:simpleType>
           <xs:element name="b" type="B"/>"#,
    )
    .unwrap();
    let r = reps(&set);
    let b = "<value>x</value><value>z</value></enumeration>";
    assert!(
        r.iter().any(|e| e.starts_with("<enumeration") && e.ends_with(b)),
        "{r:?}"
    );
    check(&set, &[("<b>z</b>", true), ("<b>y</b>", false)]);
}

fn set(s: &str) -> Option<String> {
    char_set(s).map(|v| v.into_iter().collect())
}

#[test]
fn char_set_escapes_and_subtraction() {
    assert_eq!(set(r"[\-\]\\]").as_deref(), Some(r"-\]"));
    assert_eq!(set(r"\n\r\t").as_deref(), Some("\t\n\r"));
    assert_eq!(set(r"\(\)\|\.").as_deref(), Some("().|"));
    assert_eq!(set("[a-e-[bd]]").as_deref(), Some("ace"));
    assert_eq!(set("[ab-]").as_deref(), Some("-ab")); // a final `-` is itself
    assert_eq!(set(r"[\s]").as_deref(), Some("\t\n\r "));
}

#[test]
fn char_set_quantifiers() {
    for q in ["{2}", "{2,}", "{2,5}", "?", "*", "+"] {
        assert_eq!(set(&format!("a{q}")).as_deref(), Some("a"), "{q}");
    }
    assert_eq!(set("a{x}"), None);
    assert_eq!(set("a{2"), None);
}

#[test]
fn char_set_invalid_or_empty() {
    for p in ["", "[z-a]", "[a-", "(abc", "abc)", "[]", "*a", r"\"] {
        assert_eq!(set(p), None, "{p:?}");
    }
}

#[test]
fn char_set_size_limit() {
    // 255 characters make a set; 256 do not, in one range or several.
    assert_eq!(char_set("[\u{100}-\u{1FE}]").map(|s| s.len()), Some(255));
    assert_eq!(char_set("[\u{100}-\u{1FF}]"), None);
    assert_eq!(
        char_set("[\u{100}-\u{17F}][\u{180}-\u{1FE}]").map(|s| s.len()),
        Some(255)
    );
    assert_eq!(char_set("[\u{100}-\u{17F}][\u{180}-\u{1FF}]"), None);
}

#[test]
fn large_max_occurs_compile_quickly() {
    // Optional copies are nested, t{0,k} as (t (t …)?)?, so each copy
    // is followed only by the next: flat, t? t? … t?, each copy follows
    // every later one and the work grows with the cube of k.
    let body = |n: &str| {
        format!(
            r#"<xs:element name="r"><xs:complexType><xs:sequence>
              <xs:element name="a" maxOccurs="{n}"/>
              <xs:element name="b" minOccurs="0" maxOccurs="2"/>
            </xs:sequence></xs:complexType></xs:element>"#
        )
    };
    let start = std::time::Instant::now();
    let set = XsdCompiler::new()
        .document("s.xsd", &schema("", &body("20000")))
        .compile("s.xsd")
        .unwrap();
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
    let a = "<a/>".repeat(20000);
    assert!(fits(&set, &format!("<r>{a}<b/><b/></r>")));
    assert!(fits(&set, "<r><a/><a/></r>"));
    assert!(!fits(&set, &format!("<r>{a}<a/></r>")));
    assert!(!fits(&set, "<r><b/></r>"));
    // Past max_states, an error and not a long loop.
    for n in ["70000", "18446744073709551615"] {
        let err = XsdCompiler::new()
            .document("s.xsd", &schema("", &body(n)))
            .compile("s.xsd")
            .unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Limit, "{n}");
    }
}

/// A model with few states can still need a set of thousands of
/// positions in each state: the work, and not only the states, is
/// capped.
#[test]
fn wide_states_stop_at_a_limit() {
    // After k b elements, the copy each b is in is unknown.
    let body = r#"<xs:element name="r"><xs:complexType><xs:sequence>
          <xs:sequence minOccurs="22" maxOccurs="22">
            <xs:element name="a" minOccurs="0"/>
            <xs:sequence maxOccurs="82">
              <xs:element name="b"/>
              <xs:element name="c" minOccurs="0"/>
            </xs:sequence>
          </xs:sequence>
        </xs:sequence></xs:complexType></xs:element>"#;
    let start = std::time::Instant::now();
    let err = XsdCompiler::new()
        .document("s.xsd", &schema("", body))
        .compile("s.xsd")
        .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Limit);
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
    // Smaller, it compiles.
    let small = body.replace("22", "3").replace("82", "4");
    let set = XsdCompiler::new()
        .document("s.xsd", &schema("", &small))
        .compile("s.xsd")
        .unwrap();
    assert!(fits(&set, &format!("<r>{}</r>", "<b/>".repeat(12))));
    assert!(fits(&set, "<r><a/><b/><c/><b/><a/><b/><a/><b/></r>"));
    assert!(!fits(&set, &format!("<r>{}</r>", "<b/>".repeat(13))));
    assert!(!fits(&set, "<r><b/><b/></r>"));
}

/// Each copy of a wildcard matches every namespace it lists, so a short
/// schema can need copies times namespaces of work.
#[test]
fn namespace_lists_count_as_work() {
    let compile = |copies: usize, uris: usize| {
        let list: Vec<_> = (0..uris).map(|i| format!("u{i}")).collect();
        let body = format!(
            r#"<xs:element name="r"><xs:complexType>
              <xs:choice minOccurs="{copies}" maxOccurs="{copies}">
                <xs:any namespace="{}" processContents="lax"/>
              </xs:choice></xs:complexType></xs:element>"#,
            list.join(" ")
        );
        XsdCompiler::new()
            .document("s.xsd", &schema("", &body))
            .compile("s.xsd")
    };
    let start = std::time::Instant::now();
    let err = compile(20_000, 2_000).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Limit);
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
    // Smaller, it compiles.
    compile(20, 50).unwrap();
}

/// `xs:decimal` has no largest value. One that does not fit `Decimal`
/// is a `BigDecimal`.
#[cfg(feature = "bit-packed")]
#[test]
fn decimals_of_any_size() -> exi::Result<()> {
    let set = GrammarSet::from_xsd(
        br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
          <xs:element name="d" type="xs:decimal"/></xs:schema>"#,
    )?;
    let strings = GlobalStrings::new(GlobalConfig::new())?;
    let g = set.attach(&strings)?;
    for coding in [Coding::BitPacked, Coding::ByteAligned] {
        let options = Options::builder().coding(coding).strict(true).build()?;
        for (text, read) in [
            ("+018446744073709551616.50", "18446744073709551616.5"),
            ("18446744073709551615.5", "18446744073709551615.5"),
            ("-0.012345678901234567890", "-0.01234567890123456789"),
            ("-.00000000000000000000100", "-0.000000000000000000001"),
            ("-0.00000000000000000000000", "0.0"),
        ] {
            let config = WriterConfig::new(options.clone(), &g);
            let mut w = Writer::new(Vec::new(), config)?;
            w.start_element("d")?;
            w.text(text)?;
            w.end_element()?;
            w.end_document()?;
            let mut events = Vec::<OwnedEvent>::new();
            let config = ReaderConfig::new(&g);
            Reader::<64>::new(config)?.decode_all(&w.into_sink(), &mut events)?;
            let OwnedEvent::Characters(v) = &events[2] else {
                panic!("{:?}", events[2])
            };
            let mut buffer = [0; 64];
            assert_eq!(v.as_value().write_lexical(&mut buffer)?, read);
        }
    }
    Ok(())
}

/// References take no room in a schema, so a long chain of them is
/// limited apart from the nesting of its elements.
#[test]
fn chains_of_definitions() {
    let chain = |n: usize, link: &dyn Fn(usize) -> String, last: &str| {
        let body: String = (0..n).map(link).collect();
        GrammarSet::from_xsd(&schema("", &(body + last)))
            .map(|_| ())
            .map_err(|e| e.kind())
    };
    let types = |i: usize| {
        format!(
            r#"<xs:complexType name="t{i}"><xs:complexContent>
               <xs:extension base="t{}"/></xs:complexContent>
               </xs:complexType>"#,
            i + 1
        )
    };
    let groups = |i: usize| {
        format!(
            r#"<xs:group name="g{i}"><xs:sequence><xs:choice>
               <xs:sequence><xs:group ref="g{}"/></xs:sequence>
               </xs:choice></xs:sequence></xs:group>"#,
            i + 1
        )
    };
    let last_type = |n| format!(r#"<xs:complexType name="t{n}"/>"#);
    let last_group = |n| {
        format!(
            r#"<xs:group name="g{n}"><xs:sequence/></xs:group>
               <xs:complexType name="t"><xs:group ref="g0"/>
               </xs:complexType>"#
        )
    };
    assert_eq!(chain(120, &types, &last_type(120)), Ok(()));
    assert_eq!(chain(30, &groups, &last_group(30)), Ok(()));
    let limit = Err(ErrorKind::Limit);
    assert_eq!(chain(5000, &types, &last_type(5000)), limit);
    assert_eq!(chain(5000, &groups, &last_group(5000)), limit);
}

/// Facets hold for the text as `whiteSpace` leaves it, and what is
/// valid can be written strictly.
#[test]
fn white_space_comes_before_other_facets() {
    let set = compile(
        "",
        r#"<xs:simpleType name="Two"><xs:restriction base="xs:token">
             <xs:length value="2"/></xs:restriction></xs:simpleType>
           <xs:simpleType name="Raw"><xs:restriction base="xs:string">
             <xs:length value="2"/></xs:restriction></xs:simpleType>
           <xs:simpleType name="Words"><xs:restriction base="xs:token">
             <xs:enumeration value=" big  dog "/><xs:enumeration value="cat"/>
           </xs:restriction></xs:simpleType>
           <xs:simpleType name="Spaced"><xs:restriction base="xs:string">
             <xs:enumeration value=" a  b "/><xs:enumeration value="c"/>
           </xs:restriction></xs:simpleType>"#,
    )
    .unwrap();
    let check = |ty: &str, text: &str| {
        let st = set.simple_type_id("", ty).unwrap();
        set.check_simple_value(st, text).is_ok()
    };
    assert!(check("Two", " ab\n"));
    assert!(!check("Two", "a  b"));
    assert!(!check("Raw", " ab "));
    assert!(check("Raw", " a"));
    assert!(check("Words", "big dog"));
    assert!(check("Words", "\nbig \t dog"));
    assert!(!check("Words", "bigdog"));
    assert!(check("Spaced", " a  b "));
    assert!(!check("Spaced", "a b"));
    assert!(!check("Spaced", " c "));
}
