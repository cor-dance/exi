// tests/writer_rules.rs
//
// Writer rules under schema-informed grammars
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! The numbered rules of `src/writer.rs` that need a schema, against
//! `fixtures/input/complex.xsd`.

#![cfg(feature = "xsd")]

use exi::grammar::GrammarSet;
use exi::strings::{GlobalConfig, GlobalStrings};
use exi::xsd::XsdCompiler;
use exi::{
    Coding, DeviationKind, ErrorKind, EventSink, Options, Writer, WriterConfig,
};

const C: &str = "urn:c";

fn complex() -> GrammarSet {
    XsdCompiler::new()
        .document(
            "complex.xsd",
            include_bytes!("../fixtures/input/complex.xsd"),
        )
        .document("other.xsd", include_bytes!("../fixtures/input/other.xsd"))
        .compile("complex.xsd")
        .unwrap()
}

fn options(strict: bool) -> Options {
    Options::builder()
        .coding(Coding::ByteAligned)
        .strict(strict)
        .build()
        .unwrap()
}

/// Rule 7: `shape` has type `Base`, which has a sub-type, so its
/// attributes wait for the start tag to be written. An undeclared one
/// is refused there, after SE: the writer is poisoned.
#[test]
fn a_late_attribute_refusal_poisons() -> exi::Result<()> {
    let strings = GlobalStrings::new(GlobalConfig::new())?;
    let set = complex();
    let g = set.attach(&strings)?;
    let mut w = Writer::new(Vec::new(), WriterConfig::new(options(true), &g))?;
    w.start_element((C, "shape"))?;
    w.attribute("id", "a")?;
    w.attribute("kind", "mid")?; // declared in Derived only
    let e = w.start_element((C, "name")).unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Unencodable);
    let e = w.start_element((C, "name")).unwrap_err();
    assert_eq!(e.kind(), ErrorKind::State);
    Ok(())
}

/// Rule 7: an attribute checked as it comes is refused without harm.
#[test]
fn an_early_attribute_refusal_leaves_the_writer_usable() -> exi::Result<()> {
    let strings = GlobalStrings::new(GlobalConfig::new())?;
    let set = complex();
    let g = set.attach(&strings)?;
    let mut w = Writer::new(Vec::new(), WriterConfig::new(options(true), &g))?;
    w.start_element((C, "doc"))?;
    let e = w.attribute("undeclared", "x").unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Unencodable);
    w.start_element((C, "note"))?;
    w.end_element()?;
    Ok(())
}

/// Rule 9: `<note/>` (`xs:string`) gets an empty value; `<p/>` (an
/// integer) cannot, and is refused without harm.
#[test]
fn empty_values() -> exi::Result<()> {
    let strings = GlobalStrings::new(GlobalConfig::new())?;
    let set = complex();
    let g = set.attach(&strings)?;
    let mut w = Writer::new(Vec::new(), WriterConfig::new(options(true), &g))?;
    w.start_element((C, "doc"))?;
    w.start_element((C, "note"))?;
    w.end_element()?; // <note/>: the empty string
    for _ in 0..2 {
        w.start_element((C, "m"))?;
        w.text("1.5")?;
        w.end_element()?;
    }
    w.start_element((C, "any"))?;
    w.end_element()?;
    w.start_element((C, "all"))?;
    w.start_element((C, "x"))?;
    w.text("0A")?;
    w.end_element()?;
    w.start_element((C, "z"))?;
    w.text("7")?;
    w.end_element()?;
    w.end_element()?;
    w.start_element((C, "nums"))?;
    w.start_element((C, "p"))?;
    let e = w.end_element().unwrap_err(); // <p/>
    assert_eq!(e.kind(), ErrorKind::Unencodable);
    w.text("50")?;
    w.end_element()?;
    Ok(())
}

/// Not strict: a value its type cannot hold, and an element that ends
/// early, are counted; `reset` clears the counts.
#[test]
fn untyped_values_and_early_ends_are_counted() -> exi::Result<()> {
    let strings = GlobalStrings::new(GlobalConfig::new())?;
    let set = complex();
    let g = set.attach(&strings)?;
    let cfg = WriterConfig::new(options(false), &g).count_deviations(true);
    let mut w = Writer::new(Vec::new(), cfg)?;
    w.start_element((C, "doc"))?;
    w.attribute("version", "one")?; // xs:decimal
    w.start_element((C, "note"))?;
    w.text("x")?;
    w.end_element()?;
    w.end_element()?; // before m, any, all, ...
    w.end_document()?;
    let d = w.deviations().unwrap();
    let kinds: Vec<_> = d.iter().map(|(k, e, n, _)| (k, e, n)).collect();
    let doc = "{urn:c}doc";
    assert!(kinds.contains(&(DeviationKind::UntypedValue, doc, "{}version")));
    assert!(kinds.contains(&(DeviationKind::EarlyEnd, doc, "")));
    w.reset(Vec::new());
    assert_eq!(w.deviations().unwrap().total(), 0);
    Ok(())
}

#[test]
fn complete_tag_matches_individual_events() -> exi::Result<()> {
    use exi::{Event, Name, NsDecl, Preserve, Value};
    let pool = GlobalStrings::new(GlobalConfig::new())?;
    let schema = complex();
    let g = schema.attach(&pool)?;
    let name = Name::new(C, "shape").with_prefix("c");
    let ns = NsDecl { prefix: "c", uri: C, local_element_ns: true };
    for (strict, canonical, preserve) in [
        (false, false, Preserve::empty()),
        (true, false, Preserve::empty()),
        (false, true, Preserve::empty()),
        (false, false, Preserve::PREFIXES),
    ] {
        let opts = Options::builder()
            .coding(Coding::ByteAligned)
            .strict(strict)
            .preserve(preserve)
            .build()?;
        for reversed in [false, true] {
            let mut attrs = [
                (Name::local("id"), Value::Str("a")),
                (Name::local("zlast"), Value::Str("z")),
            ];
            if reversed {
                attrs.reverse();
            }
            let encode = |grouped| -> exi::Result<Vec<u8>> {
                let mut w = Writer::new(
                    Vec::new(),
                    WriterConfig::new(opts.clone(), &g).canonical(canonical),
                )?;
                if grouped {
                    w.write_tag(name, &[ns], &attrs)?;
                } else {
                    w.event(&Event::StartElement(name))?;
                    w.event(&Event::Namespace(ns))?;
                    for (n, v) in attrs {
                        w.event(&Event::Attribute(n, v))?;
                    }
                }
                w.start_element(Name::new(C, "name").with_prefix("c"))?;
                w.text("example")?;
                w.end_element()?;
                w.end_element()?;
                w.end_document()?;
                Ok(w.into_sink())
            };
            assert_eq!(encode(true)?, encode(false)?);
        }
    }
    Ok(())
}

#[test]
fn complete_tag_applies_typed_xsi_type_before_derived_attributes()
-> exi::Result<()> {
    use exi::{Event, Name, Value};
    let pool = GlobalStrings::new(GlobalConfig::new())?;
    let schema = complex();
    let g = schema.attach(&pool)?;
    let xsi = "http://www.w3.org/2001/XMLSchema-instance";
    let attrs = [
        (Name::local("kind"), Value::Str("mid")),
        (Name::new(xsi, "type"), Value::QName(Name::new(C, "Derived"))),
    ];
    for strict in [false, true] {
        let encode = |grouped| -> exi::Result<Vec<u8>> {
            let mut w = Writer::new(
                Vec::new(),
                WriterConfig::new(options(strict), &g),
            )?;
            let shape = Name::new(C, "shape");
            if grouped {
                w.write_tag(shape, &[], &attrs)?;
            } else {
                w.start_element(shape)?;
                for (n, v) in attrs {
                    w.event(&Event::Attribute(n, v))?;
                }
            }
            w.start_element((C, "name"))?;
            w.text("one")?;
            w.end_element()?;
            w.start_element((C, "extra"))?;
            w.text(9i64)?;
            w.end_element()?;
            w.end_element()?;
            w.end_document()?;
            Ok(w.into_sink())
        };
        assert_eq!(encode(true)?, encode(false)?);
    }
    Ok(())
}

/// In strict mode a complete tag is not checked before it is written:
/// an attribute that does not fit poisons the writer, until a reset.
/// One event for each attribute refuses it and goes on.
#[test]
fn a_refused_attribute_of_a_complete_tag_poisons() -> exi::Result<()> {
    use exi::{Name, Value};
    let pool = GlobalStrings::new(GlobalConfig::new())?;
    let schema = complex();
    let g = schema.attach(&pool)?;
    let shape = Name::new(C, "shape");
    let bad = [(Name::local("unknown"), Value::Str("x"))];
    let config = WriterConfig::new(options(true), &g);
    let mut w = Writer::new(Vec::new(), config)?;
    let e = w.write_tag(shape, &[], &bad).unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Unencodable);
    assert_eq!(w.end_element().unwrap_err().kind(), ErrorKind::State);
    w.reset(Vec::new());
    w.start_element(shape)?;
    Ok(())
}

/// Strict attributes given one at a time are checked at once and kept
/// ready to write: the octets are those of a complete tag.
#[test]
fn checked_attributes_are_written_as_given() -> exi::Result<()> {
    use exi::{Name, Value};
    let pool = GlobalStrings::new(GlobalConfig::new())?;
    let schema = GrammarSet::from_xsd(
        br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
        <xs:element name="r"><xs:complexType>
          <xs:attribute name="a" type="xs:int"/>
          <xs:attribute name="b" type="xs:string"/>
          <xs:attribute name="c" type="xs:boolean"/>
          <xs:anyAttribute namespace="urn:x" processContents="lax"/>
        </xs:complexType></xs:element></xs:schema>"#,
    )?;
    let g = schema.attach(&pool)?;
    let n = Name::local;
    let attrs = [
        (n("c"), Value::Str("1")),
        (Name::new("urn:x", "z"), Value::Str("wild")),
        (n("b"), Value::Str("text")),
        (n("a"), Value::Str(" 042 ")),
    ];
    for lexical in [false, true] {
        let mut opts =
            Options::builder().coding(Coding::ByteAligned).strict(true);
        if lexical {
            opts = opts.preserve(exi::Preserve::LEXICAL_VALUES);
        }
        let config = WriterConfig::new(opts.build()?, &g);
        let mut w = Writer::new(Vec::new(), config)?;
        w.write_tag(n("r"), &[], &attrs)?;
        w.end_element()?;
        w.end_document()?;
        let whole = w.reset(Vec::new());
        w.start_element("r")?;
        for (i, (name, value)) in attrs.into_iter().enumerate() {
            if i == 2 && !lexical {
                // Refused at once, and nothing changes.
                let e = w.attribute("a", "text").unwrap_err();
                assert_eq!(e.kind(), ErrorKind::Unencodable);
            }
            w.attribute(name, value)?;
        }
        w.end_element()?;
        w.end_document()?;
        assert_eq!(w.reset(Vec::new()), whole);
        // The same attribute again has no production.
        w.start_element("r")?;
        w.attribute("a", 1i64)?;
        w.attribute("a", 2i64)?;
        let e = w.end_element().unwrap_err();
        assert_eq!(e.kind(), ErrorKind::Unencodable);
        w.reset(Vec::new());
    }
    Ok(())
}
