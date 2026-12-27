//! XML text to a tree, to schema-less EXI in each coding, and back: the
//! elements, attributes and text survive.
#![no_main]

#[path = "support/essence.rs"]
mod essence;

use essence::essence;
use exi::dom::Document;
use exi::grammar::GrammarSet;
use exi::strings::{GlobalConfig, GlobalStrings};
use exi::{Coding, ErrorKind, OwnedEvent, Options, Reader, ReaderConfig, Writer, WriterConfig};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((&flags, xml)) = data.split_first() else { return };
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let Ok(doc) = Document::parse_xml(&strings, xml) else { return };
    let set = GrammarSet::schemaless();
    let g = set.attach(&strings).unwrap();
    let coding = match flags % 4 {
        0 => Coding::ByteAligned,
        1 => Coding::BitPacked,
        2 => Coding::PreCompression,
        _ => Coding::Compression,
    };
    let opts = Options::builder().coding(coding).build().unwrap();
    let mut w = Writer::new(Vec::new(), WriterConfig::new(opts.clone(), &g)).unwrap();
    // An xsi:type whose prefix is not declared cannot be written as a
    // QName.
    match doc.write(&mut w) {
        Err(e) if e.kind() == ErrorKind::Unencodable => return,
        r => r.unwrap(),
    }
    let exi = w.into_sink();
    let mut r: Reader = Reader::new(ReaderConfig::new(&g).options(opts)).unwrap();
    let mut back: Vec<OwnedEvent> = Vec::new();
    r.decode_all(&exi, &mut back).unwrap();
    let mut original: Vec<OwnedEvent> = Vec::new();
    doc.write(&mut original).unwrap();
    assert!(essence(original) == essence(back), "content changed");
});
