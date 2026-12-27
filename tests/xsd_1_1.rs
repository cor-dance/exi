// tests/xsd_1_1.rs
//
// XSD 1.1 tests
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! The XSD 1.1 constructs the compiler takes (the table in `exi::xsd`):
//! what the grammars accept, and that strict EXI streams carry it.
#![cfg(all(feature = "xsd", feature = "exig"))]

use exi::grammar::GrammarSet;
use exi::strings::{GlobalConfig, GlobalStrings};
use exi::validate::{ValidationMode, Validator};
use exi::xml::{XmlConfig, XmlReader};
use exi::xsd::XsdCompiler;
use exi::{
    Coding, ErrorKind, Event, EventSource, Options, Reader, ReaderConfig,
    Step, Writer, WriterConfig, transcode,
};

const XS: &str = "http://www.w3.org/2001/XMLSchema";

fn schema(attrs: &str, body: &str) -> Vec<u8> {
    format!(
        r#"<xs:schema xmlns:xs="{XS}"
          xmlns:vc="http://www.w3.org/2007/XMLSchema-versioning"
          {attrs}>{body}</xs:schema>"#
    )
    .into_bytes()
}

/// The grammars, after a round trip through `.exig`.
fn compile(attrs: &str, body: &str) -> GrammarSet {
    let set = GrammarSet::from_xsd(&schema(attrs, body)).unwrap();
    let again = GrammarSet::from_exig(&set.to_exig().unwrap()).unwrap();
    assert_eq!(set.digest().unwrap(), again.digest().unwrap());
    set
}

/// Whether `xml` is valid. A strict stream takes the same documents,
/// and gives their elements back.
fn valid(set: &GrammarSet, xml: &str) -> bool {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let g = set.attach(&strings).unwrap();
    let source = || -> XmlReader {
        XmlReader::from_slice(XmlConfig::new(), &g, xml.as_bytes())
    };
    let mut v = Validator::new(&g, ValidationMode::Strict).unwrap();
    let ok = transcode(&mut source(), &mut v).is_ok();

    let coding = Coding::ByteAligned;
    let opts = Options::builder().coding(coding).strict(true).build().unwrap();
    let config = WriterConfig::new(opts, &g);
    let mut w = Writer::new(Vec::new(), config).unwrap();
    let written = transcode(&mut source(), &mut w).is_ok();
    assert_eq!(ok, written, "{xml}");
    if ok {
        let mut r: Reader = Reader::new(ReaderConfig::new(&g)).unwrap();
        r.feed(&w.into_sink());
        r.end_input();
        assert_eq!(elements(&mut r), elements(&mut source()), "{xml}");
    }
    ok
}

fn elements(source: &mut impl EventSource) -> Vec<String> {
    let mut names = Vec::new();
    while let Step::Event(ev, _) = source.next().unwrap() {
        if let Event::StartElement(n) = ev {
            names.push(n.local_name().to_string());
        }
    }
    names
}

/// `<r>` with this content model, inside `xs:complexType`.
fn root(model: &str) -> GrammarSet {
    compile(
        "",
        &format!(
            r#"<xs:element name="r"><xs:complexType>{model}</xs:complexType></xs:element>
               <xs:element name="x"/><xs:element name="y"/>"#
        ),
    )
}

const AB: &str = r#"<xs:sequence><xs:element name="a"/><xs:element name="b"/></xs:sequence>"#;

#[test]
fn open_content() {
    let any = "<xs:any/>";
    let set = root(&format!("<xs:openContent>{any}</xs:openContent>{AB}"));
    assert!(valid(&set, "<r><a/><b/></r>"));
    assert!(valid(&set, "<r><x/><a/><y/><x/><b/><x/></r>"));
    assert!(!valid(&set, "<r><x/><a/></r>"));
    // The declared element comes before the wildcard.
    assert!(!valid(&set, "<r><b/><a/></r>"));

    let set = root(&format!(
        r#"<xs:openContent mode="suffix">{any}</xs:openContent>{AB}"#
    ));
    assert!(valid(&set, "<r><a/><b/><x/><y/></r>"));
    assert!(!valid(&set, "<r><x/><a/><b/></r>"));

    // No model, and xs:all.
    let set = root(&format!("<xs:openContent>{any}</xs:openContent>"));
    assert!(valid(&set, "<r/>") && valid(&set, "<r><x/><y/></r>"));
    let set = root(&format!(
        r#"<xs:openContent>{any}</xs:openContent>
           <xs:all><xs:element name="a"/></xs:all>"#
    ));
    assert!(valid(&set, "<r><x/><a/><y/></r>"));
}

/// A wildcard of the model and the open one both match: the element may
/// count for either.
#[test]
fn open_content_beside_a_wildcard() {
    for (model, open) in
        [("##any", "##any"), ("##local", "##any"), ("##any", "##local")]
    {
        let set = root(&format!(
            r#"<xs:openContent><xs:any namespace="{open}"/></xs:openContent>
               <xs:sequence><xs:any namespace="{model}"/><xs:element name="a"/></xs:sequence>"#
        ));
        assert!(valid(&set, "<r><x/><a/></r>"), "{model} {open}");
        assert!(valid(&set, "<r><x/><y/><x/><a/></r>"), "{model} {open}");
        assert!(!valid(&set, "<r><a/></r>"), "{model} {open}");
    }
}

#[test]
fn open_content_is_inherited() {
    let set = |own: &str| {
        compile(
            "",
            &format!(
                r#"<xs:element name="x"/><xs:element name="r" type="D"/>
                <xs:complexType name="B">
                  <xs:openContent><xs:any/></xs:openContent>
                  <xs:sequence><xs:element name="a"/></xs:sequence>
                </xs:complexType>
                <xs:complexType name="D"><xs:complexContent>{own}</xs:complexContent></xs:complexType>"#
            ),
        )
    };
    let b = r#"<xs:sequence><xs:element name="b"/></xs:sequence>"#;
    let extended =
        set(&format!(r#"<xs:extension base="B">{b}</xs:extension>"#));
    assert!(valid(&extended, "<r><a/><x/><b/><x/></r>"));
    // In an extension, "none" adds nothing and takes nothing away.
    let none = set(&format!(
        r#"<xs:extension base="B"><xs:openContent mode="none"/>{b}</xs:extension>"#
    ));
    assert!(valid(&none, "<r><a/><x/><b/></r>"));
    let restricted = set(
        r#"<xs:restriction base="B"><xs:sequence><xs:element name="a"/></xs:sequence></xs:restriction>"#,
    );
    assert!(valid(&restricted, "<r><a/></r>"));
    assert!(!valid(&restricted, "<r><a/><x/></r>"));
}

#[test]
fn default_open_content() {
    let set = |default: &str| {
        compile(
            "",
            &format!(
                r#"<xs:defaultOpenContent {default}><xs:any/></xs:defaultOpenContent>
                <xs:element name="x"/>
                <xs:element name="r"><xs:complexType>{AB}</xs:complexType></xs:element>
                <xs:element name="empty"><xs:complexType/></xs:element>
                <xs:element name="closed"><xs:complexType>
                  <xs:openContent mode="none"/>{AB}
                </xs:complexType></xs:element>"#
            ),
        )
    };
    let some = set("");
    assert!(valid(&some, "<r><a/><x/><b/></r>"));
    assert!(!valid(&some, "<empty><x/></empty>"));
    assert!(!valid(&some, "<closed><a/><x/><b/></closed>"));
    assert!(valid(&set(r#"appliesToEmpty="true""#), "<empty><x/></empty>"));
}

#[test]
fn all_groups() {
    let set = compile(
        "",
        r###"<xs:element name="x"/>
        <xs:group name="G"><xs:all><xs:element name="c"/></xs:all></xs:group>
        <xs:complexType name="B"><xs:all>
          <xs:element name="a" maxOccurs="unbounded"/>
          <xs:group ref="G"/>
        </xs:all></xs:complexType>
        <xs:element name="r"><xs:complexType><xs:complexContent><xs:extension base="B">
          <xs:all><xs:element name="b"/><xs:any notQName="a" notNamespace="urn:n"/></xs:all>
        </xs:extension></xs:complexContent></xs:complexType></xs:element>"###,
    );
    assert!(valid(&set, "<r><b/><a/><x/><c/><a/></r>"));
}

#[test]
fn attributes() {
    let set = compile(
        r#"defaultAttributes="common""#,
        r#"<xs:attributeGroup name="common"><xs:attribute name="id" type="xs:int"/></xs:attributeGroup>
        <xs:element name="r"><xs:complexType/></xs:element>
        <xs:element name="none"><xs:complexType defaultAttributesApply="false"/></xs:element>"#,
    );
    assert!(valid(&set, r#"<r id="1"/>"#));
    assert!(!valid(&set, r#"<r id="one"/>"#));
    assert!(!valid(&set, r#"<none id="1"/>"#));

    let set = root(
        r#"<xs:sequence><xs:element name="a" targetNamespace="urn:o"/></xs:sequence>
           <xs:attribute name="t" targetNamespace="urn:o"/>"#,
    );
    assert!(valid(&set, r#"<r xmlns:o="urn:o" o:t="1"><o:a/></r>"#));
    assert!(!valid(&set, "<r><a/></r>"));
}

#[test]
fn several_substitution_groups() {
    let set = compile(
        "",
        r#"<xs:element name="h" type="xs:int"/><xs:element name="i" type="xs:integer"/>
        <xs:element name="m" substitutionGroup="h i"/>
        <xs:element name="r"><xs:complexType><xs:sequence>
          <xs:element ref="h"/><xs:element ref="i"/>
        </xs:sequence></xs:complexType></xs:element>"#,
    );
    assert!(valid(&set, "<r><m>1</m><m>2</m></r>"));
    // The type is the first head's.
    let member = set.global_element("", "m").unwrap();
    assert_eq!(Some(member.ty), set.type_id(XS, "int"));
    for head in ["h", "i"] {
        assert!(set.substitutes("", "m", "", head), "{head}");
    }
    assert!(!set.substitutes("", "h", "", "i"));
}

#[test]
fn types() {
    let set = compile(
        "",
        r#"<xs:element name="stamp" type="xs:dateTimeStamp"/>
        <xs:element name="any" type="xs:anyAtomicType"/>
        <xs:element name="never" type="xs:error"/>
        <xs:simpleType name="Local"><xs:restriction base="xs:dateTime">
          <xs:explicitTimezone value="prohibited"/>
        </xs:restriction></xs:simpleType>
        <xs:simpleType name="Even"><xs:restriction base="xs:int">
          <xs:assertion test="$value mod 2 = 0"/>
        </xs:restriction></xs:simpleType>
        <xs:simpleType name="Wait"><xs:restriction base="xs:dayTimeDuration"/></xs:simpleType>
        <xs:simpleType name="Age"><xs:restriction base="xs:yearMonthDuration"/></xs:simpleType>"#,
    );
    let ok = |uri: &str, name: &str, text: &str| {
        let ty = set.simple_type_id(uri, name).unwrap();
        set.check_simple_value(ty, text).is_ok()
    };
    assert!(ok(XS, "dateTimeStamp", "2026-12-27T10:00:00Z"));
    assert!(!ok(XS, "dateTimeStamp", "2026-12-27T10:00:00"));
    assert!(ok("", "Local", "2026-12-27T10:00:00"));
    assert!(!ok("", "Local", "2026-12-27T10:00:00Z"));
    assert!(ok("", "Wait", "P1DT2H") && !ok("", "Wait", "P1Y"));
    assert!(ok("", "Age", "P1Y2M") && !ok("", "Age", "P1D"));
    assert!(ok("", "Even", "2") && !ok("", "Even", "two"));
    assert!(!ok(XS, "error", "") && !ok(XS, "error", "a"));

    // xsi:type may name any atomic type, and no list.
    let any = |ty: &str| {
        valid(
            &set,
            &format!(
                r#"<any xmlns:xs="{XS}" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xsi:type="xs:{ty}">1</any>"#
            ),
        )
    };
    assert!(any("int") && any("string"));
    assert!(valid(&set, "<any>1</any>"));

    // The names a set starts with are those of XSD 1.0.
    let plain = compile("", "");
    assert!(plain.type_id(XS, "dateTime").is_some());
    assert!(plain.type_id(XS, "dateTimeStamp").is_none());
}

#[test]
fn assertions_and_alternatives() {
    let set = compile(
        "",
        r#"<xs:complexType name="T"><xs:simpleContent><xs:extension base="xs:int">
             <xs:attribute name="kind"/><xs:assert test="@kind"/>
           </xs:extension></xs:simpleContent></xs:complexType>
        <xs:complexType name="U"><xs:simpleContent><xs:restriction base="T">
             <xs:assert test=". gt 0"/>
           </xs:restriction></xs:simpleContent></xs:complexType>
        <xs:element name="r" type="T">
          <xs:alternative test="@kind='u'" type="U"/>
          <xs:alternative type="xs:error"/>
        </xs:element>"#,
    );
    assert!(valid(&set, r#"<r kind="u">1</r>"#));
}

#[test]
fn conditional_inclusion() {
    let has = |vc: &str| {
        let body = format!(r#"<xs:element name="e" {vc}/>"#);
        compile("", &body).global_element("", "e").is_some()
    };
    for (vc, kept) in [
        (r#"vc:minVersion="1.1""#, true),
        (r#"vc:minVersion="1.2""#, false),
        (r#"vc:maxVersion="1.1""#, false),
        (r#"vc:minVersion="1.0" vc:maxVersion="3.2""#, true),
        (r#"vc:typeAvailable="xs:int xs:dateTimeStamp""#, true),
        (r#"vc:typeAvailable="xs:int xs:precisionDecimal""#, false),
        (r#"vc:typeAvailable="""#, true),
        (r#"vc:typeUnavailable="xs:int xs:precisionDecimal""#, true),
        (r#"vc:typeUnavailable="xs:int""#, false),
        (r#"vc:typeUnavailable="""#, false),
        (r#"vc:facetAvailable="xs:assertion xs:pattern""#, true),
        (r#"vc:facetAvailable="xs:maxScale""#, false),
        (r#"vc:facetUnavailable="xs:maxScale""#, true),
        (r#"vc:facetUnavailable="xs:pattern""#, false),
    ] {
        assert_eq!(has(vc), kept, "{vc}");
    }
    let set = compile(r#"vc:minVersion="2""#, r#"<xs:element name="e"/>"#);
    assert!(set.global_element("", "e").is_none());
}

#[test]
fn overrides() {
    let files = [
        (
            "outer.xsd",
            schema(
                "",
                r#"<xs:override schemaLocation="main.xsd">
                     <xs:simpleType name="T"><xs:restriction base="xs:boolean"/></xs:simpleType>
                   </xs:override>"#,
            ),
        ),
        (
            "main.xsd",
            schema(
                "",
                r#"<xs:override schemaLocation="lib.xsd">
                     <xs:simpleType name="T"><xs:restriction base="xs:int"/></xs:simpleType>
                     <xs:complexType name="Q"><xs:sequence><xs:element name="new"/></xs:sequence></xs:complexType>
                     <xs:element name="unmatched"/>
                   </xs:override>
                   <xs:element name="t" type="T"/>"#,
            ),
        ),
        (
            "lib.xsd",
            schema(
                "",
                r#"<xs:include schemaLocation="more.xsd"/>
                   <xs:simpleType name="T"><xs:restriction base="xs:date"/></xs:simpleType>
                   <xs:element name="kept" type="T"/>"#,
            ),
        ),
        (
            "more.xsd",
            schema(
                "",
                r#"<xs:complexType name="Q"><xs:sequence><xs:element name="old"/></xs:sequence></xs:complexType>
                   <xs:element name="q" type="Q"/>"#,
            ),
        ),
    ];
    let set = |main: &str| {
        let mut c = XsdCompiler::new();
        for (name, xsd) in &files {
            c = c.document(name, xsd);
        }
        c.compile(main).unwrap()
    };
    let main = set("main.xsd");
    assert!(valid(&main, "<t>1000</t>") && valid(&main, "<kept>1000</kept>"));
    assert!(!valid(&main, "<kept>2026-12-27</kept>"));
    // Included documents are overridden too.
    assert!(valid(&main, "<q><new/></q>") && !valid(&main, "<q><old/></q>"));
    // What replaces nothing is not added.
    assert!(main.global_element("", "unmatched").is_none());
    // The outer override wins.
    let outer = set("outer.xsd");
    assert!(valid(&outer, "<t>true</t>") && !valid(&outer, "<t>1000</t>"));
    assert!(valid(&outer, "<q><new/></q>"));

    let missing = schema("", r#"<xs:override schemaLocation="no.xsd"/>"#);
    let err = GrammarSet::from_xsd(&missing).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Schema);
}
