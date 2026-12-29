// tests/cli_exi2.rs
//
// EXI 2 on the command line (preview)
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! `exi encode --exi2`, and `decode` and `info` of what it writes.
#![cfg(all(feature = "exi2", feature = "xml"))]

use std::io::Write;
use std::process::{Command, Stdio};

const EXIG: &str = "fixtures/exi2-stream/reading.exig";
const READING: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
     <reading xmlns=\"urn:s\" unit=\"C\"><temp>21</temp></reading>";

/// Standard output, or the message of a command that fails.
fn exi(args: &[&str], stdin: &[u8]) -> Result<Vec<u8>, String> {
    let mut c = Command::new(env!("CARGO_BIN_EXE_exi"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A command that fails may exit before reading its input.
    let _ = c.stdin.take().unwrap().write_all(stdin);
    let o = c.wait_with_output().unwrap();
    match o.status.success() {
        true => Ok(o.stdout),
        false => Err(String::from_utf8(o.stderr).unwrap()),
    }
}

fn text(args: &[&str], stdin: &[u8]) -> String {
    String::from_utf8(exi(args, stdin).unwrap()).unwrap()
}

#[test]
fn a_grammar_is_sent_or_named() {
    let encode = |more: &[&str]| {
        let args = [&["encode", "--exi2", "-s", EXIG], more].concat();
        exi(&args, READING.as_bytes()).unwrap()
    };
    let sent = encode(&[]);
    assert_eq!(text(&["decode"], &sent), READING);

    let named = encode(&["--by-digest"]);
    assert_eq!(named.len(), 47);
    assert_eq!(text(&["decode", "-s", EXIG], &named), READING);
    for command in ["decode", "info"] {
        let e = exi(&[command], &named).unwrap_err();
        assert!(e.contains("give the grammar with -s"), "{e}");
    }
}

#[test]
fn without_a_grammar() {
    let none = ["encode", "--exi2", "--no-schema", "-c", "bit"];
    let a = exi(&none, b"<a/>").unwrap();
    assert_eq!(a, [0x91, 0x12, 0x03, 0x40, 0x98, 0x40]);
    // XML 1.1, with a character that 1.0 does not have.
    let xml = "<?xml version=\"1.1\" encoding=\"UTF-8\"?><a>&#8;</a>";
    let exi = exi(&none, xml.as_bytes()).unwrap();
    assert_eq!(text(&["decode"], &exi), xml);
    assert!(text(&["info"], &exi).contains("grammar: 0\nxml: 1.1\n"));
}

#[test]
fn flags_that_do_not_fit() {
    let e = |args: &[&str]| exi(args, b"<a/>").unwrap_err();
    assert!(e(&["encode", "--exi2", "--bare"]).contains("--bare does not"));
    assert!(e(&["encode", "--exi2", "--by-digest"]).contains("needs a"));
    assert!(e(&["encode", "--by-digest"]).contains("need --exi2"));
    let both = ["encode", "--exi2", "--no-schema", "-s", EXIG];
    assert!(e(&both).contains("not both"));
    let none = ["encode", "--exi2", "--no-schema"];
    let stream = exi(&none, b"<a/>").unwrap();
    assert!(exi(&["decode"], &stream[..3]).unwrap_err().contains("Trunc"));
}

#[cfg(feature = "dom")]
mod learned {
    use super::*;

    const ORDERS: [&str; 2] = [
        "fixtures/input/infer/orders-1.xml",
        "fixtures/input/infer/orders-2.xml",
    ];

    #[test]
    fn documents_share_a_grammar() {
        let encode = |files: &[&str]| {
            exi(&[&["encode", "--exi2"], files].concat(), b"").unwrap()
        };
        let both = encode(&ORDERS);
        let apart = encode(&ORDERS[..1]).len() + encode(&ORDERS[1..]).len();
        assert!(both.len() < apart * 3 / 4, "{} {apart}", both.len());
        let info = text(&["info"], &both);
        assert_eq!(info.matches("grammar: 1\n").count(), 2, "{info}");
        assert_eq!(info.matches("strict: true").count(), 2, "{info}");
        let xml = text(&["decode"], &both);
        assert_eq!(xml.matches("<?xml").count(), 2);
        assert_eq!(xml.matches("</orders>").count(), 2);
    }

    /// What a strict stream has no place for.
    #[test]
    fn a_learned_grammar_takes_the_whole_document() {
        let xml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
             <a xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" \
             xsi:noNamespaceSchemaLocation=\"a.xsd\">\n  <!--one-->\n\
             \x20 <b>1.50</b>\n</a>";
        let all = ["encode", "--exi2", "-p", "all"];
        let stream = exi(&all, xml.as_bytes()).unwrap();
        assert_eq!(text(&["decode"], &stream), xml);

        let stream = exi(&["encode", "--exi2"], xml.as_bytes()).unwrap();
        assert!(text(&["info"], &stream).contains("strict: false"));
        assert!(text(&["decode"], &stream).contains("=\"a.xsd\""));
    }
}

#[cfg(not(feature = "dom"))]
#[test]
fn learning_needs_dom() {
    let e = exi(&["encode", "--exi2"], b"<a/>").unwrap_err();
    assert!(e.contains("`dom`") && e.contains("--no-schema"), "{e}");
}
