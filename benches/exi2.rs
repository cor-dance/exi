// benches/exi2.rs
//
// Small messages over one connection: EXI 2 against EXI 1 and
// compressed text Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Sizes and times of small messages on one connection, in EXI 2 (a
//! preview), EXI 1, and XML text with and without gzip, zlib and zstd.
//!
//!     cargo bench --bench exi2 --features dom,exi2 [-- --quick | chat
//! iot commands | --grammar FILE.exig DOC.xml ...]
//!
//! With `--grammar`, it measures what one grammar does for documents of
//! your own: against XML text, no grammar, and a grammar learned from
//! each document. `strings` has the values as text, so the difference
//! to the last rows is what the types in the grammar do. Comments,
//! layout and the DTD are left out everywhere, and a value
//! may have 64 KB at most. For the SVG grammar of
//! the tests: `fixtures/exi2-stream/svg.exig`.
//!
//! The messages are the synthetic XMPP sessions that
//! `benches/codecs.rs` describes, 1500 in each, one after the other.
//! The grammars and the zstd dictionary are learned from the training
//! session, never from the messages measured.
//!
//! What is counted, so that the rows compare:
//!
//! - All octets a TCP connection carries. EXI 2 and plain XML text show
//!   where a message ends, and so does a session-wide compressor to the
//!   XML parser behind it. The others get a length before each message:
//!   one octet below 128, else two.
//! - `start` is sent once per connection and is in `total`. A schema or
//!   dictionary agreed ahead of time is not sent, so not counted.
//! - `each` rows share nothing between messages. `session` rows
//!   compress each message with what came before it. That is smaller,
//!   keeps a window in memory for each connection, and lets an attacker
//!   who can add text learn about other messages from their length.
//! - Encoding starts from events, decoding ends with them, and every
//!   message is flushed and read before the next. Readers and writers
//!   are reused where they can be. Times are per message.
//!
//! The last row is not in the draft of EXI 2. It shows what a
//! dictionary would add to a grammar: each document compressed by zstd
//! with one.
//!
//! Every message is read back and compared. Values can change form
//! where the grammar gives them a type (`42` to `42.0`): `changed`
//! counts the messages with one.
//!
//! Writes `target/bench/exi2.csv` and `exi2.meta`, with `--grammar`
//! `exi2-grammar.csv` and `.meta`.

mod common;
#[path = "../fuzz/fuzz_targets/support/essence.rs"]
mod essence;

use std::fmt::Write as _;
use std::hint::black_box;
use std::io::Write as _;
use std::time::{Duration, Instant};

use common::Stats;
use essence::essence;
use exi::dom::learn::{Fit, Learner};
use exi::exi2::{
    DocumentConfig, GrammarFile, StreamConfig, StreamReader, StreamWriter,
};
use exi::grammar::{GrammarSet, Grammars};
use exi::strings::{GlobalConfig, GlobalStrings};
use exi::xml::{XmlConfig, XmlReader, XmlWriter, XmlWriterConfig};
use exi::{
    Coding, Event, EventSink, Header, Options, OwnedEvent, Preserve, Reader,
    ReaderConfig, SchemaId, Step, Writer, WriterConfig,
};
use flate2::{
    Compress, Compression, Decompress, FlushCompress, FlushDecompress,
};

type Message = Vec<OwnedEvent>;

/// What one connection sent.
struct Wire {
    start: Vec<u8>,
    messages: Vec<Vec<u8>>,
    /// Octets before each message that say how long it is.
    framed: bool,
}

impl Wire {
    fn sizes(&self) -> Vec<usize> {
        let length = |n| match (self.framed, n < 128) {
            (false, _) => 0,
            (_, true) => 1,
            _ => 2,
        };
        self.messages.iter().map(|m| m.len() + length(m.len())).collect()
    }
}

/// A way to send messages: encodes a session, and decodes it giving
/// each event to the callback.
type Encode<'a> = Box<dyn Fn(&[Message]) -> Wire + 'a>;
type Decode<'a> = Box<dyn Fn(&Wire, &mut dyn FnMut(&Event<'_>)) + 'a>;

fn send(w: &mut impl EventSink, m: &Message) {
    for e in m {
        w.event(&e.as_event()).unwrap();
    }
}

fn write_xml(m: &Message) -> Vec<u8> {
    let mut w = XmlWriter::new(Vec::new(), XmlWriterConfig::new());
    send(&mut w, m);
    w.into_sink()
}

fn read_xml(g: &Grammars<'_>, xml: &[u8], see: &mut dyn FnMut(&Event<'_>)) {
    let mut r: XmlReader = XmlReader::new(XmlConfig::new(), g);
    let mut rest = xml;
    loop {
        rest = &rest[r.feed(rest)..];
        if rest.is_empty() {
            r.end_input();
        }
        loop {
            match r.next().unwrap() {
                Step::Event(e, _) => see(&e),
                Step::NeedInput => break,
                Step::End => return,
            }
        }
    }
}

/// XML text through functions that pack and unpack each message.
fn text<'a, P, U>(
    g: &'a Grammars<'a>,
    framed: bool,
    packer: impl Fn() -> P + 'a,
    unpacker: impl Fn() -> U + 'a,
) -> (Encode<'a>, Decode<'a>)
where
    P: FnMut(Vec<u8>) -> Vec<u8>,
    U: FnMut(&[u8]) -> Vec<u8>,
{
    (
        Box::new(move |all| {
            let mut pack = packer();
            let messages = all.iter().map(|m| pack(write_xml(m))).collect();
            Wire { start: Vec::new(), messages, framed }
        }),
        Box::new(move |wire, see| {
            let mut unpack = unpacker();
            for m in &wire.messages {
                read_xml(g, &unpack(m), see);
            }
        }),
    )
}

fn exi1<'a>(
    g: &'a Grammars<'a>,
    options: Options,
    header: Header,
) -> (Encode<'a>, Decode<'a>) {
    let out_of_band = options.clone();
    (
        Box::new(move |all| {
            let cfg = WriterConfig::new(options.clone(), g).header(header);
            let mut w = Writer::new(Vec::new(), cfg).unwrap();
            let messages = all
                .iter()
                .map(|m| {
                    send(&mut w, m);
                    w.reset(Vec::new())
                })
                .collect();
            Wire { start: Vec::new(), messages, framed: true }
        }),
        Box::new(move |wire, see| {
            let cfg = ReaderConfig::new(g).options(out_of_band.clone());
            let mut r: Reader<'_> = Reader::new(cfg).unwrap();
            for m in &wire.messages {
                let mut rest = &m[..];
                'message: loop {
                    rest = &rest[r.feed(rest)..];
                    if rest.is_empty() {
                        r.end_input();
                    }
                    loop {
                        match r.next().unwrap() {
                            Step::Event(e, _) => see(&e),
                            Step::NeedInput => break,
                            Step::End => break 'message,
                        }
                    }
                }
                r.reset();
            }
        }),
    )
}

fn exi2<'a>(
    file: Option<&'a GrammarFile>,
    by_digest: bool,
    options: Options,
) -> (Encode<'a>, Decode<'a>) {
    (
        Box::new(move |all| {
            let mut w = StreamWriter::new(Vec::new()).unwrap();
            let number = match file {
                Some(f) if by_digest => w.grammar_by_digest(f).unwrap(),
                Some(f) => w.grammar(f).unwrap(),
                None => 0,
            };
            let start = std::mem::take(w.sink_mut());
            let cfg = DocumentConfig::new(options.clone()).grammar(number);
            let messages = all
                .iter()
                .map(|m| {
                    w.start_document(cfg.clone()).unwrap();
                    send(&mut w, m);
                    std::mem::take(w.sink_mut())
                })
                .collect();
            Wire { start, messages, framed: false }
        }),
        Box::new(move |wire, see| {
            let mut cfg = StreamConfig::new();
            if let Some(f) = file.filter(|_| by_digest) {
                cfg = cfg.known(f.clone());
            }
            let mut r: StreamReader = StreamReader::new(cfg).unwrap();
            for m in std::iter::once(&wire.start).chain(&wire.messages) {
                let mut rest = &m[..];
                while !rest.is_empty() {
                    rest = &rest[r.feed(rest)..];
                    while let Step::Event(e, _) = r.next().unwrap() {
                        see(&e);
                    }
                }
            }
        }),
    )
}

/// Each document after a grammar of its own.
fn learned<'a>(
    files: &'a [GrammarFile],
    options: Options,
) -> (Encode<'a>, Decode<'a>) {
    let encode = move |all: &[Message]| {
        let mut w = StreamWriter::new(Vec::new()).unwrap();
        let mut messages = Vec::new();
        for (m, f) in all.iter().zip(files) {
            let n = w.grammar(f).unwrap();
            let cfg = DocumentConfig::new(options.clone()).grammar(n);
            w.start_document(cfg).unwrap();
            send(&mut w, m);
            messages.push(std::mem::take(w.sink_mut()));
        }
        Wire { start: Vec::new(), messages, framed: false }
    };
    (Box::new(encode), exi2(None, false, Options::default()).1)
}

/// Each message of another format compressed with a dictionary for it.
fn with_dictionary<'a>(
    (encode, decode): (Encode<'a>, Decode<'a>),
    dict: &'a [u8],
) -> (Encode<'a>, Decode<'a>) {
    (
        Box::new(move |all| {
            let Wire { start, messages, .. } = encode(all);
            let messages =
                messages.into_iter().map(zstd_packer(3, dict)).collect();
            Wire { start, messages, framed: true }
        }),
        Box::new(move |wire, see| {
            let mut unpack = zstd_unpacker(dict);
            let messages = wire.messages.iter().map(|m| unpack(m)).collect();
            let start = wire.start.clone();
            decode(&Wire { start, messages, framed: false }, see);
        }),
    )
}

fn gzip(data: Vec<u8>) -> Vec<u8> {
    let mut z = flate2::write::GzEncoder::new(Vec::new(), Compression::new(6));
    z.write_all(&data).unwrap();
    z.finish().unwrap()
}

fn gunzip(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut z = flate2::read::GzDecoder::new(data);
    std::io::Read::read_to_end(&mut z, &mut out).unwrap();
    out
}

fn zstd_packer(level: i32, dict: &[u8]) -> impl FnMut(Vec<u8>) -> Vec<u8> {
    let mut c = zstd::bulk::Compressor::with_dictionary(level, dict).unwrap();
    // The smallest frames: the dictionary is agreed.
    c.include_checksum(false).unwrap();
    c.include_dictid(false).unwrap();
    move |m| c.compress(&m).unwrap()
}

fn zstd_unpacker(dict: &[u8]) -> impl FnMut(&[u8]) -> Vec<u8> {
    let mut d = zstd::bulk::Decompressor::with_dictionary(dict).unwrap();
    move |m| d.decompress(m, 1 << 24).unwrap()
}

/// XEP-0138: one zlib stream, flushed after each message.
fn zlib_packer() -> impl FnMut(Vec<u8>) -> Vec<u8> {
    let mut z = Compress::new(Compression::new(6), true);
    move |m| {
        let mut out = Vec::with_capacity(m.len() + 64);
        z.compress_vec(&m, &mut out, FlushCompress::Sync).unwrap();
        out
    }
}

fn zlib_unpacker() -> impl FnMut(&[u8]) -> Vec<u8> {
    let mut z = Decompress::new(true);
    move |m| {
        let mut out = Vec::with_capacity(4096);
        z.decompress_vec(m, &mut out, FlushDecompress::Sync).unwrap();
        assert!(out.len() < out.capacity(), "a longer message");
        out
    }
}

fn zstd_stream_packer() -> impl FnMut(Vec<u8>) -> Vec<u8> {
    let mut z = zstd::stream::write::Encoder::new(Vec::new(), 3).unwrap();
    move |m| {
        z.write_all(&m).unwrap();
        z.flush().unwrap();
        std::mem::take(z.get_mut())
    }
}

fn zstd_stream_unpacker() -> impl FnMut(&[u8]) -> Vec<u8> {
    let mut z = zstd::stream::write::Decoder::new(Vec::new()).unwrap();
    move |m| {
        z.write_all(m).unwrap();
        z.flush().unwrap();
        std::mem::take(z.get_mut())
    }
}

fn time(quick: bool, mut f: impl FnMut()) -> Stats {
    let mut v = Vec::new();
    let start = Instant::now();
    while v.is_empty()
        || !quick
            && v.len() < 25
            && (v.len() < 5 || start.elapsed() < Duration::from_millis(400))
    {
        let t = Instant::now();
        f();
        v.push(t.elapsed());
    }
    Stats::of(v)
}

/// Sizes and times of `messages` in each format, printed and added to
/// `csv`. `exig` is the size of the grammar.
fn measure(
    kind: &str,
    messages: &[Message],
    text_octets: usize,
    exig: usize,
    formats: &[(&str, (Encode<'_>, Decode<'_>))],
    quick: bool,
    csv: &mut String,
) {
    println!(
        "\n{kind}: {} messages, {text_octets} octets of text, a grammar \
         of {} octets\n{:36} {:>6} {:>8} {:>7} {:>6} {:>5} {:>7} {:>8} \
         {:>8}",
        messages.len(),
        exig,
        "",
        "start",
        "total",
        "of text",
        "median",
        "p95",
        "changed",
        "enc µs",
        "dec µs"
    );
    for (name, (encode, decode)) in formats {
        let wire = encode(messages);
        let mut back: Vec<Message> = Vec::new();
        decode(&wire, &mut |e| {
            if matches!(e, Event::StartDocument) {
                back.push(Message::new());
            }
            back.last_mut().unwrap().push(e.to_owned());
        });
        assert_eq!(back.len(), messages.len(), "{kind} {name}");
        let mut changed = 0;
        for (b, m) in back.into_iter().zip(messages) {
            let (b, m) = (essence(b), essence(m.clone()));
            // Whatever the types, the same names in the same order.
            let names = |v: &[String]| -> Vec<String> {
                let name = |s: &String| match s.as_bytes()[0] {
                    b'@' => s[..=s.find('=').unwrap()].into(),
                    b'"' => "\"".into(),
                    _ => s.clone(),
                };
                v.iter().map(name).collect()
            };
            assert_eq!(names(&b), names(&m), "{kind} {name}");
            changed += usize::from(b != m);
        }
        let encoded = time(quick, || {
            black_box(encode(messages));
        });
        let decoded = time(quick, || {
            let mut n = 0u64;
            decode(&wire, &mut |e| {
                black_box(e);
                n += 1;
            });
            black_box(n);
        });
        let each =
            |s: &Stats| s.median.as_secs_f64() * 1e6 / messages.len() as f64;
        let mut sizes = wire.sizes();
        let total = wire.start.len() + sizes.iter().sum::<usize>();
        sizes.sort_unstable();
        let (median, p95) =
            (sizes[sizes.len() / 2], sizes[sizes.len() * 95 / 100]);
        println!(
            "{name:36} {:>6} {total:>8} {:>6.1}% {median:>6} {p95:>5} \
             {changed:>7} {:>8.2} {:>8.2}",
            wire.start.len(),
            100.0 * total as f64 / text_octets as f64,
            each(&encoded),
            each(&decoded),
        );
        writeln!(
            csv,
            "{kind},\"{name}\",{},{text_octets},{},{total},{median},\
             {p95},{changed},{:.3},{:.3},{:.3},{:.3}",
            messages.len(),
            wire.start.len(),
            each(&encoded),
            encoded.spread(),
            each(&decoded),
            decoded.spread(),
        )
        .unwrap();
    }
}

/// One grammar for documents of your own.
fn measure_grammar(
    exig: &str,
    docs: &[&String],
    g0: &Grammars<'_>,
    quick: bool,
    csv: &mut String,
) {
    let file = GrammarFile::new(&std::fs::read(exig).unwrap()).unwrap();
    let read = |path: &&String| {
        let mut m = Message::new();
        read_xml(g0, &std::fs::read(path).unwrap(), &mut |e| match e {
            Event::Comment(_)
            | Event::ProcessingInstruction { .. }
            | Event::Doctype { .. } => {}
            Event::Characters(v)
                if v.as_str().is_some_and(|s| s.trim().is_empty()) => {}
            e => m.push(e.to_owned()),
        });
        m
    };
    let messages: Vec<Message> = docs.iter().map(read).collect();
    let texts: Vec<_> = messages.iter().map(write_xml).collect();
    let learn = |xml: &Vec<u8>| {
        let mut l = Learner::new().fit(Fit::General);
        l.xml(xml).unwrap();
        let exig = l.grammars().unwrap().to_exig().unwrap();
        GrammarFile::new(&exig).unwrap()
    };
    let own: Vec<_> = texts.iter().map(learn).collect();
    let options = || Options::builder().coding(Coding::BitPacked);
    let loose = options().build().unwrap();
    let strict = options().strict(true).build().unwrap();
    let strings = options()
        .strict(true)
        .preserve(Preserve::LEXICAL_VALUES)
        .build()
        .unwrap();
    let formats = [
        ("xml", text(g0, false, || |m| m, || |m: &[u8]| m.to_vec())),
        ("xml, gzip each", text(g0, true, || gzip, || gunzip)),
        (
            "xml, zstd each",
            text(g0, true, || zstd_packer(3, &[]), || zstd_unpacker(&[])),
        ),
        ("exi 2, no grammar", exi2(None, false, loose)),
        ("exi 2, a learned grammar each", learned(&own, strict.clone())),
        ("exi 2, one grammar, strings", exi2(Some(&file), false, strings)),
        ("exi 2, one grammar", exi2(Some(&file), false, strict.clone())),
        ("exi 2, one grammar, known", exi2(Some(&file), true, strict)),
    ];
    let octets = texts.iter().map(Vec::len).sum();
    let size = file.octets().len();
    measure("grammar", &messages, octets, size, &formats, quick, csv);
}

fn main() {
    let args: Vec<String> =
        std::env::args().skip(1).filter(|a| a != "--bench").collect();
    let quick = args.iter().any(|a| a == "--quick");
    let kinds: Vec<&String> =
        args.iter().filter(|a| !a.starts_with("--")).collect();
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let none = GrammarSet::schemaless();
    let g0 = none.attach(&strings).unwrap();
    let mut csv = String::from(
        "session,format,messages,text,start,total,median,p95,changed,\
         encode_us,encode_spread,decode_us,decode_spread\n",
    );
    let grammar = args.iter().any(|a| a == "--grammar");
    if grammar {
        let (exig, docs) = kinds.split_first().expect("FILE.exig DOC.xml ...");
        measure_grammar(exig, docs, &g0, quick, &mut csv);
    }
    for kind in ["chat", "iot", "commands"] {
        if grammar || !kinds.is_empty() && !kinds.iter().any(|k| *k == kind) {
            continue;
        }
        let load = |which| {
            let path = format!("benches/xmpp/{kind}-{which}.xml");
            std::fs::read_to_string(common::package(&path)).ok()
        };
        let (Some(train), Some(test)) = (load("train"), load("test")) else {
            println!(
                "{kind} skipped: run python3 benches/xmpp/gen_sessions.py"
            );
            continue;
        };
        let message = |line: &str| {
            let mut m = Message::new();
            read_xml(&g0, line.as_bytes(), &mut |e| m.push(e.to_owned()));
            m
        };
        let messages: Vec<Message> = test.lines().map(message).collect();
        let text_octets: usize = test.lines().map(str::len).sum();
        let mut learn = Learner::new().fit(Fit::General);
        for l in train.lines() {
            learn.xml(l.as_bytes()).unwrap();
        }
        let exig = learn.grammars().unwrap().to_exig().unwrap();
        let file = GrammarFile::new(&exig).unwrap();
        let g1 = file.grammars().attach(&strings).unwrap();
        let samples: Vec<&[u8]> = train.lines().map(str::as_bytes).collect();
        let dict = zstd::dict::from_samples(&samples, 16 * 1024).unwrap();

        let options =
            |coding, strict| Options::builder().coding(coding).strict(strict);
        let bit = |strict| options(Coding::BitPacked, strict).build().unwrap();
        let byte = options(Coding::ByteAligned, true).build().unwrap();
        let named = options(Coding::BitPacked, true)
            .schema_id(SchemaId::Id("urn:example:1".into()))
            .build()
            .unwrap();
        let bare = Header::Bare { cookie: false };
        // Trained on the training session in this format.
        let sample: Vec<Message> = train.lines().map(message).collect();
        let sample = exi2(Some(&file), true, byte.clone()).0(&sample).messages;
        let exi2_dict = zstd::dict::from_samples(&sample, 16 * 1024).unwrap();
        let plain = || |m| m;
        let copy = || |m: &[u8]| m.to_vec();
        let formats: Vec<(&str, (Encode<'_>, Decode<'_>))> = vec![
            ("xml", text(&g0, false, plain, copy)),
            ("xml, gzip each", text(&g0, true, || gzip, || gunzip)),
            (
                "xml, zstd each",
                text(&g0, true, || zstd_packer(3, &[]), || zstd_unpacker(&[])),
            ),
            (
                "xml, zstd each, 16K dictionary",
                text(
                    &g0,
                    true,
                    || zstd_packer(3, &dict),
                    || zstd_unpacker(&dict),
                ),
            ),
            (
                "xml, zlib session",
                text(&g0, false, zlib_packer, zlib_unpacker),
            ),
            (
                "xml, zstd session",
                text(&g0, false, zstd_stream_packer, zstd_stream_unpacker),
            ),
            ("exi 1, no schema", exi1(&g0, bit(false), bare)),
            (
                "exi 1, schema in each header",
                exi1(&g1, named, Header::WithOptions { cookie: false }),
            ),
            ("exi 1, schema agreed", exi1(&g1, bit(true), bare)),
            ("exi 2, no grammar", exi2(None, false, bit(false))),
            ("exi 2, grammar sent", exi2(Some(&file), false, bit(true))),
            ("exi 2, grammar known", exi2(Some(&file), true, bit(true))),
            (
                "exi 2, grammar known, byte-aligned",
                exi2(Some(&file), true, byte.clone()),
            ),
            (
                "(exi 2, the same + 16K dictionary)",
                with_dictionary(exi2(Some(&file), true, byte), &exi2_dict),
            ),
        ];
        measure(
            kind,
            &messages,
            text_octets,
            exig.len(),
            &formats,
            quick,
            &mut csv,
        );
    }
    let name = if grammar { "exi2-grammar" } else { "exi2" };
    let path = common::out_dir().join(format!("{name}.csv"));
    std::fs::write(&path, csv).unwrap();
    println!("\nwrote {}", path.display());
    common::write_meta(name);
}
