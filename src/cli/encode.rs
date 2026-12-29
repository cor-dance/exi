// src/cli/encode.rs
//
// exi encode
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use std::io::{Read, Write};

use exi::coding::IoSink;
use exi::grammar::GrammarSet;
use exi::strings::{GlobalConfig, GlobalStrings};
use exi::xml::{XmlConfig, XmlReader};
use exi::{Preserve, SchemaId, Status, Writer};

use crate::html::encode_html;
use crate::schema::load_schema;
use crate::{Args, CHUNK, Res};

pub(crate) fn encode(a: &Args) -> Res<()> {
    if a.exi2 {
        return crate::exi2::encode(a);
    }
    if a.by_digest || a.no_schema {
        return Err("--by-digest and --no-schema need --exi2".into());
    }
    if a.html || a.xhtml5 {
        return encode_html(a);
    }
    if a.json {
        return encode_json(a);
    }
    let set = if a.schemas.is_empty() {
        GrammarSet::schemaless()
    } else {
        load_schema(&a.schemas)?
    };
    let informed = !a.schemas.is_empty();
    let mut b = a.options(informed);
    if informed && !a.bare {
        b = b.schema_id(SchemaId::Id(set.digest()?.into()));
    }
    let opts = b.build()?;
    let strings = GlobalStrings::new(GlobalConfig::new())?;
    let g = set.attach(&strings)?;
    let cfg = XmlConfig::new()
        .report_comments(a.preserve.contains(Preserve::COMMENTS))
        .report_pis(a.preserve.contains(Preserve::PIS))
        .report_doctype(a.preserve.contains(Preserve::DTD));
    let mut x: XmlReader = XmlReader::new(cfg, &g);
    let mut w = Writer::new(IoSink(a.output()?), a.writer_config(opts, &g))?;
    let mut input = a.input()?;
    let mut buf = vec![0u8; CHUNK];
    let (mut at, mut len) = (0, 0);
    loop {
        if at == len {
            len = input.read(&mut buf)?;
            at = 0;
            if len == 0 {
                x.end_input();
            }
        }
        at += x.feed(&buf[at..len]);
        if exi::transcode(&mut x, &mut w)
            .map_err(|e| format!("{e} (at {:?})", x.position()))?
            == Status::End
        {
            break;
        }
    }
    w.into_sink().0.flush()?;
    Ok(())
}

/// The options EXI for JSON fixes, with the flags' coding.
#[cfg(feature = "json")]
pub(crate) fn json_options(a: &Args) -> Res<exi::Options> {
    let id = SchemaId::Id(exi::json::SCHEMA_ID.into());
    Ok(a.options(true).strict(true).schema_id(id).build()?)
}

#[cfg(feature = "json")]
fn encode_json(a: &Args) -> Res<()> {
    let mut text = String::new();
    a.input()?.read_to_string(&mut text)?;
    let opts = json_options(a)?;
    let strings = GlobalStrings::new(GlobalConfig::new())?;
    let set = exi::json::grammars();
    let g = set.attach(&strings)?;
    let mut w = Writer::new(IoSink(a.output()?), a.writer_config(opts, &g))?;
    exi::json::encode_json(&text, &mut w)?;
    w.into_sink().0.flush()?;
    Ok(())
}

#[cfg(not(feature = "json"))]
fn encode_json(_a: &Args) -> Res<()> {
    Err(crate::needs("json", "--json"))
}
