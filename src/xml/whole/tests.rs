// src/xml/whole/tests.rs
//
// Whole-document and streaming reader equivalence
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use alloc::string::ToString;
use alloc::vec::Vec;

use crate::event::{EventMeta, OwnedEvent};
use crate::grammar::GrammarSet;
use crate::strings::{GlobalConfig, GlobalStrings};
use crate::xml::{XmlConfig, XmlReader};
use crate::{ErrorKind, Position, Step};

/// The events, the error, and `position()` after the last event.
type Run = (
    Vec<(OwnedEvent, EventMeta)>,
    Option<(ErrorKind, Position)>,
    Position,
);

/// The events of `xml` from `visit`, which reads whole documents
/// here, or from `next`, which never does.
fn run(xml: &[u8], cfg: XmlConfig, pull: bool) -> Run {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let set = GrammarSet::schemaless();
    let g = set.attach(&strings).unwrap();
    let mut r: XmlReader = XmlReader::from_slice(cfg, &g, xml);
    let mut out = Vec::new();
    let result = if pull {
        loop {
            match r.next() {
                Ok(Step::Event(e, m)) => out.push((e.to_owned(), m)),
                Ok(_) => break Ok(()),
                Err(e) => break Err(e),
            }
        }
    } else {
        r.visit(|e, m| {
            out.push((e.to_owned(), *m));
            Ok(())
        })
        .map(|_| ())
    };
    let error = result.err().map(|e| (e.kind(), e.position()));
    (out, error, r.position())
}

/// Whether this module reads `xml` without leaving it to
/// `XmlReader`.
fn whole(xml: &[u8]) -> bool {
    let Some(s) = super::text(xml, &crate::Limits::new()) else {
        return false;
    };
    let opts = super::Options {
        ignore_blanks: false,
        comments: true,
        pis: true,
        split_text: true,
        limits: crate::Limits::new(),
    };
    let mut t = super::Events::new(&s, 0, |_: &_, _: &_| Ok(()));
    t.read(opts).is_some()
}

fn same(name: &str, xml: &[u8]) {
    for cfg in [
        XmlConfig::new(),
        XmlConfig::new().report_comments(false).report_pis(false),
        XmlConfig::new().report_doctype(true),
    ] {
        let (pull, visit) =
            (run(xml, cfg.clone(), true), run(xml, cfg, false));
        if pull != visit {
            let at = pull.0.iter().zip(&visit.0).position(|(a, b)| a != b);
            panic!(
                "{name}: first difference at event {at:?}\n\
                 pull:  {:?}\nvisit: {:?}\nends: {:?} {:?}",
                at.map(|i| &pull.0[i]).or(pull.0.get(visit.0.len())),
                at.map(|i| &visit.0[i]).or(visit.0.get(pull.0.len())),
                pull.2,
                visit.2,
            );
        }
    }
}

/// A document longer than one token is not borrowed by
/// `from_slice`, but is still read here. Only `byte` differs: here
/// it is the whole input, there the input read so far.
#[test]
fn long_documents_match_except_byte() {
    let mut xml = alloc::string::String::from("<r xmlns:p='urn:p'>");
    for i in 0..4000 {
        xml += &alloc::format!(
            "<p:e a='{i}' b='x&amp;y'>t\u{e9}xt {i}</p:e>\n"
        );
    }
    xml += "</r>";
    let limits = crate::Limits::new()
        .max_value_chars(1000)
        .max_expanded_bytes(1000);
    assert!(xml.len() > 4 * 1000 + 1000 + (1 << 16));
    assert!(whole(xml.as_bytes()));
    let cfg = XmlConfig::new().limits(limits);
    let (mut pull, mut visit) = (
        run(xml.as_bytes(), cfg.clone(), true),
        run(xml.as_bytes(), cfg, false),
    );
    for (_, m) in pull.0.iter_mut().chain(visit.0.iter_mut()) {
        m.position.byte = 0;
    }
    assert_eq!(pull.0.len(), visit.0.len());
    assert_eq!(pull.2, visit.2);
    assert_eq!(visit.2.byte, xml.len() as u64);
    assert!(pull == visit);
}

/// Rebinding one prefix to many URIs adds a local name per URI to
/// the session, so the names budget counts URIs too: the document
/// is left to `XmlReader`, which stops at `max_names` exactly.
#[test]
fn rebound_prefixes_stay_within_max_names() {
    let mut xml = alloc::string::String::from("<r>");
    for i in 0..33000 {
        xml += &alloc::format!("<p:x xmlns:p='urn:{i}'/>");
    }
    xml += "</r>";
    assert!(!whole(xml.as_bytes()));
    let (pull, visit) = (
        run(xml.as_bytes(), XmlConfig::new(), true),
        run(xml.as_bytes(), XmlConfig::new(), false),
    );
    assert_eq!(pull.1.map(|e| e.0), Some(ErrorKind::Limit));
    assert!(pull == visit);
}

/// A callback error poisons the reader: visiting again sends
/// nothing and fails.
#[test]
fn visit_after_a_callback_error_fails() {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let set = GrammarSet::schemaless();
    let g = set.attach(&strings).unwrap();
    let xml = b"<root>\n<a/>\n</root>";
    let mut r: XmlReader =
        XmlReader::from_slice(XmlConfig::new(), &g, xml);
    let stop = |_: &crate::Event<'_>, _: &EventMeta| {
        Err(crate::Error::new(ErrorKind::Arg, "stop"))
    };
    assert_eq!(r.visit(stop).unwrap_err().kind(), ErrorKind::Arg);
    let mut calls = 0;
    let again = r.visit(|_, _| {
        calls += 1;
        Ok(())
    });
    assert_eq!((again.unwrap_err().kind(), calls), (ErrorKind::State, 0));
}

#[test]
fn events_match_the_streaming_reader() {
    let cases: &[&str] = &[
        "<a/>",
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<a>x</a>\n",
        "<a>one<!-- c -->two<?p d?>three</a>",
        "<!-- before --><?p before?>\n<a/><!-- after -->",
        "<a>x &amp; y &#x41;<![CDATA[<z>]]>]</a>",
        "<a>&lt;</a>",
        "<a><![CDATA[]]>x</a>",
        "<a xmlns='urn:a' xmlns:p='urn:p' p:x='1' y='2'><p:b/><c xmlns=''/></a>",
        "<p:a xmlns:p='urn:p'><p:a/></p:a>",
        "<a xml:lang='en' b='x&#10;y' c='a\tb'>t</a>",
        "<a>\n  <b>\u{e9}t\u{e9}</b>\n  <c d='\u{1F600}'/>\n</a>",
        "<a xmlns='a&amp;b'/>",
        "<a b='1' b='2'/>",
        "<a><b></a>",
        "<a>&undeclared;</a>",
        "<a>x</a><b/>",
        "<a>]]></a>",
        "<a/>trailing",
        "<a><\u{e9}l\u{e9}ment/><b c='1'/></a>",
        "<!DOCTYPE a [<!ENTITY e 'v'>]><a>&e;</a>",
        "\u{feff}<a/>",
        "<a>\r\n</a>",
        "<?xml version='1.1'?><a>x\u{85}y&#1;</a>",
    ];
    for (i, c) in cases.iter().enumerate() {
        same(&alloc::format!("case {i}"), c.as_bytes());
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    let mut dirs = alloc::vec![root.join("fixtures")];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                // EXI encodings, named with their options.
                if !p.ends_with("encodings") {
                    dirs.push(p);
                }
            } else if p
                .extension()
                .is_some_and(|x| x == "xml" || x == "svg" || x == "xsd")
            {
                files.push(p);
            }
        }
    }
    assert!(files.len() > 50);
    let mut read_here = 0;
    for p in &files {
        let xml = std::fs::read(p).unwrap();
        same(&p.display().to_string(), &xml);
        read_here += usize::from(whole(&xml));
    }
    // Most documents are read here, so the comparison means
    // something.
    assert!(read_here * 2 > files.len(), "{read_here} of {}", files.len());
}
