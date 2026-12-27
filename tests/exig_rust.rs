//! Rust made from `.exig` files: constant tables that code streams as the file does.
//! `EXIG_REGEN=1` writes `tests/support/fixed_tables.rs`.
#![cfg(all(feature = "exig", feature = "xsd"))]

use exi::grammar::{GrammarSet, exig::compile_to_rust};
use exi::strings::{GlobalConfig, GlobalStrings};
use exi::{Coding, EventSink, Options, Reader, ReaderConfig, Writer, WriterConfig};

/// One of each representation, production and flag.
const XSD: &str = r###"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"
    xmlns="urn:t" targetNamespace="urn:t" elementFormDefault="qualified">
  <xs:element name="r"><xs:complexType><xs:sequence>
    <xs:element name="small" type="Small" nillable="true"/>
    <xs:element name="color" type="Color" maxOccurs="unbounded"/>
    <xs:element name="code" type="Code" minOccurs="0"/>
    <xs:element name="line" type="Line"/>
    <xs:element name="days"><xs:simpleType><xs:list itemType="xs:date"/></xs:simpleType></xs:element>
    <xs:element name="bit"><xs:simpleType><xs:restriction base="xs:boolean">
      <xs:pattern value="0|1"/></xs:restriction></xs:simpleType></xs:element>
    <xs:element name="hex" type="xs:hexBinary"/>
    <xs:element name="p" type="Mixed"/>
    <xs:any namespace="urn:o" minOccurs="0"/>
    <xs:any namespace="##any" processContents="lax" minOccurs="0"/>
  </xs:sequence><xs:attribute name="at" type="xs:dateTime"/>
  <xs:anyAttribute namespace="urn:o"/></xs:complexType></xs:element>
  <xs:element name="small" type="xs:string"/>
  <xs:attribute name="global" type="xs:decimal"/>
  <xs:complexType name="Mixed" mixed="true">
    <xs:choice minOccurs="0" maxOccurs="unbounded"><xs:element name="b" type="Mixed"/></xs:choice>
    <xs:anyAttribute/></xs:complexType>
  <xs:simpleType name="Small"><xs:restriction base="xs:int">
    <xs:minInclusive value="-5"/><xs:maxInclusive value="9"/></xs:restriction></xs:simpleType>
  <xs:simpleType name="Color"><xs:restriction base="xs:token">
    <xs:enumeration value="red"/><xs:enumeration value="&quot;\ é"/></xs:restriction></xs:simpleType>
  <xs:simpleType name="Code"><xs:restriction base="xs:string">
    <xs:pattern value="['\\a-c]*"/></xs:restriction></xs:simpleType>
  <xs:simpleType name="Line"><xs:restriction base="xs:normalizedString"/></xs:simpleType>
</xs:schema>"###;

fn fixed() -> exi::Result<GrammarSet> {
    include!("support/fixed_tables.rs")
}

#[test]
fn fixed_tables_are_current() {
    let file = GrammarSet::from_xsd(XSD.as_bytes()).unwrap().to_exig().unwrap();
    let source = compile_to_rust(&file).unwrap();
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/fixed_tables.rs");
    if std::env::var("EXIG_REGEN").is_ok() {
        std::fs::write(path, &source).unwrap();
    }
    assert_eq!(std::fs::read_to_string(path).unwrap(), source, "run with EXIG_REGEN=1");
}

/// The tables hold all the file does, and code the same streams, also as fragments: those
/// use a grammar the file leaves out.
#[test]
fn fixed_tables_code_as_the_file() {
    let file = GrammarSet::from_xsd(XSD.as_bytes()).unwrap().to_exig().unwrap();
    let (loaded, fixed) = (GrammarSet::from_exig(&file).unwrap(), fixed().unwrap());
    assert_eq!(fixed.to_exig().unwrap(), file);
    assert_eq!(fixed.stats(), loaded.stats());
    assert_eq!(fixed.is_closed(), loaded.is_closed());

    let t = |local| ("urn:t", local);
    for (strict, fragment) in [(true, false), (false, false), (true, true), (false, true)] {
        let encode = |set: &GrammarSet| {
            let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
            let g = set.attach(&strings).unwrap();
            let options = Options::builder()
                .coding(Coding::ByteAligned)
                .strict(strict)
                .fragment(fragment)
                .build()
                .unwrap();
            let config = WriterConfig::new(options, &g);
            let mut w = Writer::new(Vec::new(), config).unwrap();
            if fragment {
                w.start_element(t("small")).unwrap();
                w.text("7").unwrap();
                w.end_element().unwrap();
            }
            w.start_element(t("r")).unwrap();
            w.attribute("at", "2026-12-27T00:00:00Z").unwrap();
            w.attribute(("urn:o", "x"), "y").unwrap();
            for (name, value) in [
                ("small", "7"),
                ("color", "red"),
                ("color", "\"\\ é"),
                ("code", "ab'\\"),
                ("line", "a b"),
                ("days", "2026-12-27 2026-12-28"),
                ("bit", "1"),
                ("hex", "00FF"),
            ] {
                w.start_element(t(name)).unwrap();
                w.text(value).unwrap();
                w.end_element().unwrap();
            }
            w.start_element(t("p")).unwrap();
            w.attribute(("urn:t", "global"), "1.50").unwrap();
            w.text("x").unwrap();
            w.end_element().unwrap();
            w.start_element(("urn:o", "any")).unwrap();
            w.end_element().unwrap();
            w.end_element().unwrap();
            w.end_document().unwrap();
            let bytes = w.into_sink();

            let mut r: Reader = Reader::new(ReaderConfig::new(&g)).unwrap();
            r.feed(&bytes);
            r.end_input();
            let mut events: Vec<exi::OwnedEvent> = Vec::new();
            exi::transcode(&mut r, &mut events).unwrap();
            (bytes, events)
        };
        assert_eq!(encode(&fixed), encode(&loaded), "{strict} {fragment}");
    }
}
