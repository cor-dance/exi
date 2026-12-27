//! JSON text and EXI for JSON streams: any input converts or fails
//! cleanly, and what converts keeps its content through another round.
#![no_main]

use exi::json::{SCHEMA_ID, from_exi, from_exi_with, to_exi_with};
use exi::{Coding, ErrorKind, Header, Options, SchemaId};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((&flags, input)) = data.split_first() else { return };
    let coding = match flags % 4 {
        0 => Coding::ByteAligned,
        1 => Coding::BitPacked,
        2 => Coding::PreCompression,
        _ => Coding::Compression,
    };
    let options = Options::builder()
        .coding(coding)
        .strict(true)
        .schema_id(SchemaId::Id(SCHEMA_ID.into()))
        .build()
        .unwrap();
    let round = |json: &str| {
        let header = Header::Bare { cookie: false };
        let exi = to_exi_with(json, options.clone(), header)?;
        // What was written always reads back.
        Ok::<_, exi::Error>(
            from_exi_with(&exi, Some(options.clone())).unwrap(),
        )
    };
    let text = if flags & 4 == 0 {
        let Ok(json) = std::str::from_utf8(input) else { return };
        let Ok(text) = round(json) else { return };
        text
    } else {
        let read = if flags & 8 == 0 {
            from_exi_with(input, Some(options.clone()))
        } else {
            from_exi(input)
        };
        let Ok(text) = read else { return };
        // A stream can hold other forms of a number, such as `5.0`, and
        // a 135th digit.
        match round(&text) {
            Err(e) if e.kind() == ErrorKind::Limit => return,
            text => text.unwrap(),
        }
    };
    assert_eq!(round(&text).unwrap(), text, "content changed");
});
