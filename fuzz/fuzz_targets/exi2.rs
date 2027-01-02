//! EXI 2 streams: XML text written as documents, plain and with
//! embedded elements, reads back with its content, and arbitrary
//! streams end the same in any pieces.
#![no_main]

#[path = "support/essence.rs"]
mod essence;

use std::sync::OnceLock;

use essence::essence;
use exi::dom::Document;
use exi::exi2::*;
use exi::strings::{GlobalConfig, GlobalStrings};
use exi::{
    Coding, ErrorKind, Limits, Options, OwnedEvent, OwnedName, Preserve, Step,
};
use libfuzzer_sys::fuzz_target;

fn files() -> &'static [GrammarFile] {
    static FILES: OnceLock<Vec<GrammarFile>> = OnceLock::new();
    FILES.get_or_init(|| {
        [
            &include_bytes!("../../fixtures/exi2-stream/client.exig")[..],
            include_bytes!("../../fixtures/exi2-stream/receipts.exig"),
            include_bytes!("../../fixtures/exi2-stream/states.exig"),
            include_bytes!("../../fixtures/exi2-stream/reading.exig"),
        ]
        .map(|f| GrammarFile::new(f).unwrap())
        .into()
    })
}

/// The events and how the stream ended.
fn read<const N: usize>(
    data: &[u8],
    size: usize,
    skip: bool,
    seed: &Seed,
) -> (Vec<OwnedEvent>, Option<ErrorKind>) {
    // The writer has no limit on integers.
    let limits = Limits::new()
        .max_grammar_bytes(8192)
        .max_grammars(16)
        .max_integer_octets(1 << 20);
    let mut cfg = StreamConfig::new().limits(limits).skip_missing(skip);
    for f in files() {
        cfg = cfg.known(f.clone());
    }
    let mut r = StreamReader::<N>::new(cfg).unwrap();
    *r.seed_mut() = seed.clone();
    let mut events = Vec::new();
    let mut rest = data;
    loop {
        let n = r.feed(&rest[..size.min(rest.len())]);
        rest = &rest[n..];
        if rest.is_empty() {
            r.end_input();
        }
        loop {
            match r.next() {
                Ok(Step::Event(e, _)) => events.push(e.to_owned()),
                Ok(Step::NeedInput) if rest.is_empty() => {
                    panic!("asked for input after its end")
                }
                Ok(Step::NeedInput) => break,
                Ok(Step::End) => return (events, None),
                Err(e) => return (events, Some(e.kind())),
            }
        }
    }
}

fuzz_target!(|data: &[u8]| {
    let [flags, input @ ..] = data else { return };
    let size = (*flags as usize / 2 % 64 + 1).max(input.len() / 64);
    if flags & 128 != 0 {
        let skip = flags & 1 != 0;
        let mut seed = Seed::new(8);
        seed.name("a");
        seed.value("b", "c");
        let whole = read::<4096>(input, usize::MAX, skip, &seed);
        let pieces = read::<64>(input, size, skip, &seed);
        assert!(whole.0 == pieces.0, "other events");
        // Which fault comes first can depend on the pieces.
        assert_eq!(whole.1.is_some(), pieces.1.is_some());
        return;
    }
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let Ok(doc) = Document::parse_xml(&strings, input) else { return };
    let mut original: Vec<OwnedEvent> = Vec::new();
    doc.write(&mut original).unwrap();
    let options = Options::builder()
        .coding(match flags & 1 {
            0 => Coding::BitPacked,
            _ => Coding::ByteAligned,
        })
        .strict(flags & 2 != 0)
        .preserve(match flags & 6 {
            4 => Preserve::PREFIXES,
            _ => Preserve::empty(),
        })
        .value_partition_capacity((flags & 8 != 0).then_some(3))
        .build()
        .unwrap();
    let mut w = StreamWriter::new(Vec::new()).unwrap();
    // Names and values of the document itself, more than are kept.
    let mut seed = Seed::new(input.len() % 32);
    for e in &original {
        match e {
            OwnedEvent::StartElement(n) => seed.name(n),
            OwnedEvent::Attribute(n, v) => {
                seed.value(n, v.as_value().as_str().unwrap_or(""))
            }
            _ => {}
        }
    }
    *w.seed_mut() = seed.clone();
    for f in &files()[..3] {
        w.grammar_by_digest(f).unwrap();
    }
    let mut cfg =
        DocumentConfig::new(options).grammar((flags >> 4 & 3).into());
    if flags & 64 != 0 {
        cfg = cfg.streamed();
    }
    // Every third name, each with some grammar.
    let mut embedded = cfg.clone();
    for (i, e) in original.iter().enumerate().take(100) {
        if let (OwnedEvent::StartElement(n), true) = (e, i % 3 != 0) {
            let n =
                OwnedName::new(n.as_name().uri(), n.as_name().local_name());
            embedded = embedded.embed(n, i as u32 % 4);
        }
    }
    let mut written = 0;
    // Each twice: the second uses the writer of the first again.
    let mut last = Vec::new();
    for (i, cfg) in
        [cfg.clone(), cfg, embedded.clone(), embedded].into_iter().enumerate()
    {
        let start = w.sink().len();
        w.start_document(cfg).unwrap();
        match doc.write(&mut w) {
            Ok(()) => written += 1,
            // Strict grammars have no place for most documents.
            Err(e) => {
                assert_eq!(e.kind(), ErrorKind::Unencodable, "{e}");
                if w.cancel_document().is_err() {
                    return;
                }
            }
        }
        let sent = w.sink()[start..].to_vec();
        assert!(i % 2 == 0 || sent == last, "used again, other octets");
        last = sent;
    }
    let (whole, error) = read::<4096>(w.sink(), usize::MAX, false, &seed);
    assert_eq!(error, None);
    assert!(read::<64>(w.sink(), size, false, &seed) == (whole.clone(), None));
    // White space between elements is dropped where a schema has no
    // text, and xsi: attributes change what values mean.
    if original.iter().any(|e| {
        matches!(e, OwnedEvent::Attribute(n, _)
            if n.as_name().uri().ends_with("XMLSchema-instance"))
    }) {
        return;
    }
    let texts = |e: Vec<OwnedEvent>| -> Vec<String> {
        essence(e)
            .into_iter()
            .filter(|s| {
                !(s.starts_with('"') && s.trim_matches('"').trim().is_empty())
            })
            .collect()
    };
    let want = texts(original);
    let mut docs = whole.split_inclusive(|e| *e == OwnedEvent::EndDocument);
    for _ in 0..written {
        let got = texts(docs.next().unwrap().to_vec());
        assert!(got == want, "{want:?}\nread as\n{got:?}");
    }
    assert!(docs.next().is_none());
});
