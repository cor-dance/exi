//! The EXI Profile: XML text to a stream within the profile's limits
//! and back keeps its content, a reader that knows nothing of the
//! profile reads the same, and arbitrary streams end cleanly.
#![no_main]

#[path = "support/essence.rs"]
mod essence;

use essence::essence;
use exi::dom::Document;
use exi::grammar::GrammarSet;
use exi::strings::{GlobalConfig, GlobalStrings};
use exi::{
    Coding, ErrorKind, ExiProfile, Header, Options, OwnedEvent, Reader,
    ReaderConfig, SchemaId, Step, Writer, WriterConfig,
};
use libfuzzer_sys::fuzz_target;

const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";

fuzz_target!(|data: &[u8]| {
    let [flags, limits, input @ ..] = data else { return };
    // 0 to 14, or no limit.
    let limit = |n: u8| (n != 15).then_some(n as u32);
    // Limits on grammars need a schema-informed stream.
    let informed = flags & 1 == 0;
    let profile = ExiProfile {
        local_value_partitions: flags & 2 != 0,
        max_builtin_grammars: limit(limits % 16).filter(|_| informed),
        max_builtin_productions: limit(limits / 16).filter(|_| informed),
    };
    let coding = match flags / 4 % 4 {
        0 => Coding::ByteAligned,
        1 => Coding::BitPacked,
        2 => Coding::PreCompression,
        _ => Coding::Compression,
    };
    let options = |profile: Option<ExiProfile>| {
        let mut b = Options::builder().coding(coding);
        if informed {
            b = b.schema_id(SchemaId::BuiltinTypes);
        }
        if let Some(p) = profile {
            b = b.profile(p);
        }
        b.build().unwrap()
    };
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let set = match informed {
        true => GrammarSet::builtin_types().unwrap(),
        false => GrammarSet::schemaless(),
    };
    let g = set.attach(&strings).unwrap();
    let reader =
        |o| Reader::<4096>::new(ReaderConfig::new(&g).options(o)).unwrap();

    if flags & 16 != 0 {
        // A stream: one event at a time and all at once agree.
        let mut all: Vec<OwnedEvent> = Vec::new();
        let end = reader(options(Some(profile))).decode_all(input, &mut all);
        let mut r = reader(options(Some(profile)));
        let mut rest = input;
        let mut pulled = Vec::new();
        let error = loop {
            rest = &rest[r.feed(rest)..];
            if rest.is_empty() {
                r.end_input();
            }
            match r.next() {
                Ok(Step::Event(e, _)) => pulled.push(e.to_owned()),
                Ok(Step::NeedInput) if rest.is_empty() => {
                    break Some(ErrorKind::Truncated);
                }
                Ok(Step::NeedInput) => {}
                Ok(Step::End) => break None,
                Err(e) => break Some(e.kind()),
            }
        };
        assert_eq!(end.err().map(|e| e.kind()), error, "other ends");
        // After an error `decode_all` may have stopped earlier.
        let n = if error.is_none() { usize::MAX } else { all.len() };
        assert!(all.iter().take(n).eq(pulled.iter().take(n)), "other events");
        return;
    }

    let Ok(doc) = Document::parse_xml(&strings, input) else { return };
    let config = WriterConfig::new(options(Some(profile)), &g)
        .header(Header::Bare { cookie: false });
    let mut w = Writer::new(Vec::new(), config).unwrap();
    match doc.write(&mut w) {
        // An xsi:type without a declared prefix.
        Err(e) if e.kind() == ErrorKind::Unencodable => return,
        r => r.unwrap(),
    }
    let exi = w.into_sink();
    let read = |o| {
        let mut out: Vec<OwnedEvent> = Vec::new();
        reader(o).decode_all(&exi, &mut out).unwrap();
        out
    };
    let back = read(options(Some(profile)));
    assert!(back == read(options(None)), "an EXI 1.0 reader disagrees");

    let mut original: Vec<OwnedEvent> = Vec::new();
    doc.write(&mut original).unwrap();
    // xsi:type changes the form of values, so only documents without
    // xsi: attributes compare. The writer adds xsi:type where it may
    // not learn another grammar.
    let xsi = |e: &OwnedEvent| matches!(e, OwnedEvent::Attribute(n, _) if n.as_name().uri() == XSI);
    if !original.iter().any(xsi) {
        let back = back.into_iter().filter(|e| !xsi(e)).collect();
        assert!(essence(original) == essence(back), "content changed");
    }
});
