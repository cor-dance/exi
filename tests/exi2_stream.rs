// tests/exi2_stream.rs
//
// EXI 2 streams (preview)
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! `fixtures/exi2-stream/kilo.tsv` holds streams that kilo, the EXI 2
//! demonstration in Python, wrote. The writer has to give the same
//! octets, and the reader the document, however the input is cut.
#![cfg(all(feature = "exi2", feature = "xml"))]

use std::sync::OnceLock;

use exi::exi2::{
    DocumentConfig, GrammarFile, Seed, StreamConfig, StreamReader,
    StreamWriter,
};
use exi::grammar::GrammarSet;
use exi::grammar::informed::{
    Piece, Pieces, Prod, Representation, SimpleTypeId,
};
use exi::strings::{GlobalConfig, GlobalStrings};
use exi::xml::{XmlConfig, XmlReader};
use exi::{
    BinaryKind, Coding, ErrorKind, Event, EventSink, Limits, Name, Options,
    OwnedEvent, OwnedName, OwnedValue, Preserve, Result, Step, Value,
};

const CASES: &str = include_str!("../fixtures/exi2-stream/kilo.tsv");
const RECEIPTS: &str = "urn:xmpp:receipts";

/// Each file, read once.
fn file(name: &str) -> GrammarFile {
    static FILES: OnceLock<Vec<(&str, GrammarFile)>> = OnceLock::new();
    let files = FILES.get_or_init(|| {
        [
            "reading", "client", "receipts", "states", "path", "union",
            "typed", "tokens", "logo", "svg",
        ]
            .map(|n| (n, read_file(n)))
            .into()
    });
    files.iter().find(|(n, _)| *n == name).unwrap().1.clone()
}

fn read_file(name: &str) -> GrammarFile {
    let octets: &[u8] = match name {
        "reading" => include_bytes!("../fixtures/exi2-stream/reading.exig"),
        "client" => include_bytes!("../fixtures/exi2-stream/client.exig"),
        "receipts" => include_bytes!("../fixtures/exi2-stream/receipts.exig"),
        "states" => include_bytes!("../fixtures/exi2-stream/states.exig"),
        "path" => include_bytes!("../fixtures/exi2-stream/path.exig"),
        "union" => include_bytes!("../fixtures/exi2-stream/union.exig"),
        "tokens" => include_bytes!("../fixtures/exi2-stream/tokens.exig"),
        "logo" => include_bytes!("../fixtures/exi2-stream/logo.exig"),
        "svg" => include_bytes!("../fixtures/exi2-stream/svg.exig"),
        "typed" => include_bytes!("../fixtures/exi2-stream/typed.exig"),
        _ => panic!("no grammar {name}"),
    };
    GrammarFile::new(octets).unwrap()
}

struct Case {
    name: &'static str,
    grammars: Vec<&'static str>,
    config: DocumentConfig,
    prefixes: bool,
    xml: &'static str,
    stream: Vec<u8>,
}

fn cases() -> impl Iterator<Item = Case> {
    CASES.lines().filter(|l| !l.starts_with('#')).map(|line| {
        let f: Vec<&str> = line.split('\t').collect();
        let [name, grammars, number, options, embed, xml, stream] = f[..]
        else {
            panic!("{line}")
        };
        let mut b = Options::builder();
        let mut keep = Preserve::empty();
        let (mut xml_1_1, mut streamed) = (false, false);
        for option in options.split(',').filter(|o| !o.is_empty()) {
            let (key, n) = option.split_once('=').unwrap_or((option, "0"));
            let n: u32 = n.parse().unwrap();
            match key {
                "strict" => b = b.strict(true),
                "byte_aligned" => b = b.coding(Coding::ByteAligned),
                "comments" => keep |= Preserve::COMMENTS,
                "pis" => keep |= Preserve::PIS,
                "dtd" => keep |= Preserve::DTD,
                "prefixes" => keep |= Preserve::PREFIXES,
                "value_max_length" => b = b.value_max_length(Some(n)),
                "value_partition_capacity" => {
                    b = b.value_partition_capacity(Some(n))
                }
                "lexical_values" => keep |= Preserve::LEXICAL_VALUES,
                "xml11" => xml_1_1 = true,
                "streamed" => streamed = true,
                _ => panic!("{key}"),
            }
        }
        let options = b.preserve(keep).build().unwrap();
        let mut config = DocumentConfig::new(options)
            .grammar(number.parse().unwrap())
            .xml_1_1(xml_1_1);
        if streamed {
            config = config.streamed();
        }
        for entry in embed.split(' ').filter(|e| !e.is_empty()) {
            let (name, n) = entry.rsplit_once('=').unwrap();
            let (uri, local) = name
                .strip_prefix('{')
                .map_or(("", name), |n| n.split_once('}').unwrap());
            config =
                config.embed(OwnedName::new(uri, local), n.parse().unwrap());
        }
        Case {
            name,
            grammars: grammars.split(',').filter(|g| !g.is_empty()).collect(),
            config,
            prefixes: keep.contains(Preserve::PREFIXES),
            xml,
            stream: hex(stream),
        }
    })
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn xml_events(xml: &str) -> Vec<OwnedEvent> {
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let set = GrammarSet::schemaless();
    let g = set.attach(&strings).unwrap();
    let mut r: XmlReader = XmlReader::new(XmlConfig::new(), &g);
    assert_eq!(r.feed(xml.as_bytes()), xml.len());
    r.end_input();
    let mut out = Vec::new();
    while let Step::Event(e, _) = r.next().unwrap() {
        out.push(e.to_owned());
    }
    out
}

fn config() -> StreamConfig {
    [
        "reading", "client", "receipts", "states", "path", "union", "typed",
        "tokens", "logo", "svg",
    ]
    .into_iter()
    .fold(StreamConfig::new(), |c, name| c.known(file(name)))
}

/// Reads `stream` in pieces of `size` octets.
fn read<const N: usize>(
    config: StreamConfig,
    stream: &[u8],
    size: usize,
) -> Result<Vec<OwnedEvent>> {
    let mut r = StreamReader::<N>::new(config)?;
    let mut out = Vec::new();
    for piece in stream.chunks(size) {
        let mut rest = piece;
        loop {
            rest = &rest[r.feed(rest)..];
            match r.next()? {
                Step::Event(e, _) => out.push(e.to_owned()),
                Step::NeedInput if rest.is_empty() => break,
                Step::NeedInput => {}
                Step::End => panic!("the input has not ended"),
            }
        }
    }
    r.end_input();
    loop {
        match r.next()? {
            Step::Event(e, _) => out.push(e.to_owned()),
            Step::NeedInput => panic!("the input has ended"),
            Step::End => return Ok(out),
        }
    }
}

/// Names without prefixes, text values, and no namespaces: what every
/// stream keeps.
fn content(events: &[OwnedEvent], prefixes: bool) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| {
            let name = |n: &OwnedName| {
                let n = n.as_name();
                let p = n.prefix().filter(|p| prefixes && !p.is_empty());
                format!("{p:?} {} {}", n.uri(), n.local_name())
            };
            let text = |v: &OwnedValue| {
                let mut buf = [0; 256];
                v.as_value().write_lexical(&mut buf).unwrap().to_owned()
            };
            Some(match e {
                OwnedEvent::StartElement(n) => format!("SE {}", name(n)),
                OwnedEvent::EndElement(_) => "EE".into(),
                OwnedEvent::Attribute(n, v) => {
                    format!("AT {} {}", name(n), text(v))
                }
                OwnedEvent::Characters(v) => format!("CH {}", text(v)),
                OwnedEvent::Namespace { .. } if !prefixes => return None,
                e => format!("{e:?}"),
            })
        })
        .collect()
}

#[test]
fn writes_what_kilo_writes() {
    for c in cases() {
        let mut w = StreamWriter::new(Vec::new()).unwrap();
        for g in &c.grammars {
            match g.strip_suffix('#') {
                Some(g) => w.grammar_by_digest(&file(g)).unwrap(),
                None => w.grammar(&file(g)).unwrap(),
            };
        }
        w.start_document(c.config.clone()).unwrap();
        for e in xml_events(c.xml) {
            w.event(&e.as_event())
                .unwrap_or_else(|e| panic!("{}: {e}", c.name));
        }
        let hex = |o: &[u8]| -> String {
            o.iter().map(|b| format!("{b:02x}")).collect()
        };
        assert_eq!(hex(w.sink()), hex(&c.stream), "{}", c.name);
    }
}

#[test]
fn reads_what_kilo_writes_in_any_pieces() {
    let cases: Vec<Case> = cases().collect();
    for c in cases {
        let want = content(&xml_events(c.xml), c.prefixes);
        let whole = read::<4096>(config(), &c.stream, usize::MAX).unwrap();
        assert_eq!(content(&whole, c.prefixes), want, "{}", c.name);
        for size in [1, 2, 3, 7, 64] {
            let pieces = read::<64>(config(), &c.stream, size).unwrap();
            assert_eq!(pieces, whole, "{} by {size}", c.name);
        }
    }
}

#[test]
fn a_stream_ends_only_between_items() {
    for c in cases() {
        // Where items end: grammars by number of octets, then the
        // document.
        let mut ends = vec![1];
        for g in &c.grammars {
            let len = match g.strip_suffix('#') {
                Some(_) => 33,
                None => {
                    let n = file(g).octets().len();
                    1 + if n < 128 { 1 } else { 2 } + n
                }
            };
            ends.push(ends.last().unwrap() + len);
        }
        for cut in 0..c.stream.len() {
            let r = read::<4096>(config(), &c.stream[..cut], usize::MAX);
            match r {
                Ok(events) => {
                    assert!(ends.contains(&cut) && events.is_empty())
                }
                Err(e) => {
                    assert!(!ends.contains(&cut));
                    let at = (c.name, cut, c.stream.len());
                    assert_eq!(e.kind(), ErrorKind::Truncated, "{at:?} {e}")
                }
            }
        }
    }
}

/// A document of `<a/>`, bit-packed: SE(*) with URI "" and a new local
/// name, EE, ED.
const A: [u8; 3] = [0x40, 0x98, 0x40];

fn kind(stream: &[u8]) -> ErrorKind {
    let whole = read::<4096>(config(), stream, usize::MAX).unwrap_err();
    let pieces = read::<64>(config(), stream, 1).unwrap_err();
    assert_eq!(whole.kind(), pieces.kind());
    whole.kind()
}

#[test]
fn lengths_and_padding_have_to_be_exact() {
    let item = |len: u8, body: &[u8]| {
        [&[0x91, 0x12, len], body, &[0x00, 0x00]].concat()
    };
    assert_eq!(read::<64>(config(), &item(3, &A), 9).unwrap().len(), 4);
    for len in [0, 1, 2, 4, 5] {
        assert_eq!(kind(&item(len, &A)), ErrorKind::Grammar, "{len}");
    }
    assert_eq!(kind(&item(3, &[0x40, 0x98, 0x41])), ErrorKind::Grammar);
    // Options that pass the length, and padding after them.
    let options = [0x00, 0x58, 0x80, 0x40];
    let with = |len, options: &[u8]| {
        [&[0x91, 0x13, len], options, &[0x00, 0x00, 0x00]].concat()
    };
    assert_eq!(kind(&with(3, &options)), ErrorKind::Grammar);
    assert_eq!(kind(&with(9, &[0x00, 0x58, 0x80, 0x41])), ErrorKind::Header);
}

#[test]
fn items() {
    // Padding, a reserved item, two documents.
    let good =
        [b"\x91\x00\x80\x02ab\x12\x03", &A[..], b"\x00\x10", &A].concat();
    assert_eq!(read::<64>(config(), &good, 1).unwrap().len(), 8);
    for tag in [0x03, 0x0f, 0x14, 0x24, 0x7f] {
        assert_eq!(kind(&[0x91, tag]), ErrorKind::Header);
    }
    for start in [&[0x80][..], &[0x81], b"$EXI\x91", b"<a/>"] {
        assert_eq!(kind(start), ErrorKind::Header);
    }
    assert_eq!(kind(&[]), ErrorKind::Truncated);
    assert_eq!(kind(&[0x91, 0x80, 0x02, 0x00]), ErrorKind::Truncated);
    // A document that uses grammar 1 when there is none.
    let undeclared = [0x91, 0x13, 0x04, 0x00, 0x58, 0x80, 0x40];
    assert_eq!(kind(&undeclared), ErrorKind::Grammar);
    // A length over 64 bits.
    let long = [&[0x91, 0x12], &[0xff; 9][..], &[0x7f]].concat();
    assert!(read::<64>(config(), &long, 1).is_err());
}

#[test]
fn limits_count_grammars_and_their_octets() {
    let f = file("reading");
    let mut w = StreamWriter::new(Vec::new()).unwrap();
    w.grammar(&f).unwrap();
    w.grammar(&f).unwrap();
    let stream = w.into_sink();
    let len = f.octets().len() as u64;
    let with = |l| read::<64>(StreamConfig::new().limits(l), &stream, 5);
    let limits = Limits::new();
    assert!(with(limits.max_grammars(2).max_grammar_bytes(2 * len)).is_ok());
    for l in [limits.max_grammars(1), limits.max_grammar_bytes(2 * len - 1)] {
        assert_eq!(with(l).unwrap_err().kind(), ErrorKind::Limit);
    }
}

#[test]
fn missing_grammars() {
    let f = file("receipts");
    let mut w = StreamWriter::new(Vec::new()).unwrap();
    let n = w.grammar_by_digest(&f).unwrap();
    let request = Name::new(RECEIPTS, "request");
    let doc = |w: &mut StreamWriter<Vec<u8>>, c: DocumentConfig| {
        w.start_document(c).unwrap();
        w.start_element(request).unwrap();
        w.end_element().unwrap();
        w.end_document().unwrap();
    };
    let plain = DocumentConfig::new(Options::default());
    doc(&mut w, plain.clone().grammar(n));
    doc(&mut w, plain.clone());
    let none = StreamConfig::new();
    let skip = none.clone().skip_missing(true);
    let kind = |c: &StreamConfig, s: &[u8]| {
        read::<64>(c.clone(), s, 1).map(|e| e.len()).map_err(|e| e.kind())
    };
    assert_eq!(kind(&config(), w.sink()), Ok(8));
    assert_eq!(kind(&skip, w.sink()), Ok(4));
    assert_eq!(kind(&none, w.sink()), Err(ErrorKind::Schema));
    // Without a length it cannot be skipped.
    doc(&mut w, plain.grammar(n).streamed());
    assert_eq!(kind(&skip, w.sink()), Err(ErrorKind::Schema));
}

#[test]
fn a_document_can_be_taken_back() {
    let strict = Options::builder().strict(true).build().unwrap();
    let mut w = StreamWriter::new(Vec::new()).unwrap();
    let n = w.grammar(&file("client")).unwrap();
    let before = w.sink().len();
    let cfg = DocumentConfig::new(strict).grammar(n);
    w.start_document(cfg.clone()).unwrap();
    let message = Name::new("jabber:client", "message");
    w.start_element(message).unwrap();
    let e = w.attribute("unknown", "x").unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Unencodable);
    w.cancel_document().unwrap();
    assert_eq!(w.sink().len(), before);
    w.start_document(cfg.clone()).unwrap();
    w.start_element(message).unwrap();
    w.end_element().unwrap();
    w.end_document().unwrap();
    assert_eq!(read::<64>(config(), w.sink(), 1).unwrap().len(), 4);

    w.start_document(cfg.streamed()).unwrap();
    assert_eq!(w.cancel_document().unwrap_err().kind(), ErrorKind::State);
    assert_eq!(w.padding().unwrap_err().kind(), ErrorKind::State);
}

/// The next document with the same configuration uses the writer again:
/// it gives the same octets, whatever happened to the last one.
#[test]
fn a_writer_used_again_writes_the_same() {
    for case in cases() {
        let mut w = StreamWriter::new(Vec::new()).unwrap();
        for g in &case.grammars {
            w.grammar(&file(g.trim_end_matches('#'))).unwrap();
        }
        let events = xml_events(case.xml);
        let write = |w: &mut StreamWriter<Vec<u8>>, upto: usize| {
            w.sink_mut().clear();
            w.start_document(case.config.clone()).unwrap();
            events[..upto].iter().for_each(|e| {
                w.event(&e.as_event()).unwrap();
            });
            w.sink().clone()
        };
        let first = write(&mut w, events.len());
        assert!(!first.is_empty());
        assert!(write(&mut w, events.len()) == first, "{}", case.name);
        // Another configuration, then a grammar added.
        w.start_document(DocumentConfig::new(Options::default())).unwrap();
        w.cancel_document().unwrap();
        w.grammar(&file("states")).unwrap();
        assert!(write(&mut w, events.len()) == first, "{}", case.name);
        for upto in 0..events.len() {
            if !write(&mut w, upto).is_empty() {
                break; // streamed: it cannot be taken back
            }
            w.cancel_document().unwrap();
        }
        if !w.sink().is_empty() {
            continue;
        }
        assert!(write(&mut w, events.len()) == first, "{}", case.name);
    }
}

#[test]
fn a_writer_used_again_has_the_new_limits() {
    let cfg = DocumentConfig::new(Options::default());
    let mut w = StreamWriter::new(Vec::new()).unwrap();
    w.start_document(cfg.clone()).unwrap();
    w.start_element("a").unwrap();
    let mut w = w.limits(Limits::new().max_depth(0));
    w.end_element().unwrap();
    w.end_document().unwrap();
    w.start_document(cfg).unwrap();
    assert_eq!(w.start_element("a").unwrap_err().kind(), ErrorKind::Limit);
}

#[test]
fn embedded_elements_nest_to_max_depth() {
    let mut w = StreamWriter::new(Vec::new()).unwrap();
    let cfg = DocumentConfig::new(Options::default())
        .embed(OwnedName::new("", "a"), 0);
    w.start_document(cfg).unwrap();
    for _ in 0..256 {
        w.start_element("a").unwrap();
    }
    for _ in 0..256 {
        w.end_element().unwrap();
    }
    w.end_document().unwrap();
    let read = |depth| {
        let limits = Limits::new().max_depth(depth);
        read::<64>(StreamConfig::new().limits(limits), w.sink(), 50)
    };
    assert_eq!(read(256).unwrap().len(), 514);
    assert_eq!(read(255).unwrap_err().kind(), ErrorKind::Limit);
}

#[cfg(feature = "compression")]
#[test]
fn compressed_documents() {
    for coding in [Coding::PreCompression, Coding::Compression] {
        let options = Options::builder().coding(coding).build().unwrap();
        let cfg = DocumentConfig::new(options);
        let mut w = StreamWriter::new(Vec::new()).unwrap();
        for _ in 0..2 {
            w.start_document(cfg.clone()).unwrap();
            for e in xml_events("<a b='1'>text<c/>text</a>") {
                w.event(&e.as_event()).unwrap();
            }
        }
        let stream = w.sink().clone();
        let whole = read::<4096>(config(), &stream, usize::MAX).unwrap();
        assert_eq!(whole.len(), 18);
        assert_eq!(read::<64>(config(), &stream, 1).unwrap(), whole);
        // An octet more than the document has.
        let mut long = stream[..stream.len() / 2 + 1].to_vec();
        long[2] += 1;
        long.extend([0, 0]);
        assert!(read::<64>(config(), &long, 1).is_err());

        let embed = cfg.clone().embed(OwnedName::new("", "c"), 0);
        let e = w.start_document(embed).unwrap_err();
        assert_eq!(e.kind(), ErrorKind::Unsupported);
        let streamed = w.start_document(cfg.streamed());
        assert_eq!(streamed.is_ok(), coding == Coding::PreCompression);
    }
}

/// A file of EXIG 2 with these simple types, from type 46.
fn exig_2(types: Vec<Representation>) -> Result<GrammarFile> {
    let mut b = GrammarSet::builder();
    let types: Vec<_> =
        types.into_iter().map(|r| b.simple_type(None, r)).collect();
    let ty = b.reserve_type(None);
    let ch = Prod::Ch { ty: types[0], next: 1 };
    b.set_states(ty, vec![vec![ch], vec![Prod::EE]]);
    let e = b.element(OwnedName::new("", "v"), ty, false);
    b.global(e);
    GrammarFile::new(&b.build()?.to_exig()?)
}

/// The simple types numbered 0 to `n`.
fn ids(n: usize) -> Vec<SimpleTypeId> {
    let mut b = GrammarSet::builder();
    (0..n).map(|_| b.simple_type(None, Representation::Decimal)).collect()
}

fn strict() -> Options {
    let b = Options::builder().coding(Coding::ByteAligned);
    b.strict(true).build().unwrap()
}

/// A stream with a value of the first type.
fn value(file: &GrammarFile, v: &str) -> Result<Vec<u8>> {
    let mut w = StreamWriter::new(Vec::new())?;
    let n = w.grammar_by_digest(file)?;
    w.start_document(DocumentConfig::new(strict()).grammar(n).streamed())?;
    w.start_element(Name::local("v"))?;
    w.text(v)?;
    w.end_element()?;
    w.end_document()?;
    let config = StreamConfig::new().known(file.clone());
    let events = read::<64>(config, w.sink(), 1)?;
    assert!(matches!(events[2], OwnedEvent::Characters(_)));
    Ok(w.into_sink())
}

#[test]
fn grammar_files_of_exig_2_are_the_same_again() {
    for name in ["path", "union", "typed", "tokens", "logo", "svg"] {
        let set = file(name).grammars().clone();
        let again = GrammarFile::new(&set.to_exig().unwrap()).unwrap();
        assert_eq!(again.grammars().stats(), set.stats());
        assert_eq!(
            again.grammars().to_exig().unwrap(),
            again.octets(),
            "{name}"
        );
        let e = set.to_rust().unwrap_err();
        assert_eq!(e.kind(), ErrorKind::Unsupported);
    }
}

#[test]
fn a_union_takes_the_first_member_that_fits() {
    use Representation::*;
    let id = ids(3);
    let of = |members: &[usize]| {
        let members = members.iter().map(|&i| id[i]).collect();
        exig_2(vec![
            Union(members),
            Boolean { pattern: false },
            String { charset: None },
        ])
        .unwrap()
    };
    let ends = |f: &GrammarFile, v, end: &[u8]| {
        assert!(value(f, v).unwrap().ends_with(end))
    };
    ends(&of(&[1, 2]), "true", &[0, 1]);
    ends(&of(&[1, 2]), "blue", b"\x01\x06blue");
    ends(&of(&[2, 1]), "true", b"\x00\x06true");
    // One member needs no number, and without a string some fail.
    ends(&of(&[1]), "true", &[1]);
    let e = value(&of(&[1]), "blue").unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Unencodable);
}

#[test]
fn simple_types_may_not_nest_without_end() {
    use Representation::*;
    let id = ids(100);
    let kind = |types| exig_2(types).unwrap_err().kind();
    assert_eq!(kind(vec![Union(vec![])]), ErrorKind::Schema);
    assert_eq!(kind(vec![Union(vec![id[0]])]), ErrorKind::Schema);
    assert_eq!(kind(vec![Union(vec![id[9]])]), ErrorKind::Schema);
    let circle = vec![Union(vec![id[1]]), List(id[0])];
    assert_eq!(kind(circle), ErrorKind::Schema);
    // A chain of unions, and unions of two that double each time.
    let chain = |n: usize, width: usize| {
        let mut types: Vec<_> =
            (1..n).map(|i| Union(vec![id[i]; width])).collect();
        types.push(Boolean { pattern: false });
        exig_2(types)
    };
    assert!(chain(65, 1).is_ok());
    assert!(chain(90, 1).is_err());
    assert!(chain(12, 2).is_ok());
    assert!(chain(13, 2).is_err());
}

/// Items that take no bits: only the limits end the value.
#[test]
fn values_without_bits_meet_a_limit() {
    let id = ids(2);
    let end = pieces(false, vec![vec![Piece::End]]);
    let file = exig_2(vec![Representation::List(id[1]), end]).unwrap();
    let mut w = StreamWriter::new(Vec::new()).unwrap();
    let n = w.grammar_by_digest(&file).unwrap();
    w.start_document(DocumentConfig::new(strict()).grammar(n).streamed())
        .unwrap();
    let mut stream = w.sink().clone();
    stream.extend([0, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F]);
    let config = StreamConfig::new().known(file);
    let e = read::<64>(config, &stream, 1).unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Limit, "{e}");
}

fn pieces(tokens: bool, states: Vec<Vec<Piece>>) -> Representation {
    Representation::Pieces(Pieces { exact: false, tokens, states })
}

fn text(text: &str, next: u32) -> Piece {
    Piece::Text { text: text.into(), next }
}

#[test]
fn every_state_of_pieces_has_a_way_to_an_end() {
    let id = ids(2);
    let field = |next| vec![Piece::Value { ty: id[1], next }];
    let ok = |tokens, states| {
        let types = vec![pieces(tokens, states), Representation::Decimal];
        exig_2(types).is_ok()
    };
    for tokens in [false, true] {
        assert!(!ok(tokens, vec![vec![text("x", 0)]]));
        let states = vec![vec![text("x", 1), Piece::End], vec![text("y", 1)]];
        assert!(!ok(tokens, states));
        assert!(ok(tokens, vec![field(1), vec![text("x", 0), Piece::End]]));
    }
    // With tokens, a value stands alone and a text tells where it ends.
    for states in [
        vec![vec![text("", 0), Piece::End]],
        vec![[field(0), vec![Piece::End]].concat()],
        vec![field(1), field(2), vec![Piece::End]],
    ] {
        assert!(ok(false, states.clone()));
        assert!(!ok(true, states));
    }
}

#[test]
fn fields_that_would_end_elsewhere_are_refused() {
    let id = ids(3);
    let of = |by: &str| {
        let field = |i: usize, next| vec![Piece::Value { ty: id[i], next }];
        let states = vec![
            field(1, 1),
            vec![text(by, 2)],
            field(2, 3),
            vec![Piece::End],
        ];
        let string = Representation::String { charset: None };
        exig_2(vec![pieces(true, states), Representation::Decimal, string])
            .unwrap()
    };
    assert!(value(&of(":"), "5:x").is_ok());
    for (by, v) in [(".", "5.x"), ("00", "500x"), (":", ":x"), (":", "5:")] {
        let e = value(&of(by), v).unwrap_err();
        assert_eq!(e.kind(), ErrorKind::Unencodable, "{v}");
    }
}

#[test]
fn a_file_says_which_exig_it_is() {
    // The id of the draft is in the header, bit-packed.
    let plain = file("path").octets().to_vec();
    let bits = |o: &[u8]| -> String {
        o.iter().map(|b| format!("{b:08b}")).collect()
    };
    let id: String = bits(b"urn:exig:draft-3");
    let at = bits(&plain).find(&id).unwrap();
    let mut other = plain.clone();
    let last = at + id.len() - 1;
    // Draft 2, which has other event codes.
    other[last / 8] ^= 1 << (7 - last % 8);
    let kind = |o: &[u8]| GrammarFile::new(o).unwrap_err().kind();
    assert_eq!(kind(&other), ErrorKind::Unsupported);
}

#[cfg(feature = "xsd")]
#[test]
fn the_schema_of_exig_2_is_current() {
    let path =
        |end| format!("{}/schemas/exig-2.{end}", env!("CARGO_MANIFEST_DIR"));
    let xsd = std::fs::read(path("xsd")).unwrap();
    let compile =
        |xsd: &[u8]| GrammarSet::from_xsd(xsd).unwrap().to_exig().unwrap();
    assert!(compile(&xsd) == std::fs::read(path("exig")).unwrap());

    // Draft 4 has one more simple type, the last.
    let last = r#"<xs:element name="yearMonthDuration" type="g:Empty"/>"#;
    let sensitive = r#"<xs:element name="sensitive"><xs:complexType>
        <xs:attribute name="type" type="xs:unsignedInt" use="required"/>
        </xs:complexType></xs:element>"#;
    let xsd = String::from_utf8(xsd).unwrap();
    assert_eq!(xsd.matches(last).count(), 1);
    let file =
        compile(xsd.replace(last, &[last, sensitive].concat()).as_bytes());
    let path = path("exig").replace(".exig", "-sensitive.exig");
    if std::env::var_os("EXIG_REGEN").is_some() {
        std::fs::write(&path, &file).unwrap();
    }
    assert!(file == std::fs::read(path).unwrap());
}

/// What kilo's `XMPP.md` says to remember of a message.
fn remember(seed: &mut Seed, events: &[OwnedEvent]) {
    const CLIENT: &str = "jabber:client";
    const NAMESPACES: [&str; 8] = [
        "",
        CLIENT,
        "urn:xmpp:mix:core:1",
        "urn:xmpp:ping",
        RECEIPTS,
        "http://jabber.org/protocol/chatstates",
        "http://jabber.org/protocol/disco#items",
        "http://jabber.org/protocol/pubsub",
    ];
    let root = events.iter().find_map(|e| match e {
        OwnedEvent::StartElement(n) => Some(n),
        _ => None,
    });
    let root = root.unwrap().as_name();
    let stanza = ["message", "presence", "iq"].contains(&root.local_name());
    if root.uri() != CLIENT || !stanza {
        return;
    }
    let mut elements = 0;
    for e in events {
        let name = match e {
            OwnedEvent::StartElement(n) => {
                elements += 1;
                n
            }
            OwnedEvent::Attribute(n, v) => {
                let Value::Str(text) = v.as_value() else { panic!() };
                if elements == 1
                    && n.as_name().uri().is_empty()
                    && ["from", "to", "type"]
                        .contains(&n.as_name().local_name())
                    && (1..=64).contains(&text.chars().count())
                {
                    seed.value(n, text);
                }
                n
            }
            _ => continue,
        };
        let n = name.as_name();
        if NAMESPACES.contains(&n.uri())
            && n.local_name().chars().count() <= 64
        {
            seed.name(name);
        }
    }
}

/// Messages that start with names and values of those before them, as
/// kilo writes them: the same octets, and the same documents back.
#[test]
fn seeded_documents() {
    let rows: Vec<Vec<&str>> =
        include_str!("../fixtures/exi2-stream/seed.tsv")
            .lines()
            .filter(|l| !l.starts_with('#'))
            .map(|l| l.split('\t').collect())
            .collect();
    for sender in ["client", "server", "churn"] {
        let mut w = StreamWriter::new(Vec::new()).unwrap();
        let mut r = StreamReader::<64>::new(StreamConfig::new()).unwrap();
        *w.seed_mut() = Seed::new(256);
        *r.seed_mut() = Seed::new(256);
        r.feed(&std::mem::take(w.sink_mut()));
        for row in rows.iter().filter(|r| r[0] == sender) {
            let events = xml_events(row[1]);
            w.start_document(DocumentConfig::new(Options::default())).unwrap();
            for e in &events {
                w.event(&e.as_event()).unwrap();
            }
            let item = std::mem::take(w.sink_mut());
            assert_eq!(item, hex(row[2]), "{}", row[1]);
            remember(w.seed_mut(), &events);

            let mut back = Vec::new();
            let mut rest = &item[..];
            loop {
                rest = &rest[r.feed(rest)..];
                match r.next().unwrap() {
                    Step::Event(e, _) => back.push(e.to_owned()),
                    Step::NeedInput if rest.is_empty() => break,
                    _ => {}
                }
            }
            assert_eq!(content(&back, false), content(&events, false));
            remember(r.seed_mut(), &back);
            assert!(r.seed_mut() == w.seed_mut());
        }
    }
}

/// A seed over a limit is refused before anything is written, and the
/// stream goes on.
#[test]
fn a_seed_over_a_limit() {
    let w = StreamWriter::new(Vec::new()).unwrap();
    let mut w = w.limits(Limits::new().max_names(1));
    *w.seed_mut() = Seed::new(2);
    w.seed_mut().name("a");
    w.seed_mut().name("b");
    let plain = || DocumentConfig::new(Options::default());
    let e = w.start_document(plain()).unwrap_err();
    assert_eq!((e.kind(), w.sink().len()), (ErrorKind::Limit, 1));
    *w.seed_mut() = Seed::default();
    w.start_document(plain()).unwrap();
    w.start_element("a").unwrap();
}

/// `<a t="string">binary</a>`, both sensitive.
fn sensitive() -> GrammarFile {
    let mut b = GrammarSet::builder();
    let string = b.simple_type(None, Representation::String { charset: None });
    let base64 =
        b.simple_type(None, Representation::Binary(BinaryKind::Base64));
    let t = b.simple_type(None, Representation::Sensitive(string));
    let v = b.simple_type(None, Representation::Sensitive(base64));
    let ty = b.complex_type(
        None,
        vec![
            vec![Prod::At { name: OwnedName::new("", "t"), ty: t, next: 1 }],
            vec![Prod::Ch { ty: v, next: 2 }],
            vec![Prod::EE],
        ],
    );
    let a = b.element(OwnedName::new("", "a"), ty, false);
    b.global(a);
    let octets = b.build().unwrap().to_exig().unwrap();
    let file = GrammarFile::new(&octets).unwrap();
    assert_eq!(file.grammars().to_exig().unwrap(), octets);
    file
}

const KEY: [u8; 32] = {
    let mut key = [0; 32];
    let mut i = 0;
    while i < 32 {
        key[i] = i as u8;
        i += 1;
    }
    key
};
const TEXT: &str = "pass word €";

fn write_sensitive(
    w: &mut StreamWriter<Vec<u8>>,
    options: &Options,
    octets: &[u8],
) -> Result<Vec<u8>> {
    let start = w.sink().len();
    w.start_document(DocumentConfig::new(options.clone()).grammar(1))?;
    w.start_element("a")?;
    w.attribute("t", TEXT)?;
    w.text(Value::Binary(octets, BinaryKind::Base64))?;
    w.end_element()?;
    w.end_document()?;
    Ok(w.sink()[start..].to_vec())
}

/// Masks, and keys that go on from document to document, in every
/// coding and in any pieces.
#[test]
fn sensitive_values() {
    let octets: Vec<u8> = (100..140).collect();
    let strict = || Options::builder().strict(true);
    for (options, known) in [
        // The masked values as Python's hmac makes them.
        (strict().coding(Coding::ByteAligned), true),
        (strict(), false),
        (strict().preserve(Preserve::LEXICAL_VALUES), false),
        #[cfg(feature = "compression")]
        (strict().coding(Coding::Compression), false),
        #[cfg(feature = "compression")]
        (strict().coding(Coding::PreCompression), false),
    ] {
        let options = options.build().unwrap();
        let file = sensitive();
        let mut w = StreamWriter::new(Vec::new()).unwrap();
        w.grammar(&file).unwrap();
        w.set_sensitive_key(KEY);
        let first = write_sensitive(&mut w, &options, &octets).unwrap();
        // Taken back, so its keys are used for the next.
        w.start_document(DocumentConfig::new(options.clone()).grammar(1))
            .unwrap();
        w.start_element("a").unwrap();
        w.attribute("t", TEXT).unwrap();
        w.cancel_document().unwrap();
        let second = write_sensitive(&mut w, &options, &octets).unwrap();
        assert_ne!(first, second);
        if known {
            let want = hex(MASKED);
            let two = [&first[..], &second].concat();
            let split = want.len() - TEXT.len() - 1;
            assert!(two.windows(split).any(|o| o == &want[..split]));
            assert!(two.windows(14).any(|o| o == &want[split..]));
        }
        for size in [1, 7, 1000] {
            let mut r = StreamReader::<64>::new(StreamConfig::new()).unwrap();
            r.set_sensitive_key(KEY);
            let mut values = Vec::new();
            for piece in w.sink().chunks(size) {
                let mut rest = piece;
                loop {
                    rest = &rest[r.feed(rest)..];
                    match r.next().unwrap() {
                        Step::Event(Event::Attribute(_, v), _)
                        | Step::Event(Event::Characters(v), _) => {
                            values.push(v.to_owned())
                        }
                        Step::NeedInput if rest.is_empty() => break,
                        _ => {}
                    }
                }
            }
            let t = OwnedValue::Str(TEXT.into());
            let v = OwnedValue::Binary(octets[..].into(), BinaryKind::Base64);
            assert_eq!(values, [t.clone(), v.clone(), t, v]);
        }
    }
}
const MASKED: &str = "0d45ec5c4de48f6ef4a3ec64a75628d121962891bdf30d3a666a37e5182870600c5e01674fd2909bf2cfa5509a85aa03d9faadd06539dc0d7a4ca73f84a919191af730b4d8";

/// Without a key, and for a value the type cannot hold, nothing is
/// sent.
#[test]
fn sensitive_values_that_are_refused() {
    let options = Options::builder().build().unwrap();
    let mut w = StreamWriter::new(Vec::new()).unwrap();
    w.grammar(&sensitive()).unwrap();
    let len = w.sink().len();
    let e = write_sensitive(&mut w, &options, b"x").unwrap_err();
    assert_eq!((e.kind(), w.sink().len()), (ErrorKind::State, len));
    w.cancel_document().unwrap();

    w.set_sensitive_key(KEY);
    w.start_document(DocumentConfig::new(options).grammar(1)).unwrap();
    w.start_element("a").unwrap();
    w.attribute("t", TEXT).unwrap();
    // Not as plain text either, which a stream without strict has.
    let e = w.text("not Base64!").unwrap_err();
    assert_eq!((e.kind(), w.sink().len()), (ErrorKind::Arg, len));
    w.cancel_document().unwrap();

    let mut b = GrammarSet::builder();
    let string = b.simple_type(None, Representation::String { charset: None });
    let t = b.simple_type(None, Representation::Sensitive(string));
    b.simple_type(None, Representation::List(t));
    assert_eq!(b.build().unwrap_err().kind(), ErrorKind::Schema);
}

#[cfg(feature = "xsd")]
fn token_schema(types: &str, token: &str) -> Result<GrammarSet> {
    GrammarSet::from_xsd(
        format!(
            r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"
                xmlns:g="urn:exig:draft-4">
              {types}
              <xs:element name="a"><xs:complexType><xs:simpleContent>
                <xs:extension base="xs:string">
                  <xs:attribute name="t" {token}/>
                </xs:extension>
              </xs:simpleContent></xs:complexType></xs:element>
            </xs:schema>"#
        )
        .as_bytes(),
    )
}

/// A schema marks a type, and what derives from it stays marked. The
/// value is then never on the wire as it is.
#[cfg(feature = "xsd")]
#[test]
fn sensitive_types_of_a_schema() {
    let types = r#"
      <xs:simpleType name="T" g:sensitive="true">
        <xs:restriction base="xs:string"/></xs:simpleType>
      <xs:simpleType name="Plain">
        <xs:restriction base="xs:string"/></xs:simpleType>
      <xs:simpleType name="Short" g:sensitive="false">
        <xs:restriction base="T"><xs:maxLength value="8"/>
        <xs:pattern value="[a-z]*"/></xs:restriction></xs:simpleType>
      <xs:simpleType name="Two"><xs:restriction base="T">
        <xs:enumeration value="secret"/><xs:enumeration value="other"/>
        </xs:restriction></xs:simpleType>"#;
    for (ty, hidden) in
        [("T", true), ("Short", true), ("Two", true), ("Plain", false)]
    {
        let set = token_schema(types, &format!("type=\"{ty}\"")).unwrap();
        let t = set.simple_type_id("", ty).unwrap();
        assert!(set.check_simple_value(t, "secret").is_ok());
        let long = set.check_simple_value(t, "much too long");
        assert_eq!(long.is_err(), ["Short", "Two"].contains(&ty), "{ty}");

        let file = GrammarFile::new(&set.to_exig().unwrap()).unwrap();
        for strict in [true, false] {
            let options = Options::builder()
                .strict(strict)
                .coding(Coding::ByteAligned)
                .build()
                .unwrap();
            let mut w = StreamWriter::new(Vec::new()).unwrap();
            w.grammar(&file).unwrap();
            w.set_sensitive_key(KEY);
            let start = w.sink().len();
            w.start_document(DocumentConfig::new(options).grammar(1)).unwrap();
            w.start_element("a").unwrap();
            w.attribute("t", "secret").unwrap();
            w.text("x").unwrap();
            w.end_element().unwrap();
            w.end_document().unwrap();
            let shown = w.sink()[start..].windows(6).any(|o| o == b"secret");
            assert_eq!(shown, !hidden, "{ty}");
            let mut r: StreamReader =
                StreamReader::new(StreamConfig::new()).unwrap();
            r.set_sensitive_key(KEY);
            r.feed(w.sink());
            let mut found = false;
            while let Step::Event(e, _) = r.next().unwrap() {
                if let Event::Attribute(_, v) = e {
                    found = v.as_str() == Some("secret");
                }
            }
            assert!(found, "{ty}");
        }
    }
}

/// A mark that cannot be kept is an error, never ignored.
#[cfg(feature = "xsd")]
#[test]
fn sensitive_marks_that_are_refused() {
    let simple = |mark: &str, body: &str| {
        format!("<xs:simpleType name=\"T\" {mark}>{body}</xs:simpleType>")
    };
    let string = r#"<xs:restriction base="xs:string"/>"#;
    let secret = "<xs:simpleType g:sensitive=\"true\"><xs:restriction \
                  base=\"xs:string\"/></xs:simpleType>";
    let yes = "g:sensitive=\"true\"";
    for (types, token) in [
        (simple("g:sensitive=\"yes\"", string), "type=\"T\""),
        (simple("g:Sensitive=\"true\"", string), "type=\"T\""),
        (simple("", string), "type=\"T\" g:sensitive=\"true\""),
        (simple(yes, r#"<xs:restriction base="xs:int"/>"#), "type=\"T\""),
        (simple(yes, r#"<xs:list itemType="xs:int"/>"#), "type=\"T\""),
        (simple(yes, r#"<xs:union memberTypes="xs:int"/>"#), "type=\"T\""),
        (simple("", &format!("<xs:list>{secret}</xs:list>")), "type=\"T\""),
        (simple("", &format!("<xs:union>{secret}</xs:union>")), "type=\"T\""),
    ] {
        let e = token_schema(&types, token).expect_err(&types);
        assert_eq!(e.kind(), ErrorKind::Schema, "{types}");
    }
}

/// Without `exact` a drawing may come back in another spelling, never
/// as another drawing: `01.5` after an arc's radii is two flags and
/// `.5`.
#[test]
fn drawings_in_another_spelling() {
    let bytes = std::fs::read("fixtures/exi2-stream/drawing.exig").unwrap();
    let file = GrammarFile::new(&bytes).unwrap();
    for (name, given, back) in [
        ("fill", "#aabbcc", "#AABBCC"),
        ("fill", "#abc", "#abc"),
        ("fill", "red", "red"),
        ("d", "M.1 1.50l1e-16-.5", "M0.1 1.5l0.0000000000000001-0.5"),
        ("d", "M0 0a1 1 0 01.5 2", "M0 0a1 1 0 01.5 2"),
        ("d", "M0 0a1 1 0 00-.5.5", "M0 0a1 1 0 00-0.50.5"),
        ("transform", "scale(.5)", "scale(0.5)"),
    ] {
        let options = Options::builder().strict(true).build().unwrap();
        let mut w = StreamWriter::new(Vec::new()).unwrap();
        w.grammar(&file).unwrap();
        w.start_document(DocumentConfig::new(options).grammar(1)).unwrap();
        w.start_element(("http://www.w3.org/2000/svg", "path")).unwrap();
        w.attribute(name, given).unwrap();
        w.end_element().unwrap();
        w.end_document().unwrap();
        let mut r: StreamReader =
            StreamReader::new(StreamConfig::new()).unwrap();
        r.feed(w.sink());
        let mut found = None;
        while let Step::Event(e, _) = r.next().unwrap() {
            if let Event::Attribute(_, v) = e {
                let mut text = vec![0; 99];
                found = Some(v.write_lexical(&mut text).unwrap().to_string());
            }
        }
        assert_eq!(found.as_deref(), Some(back), "{given}");
    }
}
