// src/cli/decode.rs
//
// exi decode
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
use exi::header::parse_header;
use exi::strings::{GlobalConfig, GlobalStrings};
use exi::xml::{PrefixPolicy, XmlWriter, XmlWriterConfig};
use exi::{Limits, Options, Preserve, Reader, ReaderConfig, SchemaId, Status};

use crate::html::{
    html_writer, profile_grammars, profile_options, profile_version,
};
use crate::schema::load_schema;
use crate::{Args, CHUNK, Res};

/// The options to assume for a header without them: the encode options
/// given.
pub(crate) fn assumed(a: &Args, informed: bool) -> Res<Options> {
    Ok(a.options(informed).build()?)
}

pub(crate) fn decode(a: &Args) -> Res<()> {
    let mut input = a.input()?;
    // Read until the header is complete: the schema it names decides
    // the grammars.
    let mut data = Vec::new();
    let mut buf = vec![0u8; CHUNK];
    let header = loop {
        let n = input.read(&mut buf)?;
        data.extend_from_slice(&buf[..n]);
        if crate::exi2::starts(&data) {
            return crate::exi2::decode(a, data, input);
        }
        match parse_header(&data, &Limits::new())? {
            Some(h) => break h,
            None if n == 0 => {
                return Err("the input ends inside the EXI header".into());
            }
            None => {}
        }
    };
    let named = match header.options.as_ref().map(|o| o.schema_id()) {
        Some(SchemaId::Id(id)) => Some(id.to_string()),
        _ => None,
    };
    if header.options.is_some() {
        let ignored = a.header_flags();
        if !ignored.is_empty() {
            eprintln!(
                "exi: the stream's header has its options; ignoring {}",
                ignored.join(", ")
            );
        }
    }
    if a.json || named.as_deref() == Some("exi4json") {
        input.read_to_end(&mut data)?;
        return decode_json(a, &data, header.options.is_some());
    }
    let profile = profile_version(named.as_deref(), a)?;
    let owned;
    let set: &GrammarSet = match profile {
        Some(v) => profile_grammars(v)?,
        None => {
            owned = decode_grammars(&header, a)?;
            &owned
        }
    };
    let strings = GlobalStrings::new(GlobalConfig::new())?;
    let g = set.attach(&strings)?;
    let mut cfg = ReaderConfig::new(&g);
    let mut fragment = header.options.as_ref().is_some_and(|o| o.fragment());
    if header.options.is_none() {
        let opts = match profile {
            Some(v) => a.recoded(profile_options(v)?)?,
            None => assumed(a, !a.schemas.is_empty())?,
        };
        fragment = opts.fragment();
        cfg = cfg.options(opts);
    }
    let mut r: Reader = Reader::new(cfg)?;
    let html = a.html;
    let mut w = if html {
        html_writer(a)?
    } else {
        // With prefixes in the stream, write the document's own
        // declarations and prefixes.
        let kept = header
            .options
            .as_ref()
            .map_or(a.preserve, |o| o.preserve())
            .contains(Preserve::PREFIXES);
        let policy = if kept {
            PrefixPolicy::FromEvents
        } else {
            PrefixPolicy::Generate
        };
        Out::Xml(XmlWriter::new(
            IoSink(a.output()?),
            XmlWriterConfig::new()
                .declaration(true)
                .prefixes(policy)
                .fragment(fragment),
        ))
    };
    let mut at = 0;
    let mut ended = false;
    loop {
        at += r.feed(&data[at..]);
        if at == data.len() && !ended {
            let n = input.read(&mut buf)?;
            if n == 0 {
                r.end_input();
                ended = true;
            } else {
                data.clear();
                data.extend_from_slice(&buf[..n]);
                at = 0;
            }
        }
        if r.drain(&mut w)
            .map_err(|e| format!("{e} (at {:?})", r.position()))?
            == Status::End
        {
            break;
        }
    }
    w.finish()
}

pub(crate) type OutSink = IoSink<Box<dyn Write>>;

#[cfg(feature = "json")]
fn decode_json(a: &Args, exi: &[u8], has_options: bool) -> Res<()> {
    let opts = match has_options {
        true => None,
        false => Some(crate::encode::json_options(a)?),
    };
    let text = exi::json::from_exi_with(exi, opts)?;
    let mut out = a.output()?;
    out.write_all(text.as_bytes())?;
    Ok(out.flush()?)
}

#[cfg(not(feature = "json"))]
fn decode_json(_: &Args, _: &[u8], _: bool) -> Res<()> {
    Err(crate::needs("json", "--json"))
}

/// Where decoded events go: XML text, or HTML text.
pub(crate) enum Out {
    Xml(XmlWriter<OutSink>),
    #[cfg(feature = "html")]
    Html(exi::html::HtmlWriter<OutSink>),
}

impl exi::EventSink for Out {
    fn event(&mut self, e: &exi::Event<'_>) -> exi::Result<()> {
        match self {
            Out::Xml(w) => w.event(e),
            #[cfg(feature = "html")]
            Out::Html(w) => w.event(e),
        }
    }
}

impl Out {
    fn finish(self) -> Res<()> {
        match self {
            Out::Xml(w) => w.into_sink().0.flush()?,
            #[cfg(feature = "html")]
            Out::Html(w) => w.into_sink().0.flush()?,
        }
        Ok(())
    }
}

/// The grammars a stream's header and the `-s` files give.
pub(crate) fn decode_grammars(
    header: &exi::header::ParsedHeader,
    a: &Args,
) -> Res<GrammarSet> {
    Ok(
        match (header.options.as_ref().map(|o| o.schema_id()), a.schemas.is_empty()) {
        (Some(SchemaId::Id(id)), true) => return Err(format!("the stream needs the schema `{id}`: give it with -s").into()),
        (Some(SchemaId::Id(id)), false) => {
            let set = load_schema(&a.schemas)?;
            let d = set.digest()?;
            if id.starts_with("sha256:") && **id != *d {
                return Err(format!("the stream names the schema `{id}`, but the schema given is `{d}`").into());
            }
            set
        }
        (Some(SchemaId::BuiltinTypes), true) => GrammarSet::builtin_types()?,
        (Some(SchemaId::BuiltinTypes), false) => return Err("the stream uses only the built-in types (schemaId is empty), but a schema was given".into()),
        (_, true) => GrammarSet::schemaless(),
        (Some(o), false) => return Err(format!("the stream is schema-less (schemaId {o:?}), but a schema was given").into()),
        (None, false) => load_schema(&a.schemas)?,
    },
    )
}
