//! XML 1.1 and Namespaces in XML 1.1: line ends, control characters
//! and prefixes that lose their binding, read, kept and written.
#![cfg(all(feature = "xml", feature = "dom"))]

use exi::dom::Document;
use exi::grammar::GrammarSet;
use exi::strings::{GlobalConfig, GlobalStrings};
use exi::xml::{XmlConfig, XmlReader, XmlWriterConfig};
use exi::{Coding, ErrorKind, Options, Preserve, Step};

/// The attribute values and text of a document, fed `chunk` bytes at a
/// time.
fn text(xml: &[u8], chunk: usize) -> exi::Result<String> {
    let strings = GlobalStrings::new(GlobalConfig::new())?;
    let set = GrammarSet::schemaless();
    let grammars = set.attach(&strings)?;
    let mut r = XmlReader::<64>::new(XmlConfig::new(), &grammars);
    let (mut rest, mut out) = (xml, String::new());
    loop {
        let n = r.feed(&rest[..rest.len().min(chunk)]);
        rest = &rest[n..];
        if rest.is_empty() {
            r.end_input();
        }
        loop {
            match r.next()? {
                Step::Event(
                    exi::Event::Characters(v) | exi::Event::Attribute(_, v),
                    _,
                ) => {
                    out.push_str(v.as_str().unwrap());
                }
                Step::Event(..) => {}
                Step::End => return Ok(out),
                Step::NeedInput => break,
            }
        }
    }
}

/// [`text`], the same however the input is cut and whichever way the
/// document is read.
fn read(xml: &[u8]) -> exi::Result<String> {
    let whole = text(xml, xml.len());
    for chunk in 1..xml.len().min(64) {
        let cut = text(xml, chunk);
        match (&whole, &cut) {
            (Ok(a), Ok(b)) => assert_eq!(a, b, "chunks of {chunk}"),
            (Err(a), Err(b)) => assert_eq!(a.kind(), b.kind()),
            _ => panic!("chunks of {chunk}: {whole:?}, {cut:?}"),
        }
    }
    let strings = GlobalStrings::new(GlobalConfig::new())?;
    let tree = Document::parse_xml(&strings, xml);
    assert_eq!(tree.is_ok(), whole.is_ok(), "{whole:?}");
    whole
}

fn v11(rest: &str) -> String {
    format!("<?xml version=\"1.1\"?>{rest}")
}

#[test]
fn line_ends() {
    let doc = "<a b='x\u{85}y\u{2028}z'>1\r\n2\r\u{85}3\r4\u{85}5\u{2028}6\
               \r\r\u{85}7&#x85;&#13;&#x2028;</a>";
    assert_eq!(
        read(v11(doc).as_bytes()).unwrap(),
        "x y z1\n2\n3\n4\n5\n6\n\n7\u{85}\r\u{2028}"
    );
    // In XML 1.0 both are ordinary characters.
    assert_eq!(
        read("<a>1\u{85}2\r\u{85}\u{2028}</a>".as_bytes()).unwrap(),
        "1\u{85}2\n\u{85}\u{2028}"
    );
}

#[test]
fn control_characters_only_as_references() {
    let doc = "<!DOCTYPE a [<!ENTITY e '&#2;&#x85;'><!ATTLIST a c CDATA '&#3;'>]>\
               <a b='&#x1F;&e;'>&#1;&e;<![CDATA[&#1;]]>&#x9F;</a>";
    assert_eq!(
        read(v11(doc).as_bytes()).unwrap(),
        "\u{1F}\u{2}\u{85}\u{3}\u{1}\u{2}\u{85}&#1;\u{9F}"
    );
    for c in ('\u{1}'..='\u{A0}').filter(|c| !"<&".contains(*c)) {
        let restricted = c.is_control() && !"\t\n\r\u{85}".contains(c);
        let doc = v11(&format!("<a>long enough for a word{c}, then more</a>"));
        assert_eq!(read(doc.as_bytes()).is_err(), restricted, "{c:?}");
    }
    let bad = ["&#0;", "&#xFFFE;", "\u{FFFF}", "\0", "<!--\u{1}-->"];
    for text in bad {
        let doc = v11(&format!("<a>{text}</a>"));
        let error = read(doc.as_bytes()).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Xml, "{text:?}");
    }
    assert!(read(b"<a>&#1;</a>").is_err());
    assert!(read(b"<?xml version='1.2'?><a/>").is_err());
}

#[test]
fn encodings() {
    let doc = "<?xml version='1.1'?><a>\u{e9}\u{85}&#1;</a>";
    let utf16 = |bad: &str| -> Vec<u8> {
        let doc = format!("\u{FEFF}{doc}{bad}");
        doc.encode_utf16().flat_map(u16::to_le_bytes).collect()
    };
    assert_eq!(read(&utf16("")).unwrap(), "\u{e9}\n\u{1}");
    assert!(read(&utf16("<!--\u{7f}-->")).is_err());
    let bom = format!("\u{FEFF}{doc}");
    assert_eq!(read(bom.as_bytes()).unwrap(), "\u{e9}\n\u{1}");
    let latin1 = b"<?xml version='1.1' encoding='ISO-8859-1'?><a>\xE9\x85</a>";
    assert_eq!(read(latin1).unwrap(), "\u{e9}\n");
    // A byte order mark settles the encoding.
    let both = [&b"\xEF\xBB\xBF"[..], latin1].concat();
    assert_eq!(read(&both).unwrap_err().kind(), ErrorKind::Xml);
}

const NAMESPACES: &str = "<a xmlns:p=\"urn:p\"><b xmlns:p=\"\"><c xmlns:p=\"urn:q\" p:x=\"1\"/>\
     </b><p:d/></a>";

#[test]
fn prefixes_lose_their_binding() {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    assert!(read(NAMESPACES.as_bytes()).is_err()); // XML 1.0
    for bad in ["<p:b xmlns:p=''/>", "<b xmlns:p='' p:x=''/>"] {
        let doc = v11(&format!("<a xmlns:p='urn:p'>{bad}</a>"));
        assert_eq!(read(doc.as_bytes()).unwrap_err().kind(), ErrorKind::Xml);
    }
    let xml = v11(NAMESPACES);
    let mut doc = Document::parse_xml(&strings, xml.as_bytes()).unwrap();
    let root = doc.root().unwrap();
    let b = doc.children(root).next().unwrap();
    assert_eq!(doc.search_ns(root, Some("p")), Some("urn:p"));
    assert_eq!(doc.search_ns(b, Some("p")), None);
    assert_eq!(doc.search_ns_by_href(b, "urn:p"), None);
    assert_eq!(doc.search_ns_by_href(b, ""), None);
    assert_eq!(doc.namespaces(b), [(Some("p"), "")]);
    // A name in the lost namespace gets a declaration of its own.
    let e = doc.new_element(("urn:p", "e")).unwrap();
    doc.append_child(b, e).unwrap();
    let written = doc.write_xml(XmlWriterConfig::new().xml_1_1(true)).unwrap();
    let again = Document::parse_xml(&strings, &written).unwrap();
    let b = again.children(again.root().unwrap()).next().unwrap();
    let e = again.children(b).last().unwrap();
    assert!(again.name(e).unwrap().is("urn:p", "e"));
}

/// XML 1.1 through a tree, and through EXI with its prefixes, comes out
/// as it was.
#[test]
fn round_trips() {
    let body = format!(
        "<r t=\"&#1;&#133;&#8232;&#9;\">&#7;&#127;&#133;&#8232;&#13;\
         \u{e9}{NAMESPACES}</r>"
    );
    let xml = format!("<?xml version=\"1.1\" encoding=\"UTF-8\"?>{body}");
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let doc = Document::parse_xml(&strings, xml.as_bytes()).unwrap();
    let cfg = || XmlWriterConfig::new().xml_1_1(true);
    let written = |d: &Document<'_>| {
        String::from_utf8(d.write_xml(cfg()).unwrap()).unwrap()
    };
    assert_eq!(written(&doc), xml);
    // XML 1.0 cannot hold it.
    assert_eq!(doc.to_xml().unwrap_err().kind(), ErrorKind::Xml);

    let set = GrammarSet::schemaless();
    let grammars = set.attach(&strings).unwrap();
    let opts = Options::builder()
        .coding(Coding::ByteAligned)
        .preserve(Preserve::PREFIXES)
        .build()
        .unwrap();
    let exi = doc.to_exi(&grammars, opts).unwrap();
    let back = Document::parse_exi(&strings, &exi, &grammars).unwrap();
    assert_eq!(written(&back), xml);
}

/// A schema learned from values only XML 1.1 has.
#[cfg(feature = "xsd")]
#[test]
fn learned_schema() {
    let mut learned = exi::dom::learn::Learner::new();
    let doc = "<a xmlns='urn:&#1;'><b>&#2;x</b><b>&#2;x</b><b>&#2;x</b></a>";
    learned.xml(v11(doc).as_bytes()).unwrap();
    let schemas = learned.schemas();
    assert!(schemas[0].text.starts_with("<?xml version=\"1.1\""));
    let compiled = GrammarSet::from_xsd(schemas[0].text.as_bytes()).unwrap();
    assert!(compiled.name_id("urn:\u{1}", "a").is_some());
    #[cfg(feature = "exig")]
    assert_eq!(
        compiled.digest().unwrap(),
        learned.grammars().unwrap().digest().unwrap()
    );
}
