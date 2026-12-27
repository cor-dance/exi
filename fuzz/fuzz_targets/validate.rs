//! Validation: events and trees give the same answer, and a strict
//! stream can hold what is valid.
#![no_main]

use std::sync::OnceLock;

use exi::dom::{Document, XmlParseOptions};
use exi::grammar::GrammarSet;
use exi::strings::{GlobalConfig, GlobalStrings};
use exi::validate::{ValidationMode, Validator};
use exi::{Options, Writer, WriterConfig};
use libfuzzer_sys::fuzz_target;

/// One of each thing the validator treats apart.
const SCHEMA: &[u8] = include_bytes!("support/validate.xsd");

fuzz_target!(|data: &[u8]| {
    static SET: OnceLock<GrammarSet> = OnceLock::new();
    let set = SET.get_or_init(|| GrammarSet::from_xsd(SCHEMA).unwrap());
    let Some((&flags, xml)) = data.split_first() else { return };
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    // A comment or PI would cut a typed value in two, which a strict
    // stream refuses.
    let opts = XmlParseOptions::new().comments(false).pis(false);
    let Ok(doc) = Document::parse_xml_opts(&strings, xml, &opts) else {
        return;
    };
    let g = set.attach(&strings).unwrap();
    let mode = match flags % 2 {
        0 => ValidationMode::Strict,
        _ => ValidationMode::Lax,
    };
    let tree = doc.validate(&g, mode).is_ok();
    let mut v = Validator::new(&g, mode).unwrap();
    let events = doc.write(&mut v).is_ok();
    assert_eq!(tree, events, "tree and events disagree");
    if !tree || mode != ValidationMode::Strict {
        return;
    }
    let options = Options::builder().strict(true).build().unwrap();
    let mut w =
        Writer::new(Vec::new(), WriterConfig::new(options, &g)).unwrap();
    doc.write(&mut w).expect("valid, and a strict stream refuses it");
});
