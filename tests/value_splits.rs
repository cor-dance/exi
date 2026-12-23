//! Every kind of value, with the stream cut at every octet: in two
//! pieces it reads as it does whole, and without the second piece it is
//! an error.
#![cfg(all(feature = "xsd", feature = "xml"))]

use exi::grammar::{GrammarSet, Grammars};
use exi::strings::{GlobalConfig, GlobalStrings};
use exi::xml::{XmlConfig, XmlReader};
use exi::{
    Coding, ErrorKind, Header, Options, OwnedEvent, Preserve, Reader,
    ReaderConfig, Status, Writer, WriterConfig,
};

/// Types derived here, by name.
const TYPES: &[(&str, &str)] = &[
    (
        "yes",
        r#"<xs:restriction base="xs:boolean"><xs:pattern value="true|false|1|0"/></xs:restriction>"#,
    ),
    (
        "digit",
        r#"<xs:restriction base="xs:integer"><xs:minInclusive value="-3"/><xs:maxInclusive value="300"/></xs:restriction>"#,
    ),
    (
        "vowels",
        r#"<xs:restriction base="xs:string"><xs:pattern value="[aeiou]*"/></xs:restriction>"#,
    ),
    (
        "color",
        r#"<xs:restriction base="xs:string"><xs:enumeration value="red"/><xs:enumeration value="green"/><xs:enumeration value="blue"/></xs:restriction>"#,
    ),
    ("ints", r#"<xs:list itemType="xs:integer"/>"#),
    ("words", r#"<xs:list itemType="xs:string"/>"#),
    ("days", r#"<xs:list itemType="xs:date"/>"#),
    ("reals", r#"<xs:list itemType="xs:double"/>"#),
    ("colors", r#"<xs:list itemType="color"/>"#),
];

/// A type, two values in canonical form and, between them, a repeat of
/// the first, which strings find in the string tables.
const VALUES: &[(&str, &str, &str)] = &[
    (
        "xs:string",
        "𐑓𐑳𐑒 𐑿",
        "a longer string, with more than sixty-four octets in all of it",
    ),
    ("xs:boolean", "true", "false"),
    ("yes", "true", "false"),
    ("digit", "-3", "300"),
    ("xs:byte", "-128", "127"),
    ("xs:unsignedByte", "0", "255"),
    ("xs:int", "-2147483648", "2147483647"),
    ("xs:long", "-9223372036854775808", "9223372036854775807"),
    ("xs:unsignedLong", "0", "18446744073709551615"),
    (
        "xs:integer",
        "-123456789012345678901234567890",
        "123456789012345678901234567890",
    ),
    ("xs:decimal", "-123456789.000123", "0.5"),
    ("xs:float", "-1.25E-7", "INF"),
    ("xs:double", "1.7976931348623157E308", "NaN"),
    ("xs:hexBinary", "00FF10AB", ""),
    ("xs:base64Binary", "AAEC/w==", ""),
    ("xs:dateTime", "2026-12-23T01:02:03.456Z", "-0044-03-15T23:59:59-05:30"),
    ("xs:date", "2026-12-23", "2026-12-23+14:00"),
    ("xs:time", "01:02:03", "23:59:59.000001Z"),
    ("xs:gYear", "2026", "-0001Z"),
    ("xs:gYearMonth", "2026-12", "2026-12Z"),
    ("xs:gMonth", "--12", "--01Z"),
    ("xs:gMonthDay", "--12-23", "--02-29Z"),
    ("xs:gDay", "---23", "---01Z"),
    ("vowels", "aeiou", "oui"),
    ("color", "red", "blue"),
    ("ints", "1 -300 123456789012345678901", "7"),
    ("words", "a b a c", "c a c"),
    ("days", "2026-12-23 2026-12-24Z", "2000-01-01"),
    ("reals", "1.5E0 -INF 2.5E-3", "0.0E0"),
    ("colors", "red blue red", "green"),
];

fn schema() -> GrammarSet {
    let mut x = String::from(
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
        <xs:complexType name="base"><xs:attribute name="n" type="xs:int"/></xs:complexType>
        <xs:complexType name="sub"><xs:complexContent><xs:extension base="base">
          <xs:sequence><xs:element name="in" type="xs:date"/></xs:sequence>
        </xs:extension></xs:complexContent></xs:complexType>"#,
    );
    for (name, body) in TYPES {
        x +=
            &format!(r#"<xs:simpleType name="{name}">{body}</xs:simpleType>"#);
    }
    x += r#"<xs:element name="r"><xs:complexType><xs:choice maxOccurs="unbounded">
        <xs:element name="b" type="base" nillable="true"/>"#;
    for (i, (ty, ..)) in VALUES.iter().enumerate() {
        x += &format!(
            r#"<xs:element name="e{i}"><xs:complexType><xs:simpleContent>
            <xs:extension base="{ty}"><xs:attribute name="v" type="{ty}"/></xs:extension>
            </xs:simpleContent></xs:complexType></xs:element>"#
        );
    }
    x += "</xs:choice></xs:complexType></xs:element></xs:schema>";
    GrammarSet::from_xsd(x.as_bytes()).unwrap()
}

fn encode(g: &Grammars<'_>, options: &Options, xml: &str) -> Vec<u8> {
    let cfg = WriterConfig::new(options.clone(), g)
        .header(Header::Bare { cookie: false });
    let mut w = Writer::new(Vec::new(), cfg).unwrap();
    let mut x: XmlReader = XmlReader::new(XmlConfig::new(), g);
    let mut rest = xml.as_bytes();
    loop {
        rest = &rest[x.feed(rest)..];
        if rest.is_empty() {
            x.end_input();
        }
        if exi::transcode(&mut x, &mut w).unwrap() == Status::End {
            return w.into_sink();
        }
    }
}

fn decode<const N: usize>(
    g: &Grammars<'_>,
    options: &Options,
    pieces: &mut dyn Iterator<Item = &[u8]>,
) -> exi::Result<Vec<OwnedEvent>> {
    let mut r =
        Reader::<N>::new(ReaderConfig::new(g).options(options.clone()))?;
    let mut events = Vec::new();
    for mut piece in pieces {
        while !piece.is_empty() {
            piece = &piece[r.feed(piece)..];
            exi::transcode(&mut r, &mut events)?;
        }
    }
    r.end_input();
    assert_eq!(exi::transcode(&mut r, &mut events)?, Status::End);
    Ok(events)
}

fn text(v: &exi::OwnedValue) -> String {
    let mut buf = [0; 256];
    v.as_value().write_lexical(&mut buf).unwrap().to_string()
}

/// The text of the values, attributes before content.
fn texts(events: &[OwnedEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            OwnedEvent::Attribute(_, v) | OwnedEvent::Characters(v) => {
                Some(text(v))
            }
            _ => None,
        })
        .collect()
}

fn check(g: &Grammars<'_>, options: &Options, xml: &str, expected: &[&str]) {
    let bytes = encode(g, options, xml);
    let what = format!("{:?} {xml}", options.coding());
    let whole = decode::<4096>(g, options, &mut [&bytes[..]].into_iter())
        .unwrap_or_else(|e| panic!("{what}: {e}"));
    assert_eq!(texts(&whole), expected, "{what}");
    for at in 0..bytes.len() {
        let (a, b) = bytes.split_at(at);
        let two = decode::<4096>(g, options, &mut [a, b].into_iter());
        assert_eq!(two.unwrap(), whole, "{what}: cut at {at}");
        let two = decode::<64>(g, options, &mut [a, b].into_iter());
        assert_eq!(two.unwrap(), whole, "{what}: cut at {at}, small ring");
        let one = decode::<4096>(g, options, &mut [a].into_iter());
        let kind = one.expect_err(&what).kind();
        assert_eq!(kind, ErrorKind::Truncated, "{what}: ends at {at}");
    }
    let single = decode::<64>(g, options, &mut bytes.chunks(1));
    assert_eq!(single.unwrap(), whole, "{what}: single octets");
}

fn all_options() -> Vec<Options> {
    let mut codings = vec![Coding::ByteAligned];
    if cfg!(feature = "bit-packed") {
        codings.push(Coding::BitPacked);
    }
    if cfg!(feature = "compression") {
        codings.extend([Coding::PreCompression, Coding::Compression]);
    }
    let mut all = Vec::new();
    for coding in codings {
        let o = || Options::builder().coding(coding);
        all.push(o().strict(true).build().unwrap());
        all.push(o().build().unwrap());
        all.push(o().block_size(2).build().unwrap());
        let lexical = Preserve::LEXICAL_VALUES;
        all.push(o().strict(true).preserve(lexical).build().unwrap());
    }
    all
}

#[test]
fn every_value_reads_the_same_in_pieces() {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let set = schema();
    let g = set.attach(&strings).unwrap();
    for options in all_options() {
        for (i, (_, a, b)) in VALUES.iter().enumerate() {
            let xml = format!(
                r#"<r><e{i} v="{a}">{a}</e{i}><e{i} v="{b}">{b}</e{i}></r>"#
            );
            // A strict stream needs the empty value; others end the
            // element early instead.
            let all = [*a, a, b, b];
            let n = if b.is_empty() && !options.strict() { 3 } else { 4 };
            check(&g, &options, &xml, &all[..n]);
        }
    }
}

#[test]
fn xsi_attributes_read_the_same_in_pieces() {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let set = schema();
    let g = set.attach(&strings).unwrap();
    let xml = r#"<r xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><b xsi:nil="true"/><b xsi:type="sub" n="5"><in>2026-12-23</in></b></r>"#;
    for options in all_options() {
        check(&g, &options, xml, &["true", "sub", "5", "2026-12-23"]);
    }
}

/// Names and values that no schema declares, and events only `Preserve`
/// keeps.
#[test]
fn schemaless_values_read_the_same_in_pieces() {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let set = GrammarSet::schemaless();
    let g = set.attach(&strings).unwrap();
    let xml =
        r#"<p:a xmlns:p="urn:p" p:k="v"><!--c--><?t d?>v<b k="v">w</b></p:a>"#;
    for options in all_options().iter().filter(|o| !o.strict()) {
        let keep = Preserve::PREFIXES | Preserve::COMMENTS | Preserve::PIS;
        let options = options.to_builder().preserve(keep).build().unwrap();
        check(&g, &options, xml, &["v", "v", "v", "w"]);
    }
}
