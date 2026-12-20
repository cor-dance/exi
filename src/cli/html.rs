// src/cli/html.rs
//
// HTML: encode --html, decode --html, xhtml and the XHTML5 profile
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

#[cfg(feature = "html5ever")]
use std::io::{Read, Write};

use exi::Options;
#[cfg(any(feature = "html", feature = "html5ever"))]
use exi::coding::IoSink;
use exi::grammar::GrammarSet;
#[cfg(feature = "html5ever")]
use exi::strings::{GlobalConfig, GlobalStrings};
#[cfg(feature = "html5ever")]
use exi::{Header, Preserve, SchemaId, Writer};

use crate::decode::Out;
#[allow(unused_imports)]
use crate::needs;
#[cfg(feature = "html5ever")]
use crate::schema::load_schema;
use crate::{Args, Res};

/// The XHTML5 profile version for this stream: the one its header
/// names, or 1 with `--xhtml5` for a bare header.
pub(crate) fn profile_version(
    named: Option<&str>,
    a: &Args,
) -> Res<Option<u32>> {
    #[cfg(feature = "xhtml5")]
    {
        if let Some(v) = named.and_then(exi::html::profile::version_of) {
            return Ok(Some(v));
        }
        Ok(a.xhtml5.then_some(exi::html::profile::LATEST))
    }
    #[cfg(not(feature = "xhtml5"))]
    {
        if a.xhtml5
            || named.is_some_and(|n| n.starts_with("urn:libexi:xhtml5:"))
        {
            return Err(needs("xhtml5", "the XHTML5 profile"));
        }
        Ok(None)
    }
}

#[cfg(feature = "xhtml5")]
pub(crate) fn profile_grammars(v: u32) -> Res<&'static GrammarSet> {
    Ok(exi::html::profile::grammars(v)
        .ok_or("no such XHTML5 profile version")?)
}

#[cfg(not(feature = "xhtml5"))]
pub(crate) fn profile_grammars(_: u32) -> Res<&'static GrammarSet> {
    Err(needs("xhtml5", "the XHTML5 profile"))
}

#[cfg(feature = "xhtml5")]
pub(crate) fn profile_options(v: u32) -> Res<Options> {
    Ok(exi::html::profile::options(v)?)
}

#[cfg(not(feature = "xhtml5"))]
pub(crate) fn profile_options(_: u32) -> Res<Options> {
    Err(needs("xhtml5", "the XHTML5 profile"))
}

#[cfg(feature = "html")]
pub(crate) fn html_writer(a: &Args) -> Res<Out> {
    Ok(Out::Html(exi::html::HtmlWriter::new(IoSink(a.output()?))))
}

#[cfg(not(feature = "html"))]
pub(crate) fn html_writer(_: &Args) -> Res<Out> {
    Err(needs("html", "HTML output"))
}

#[cfg(feature = "html5ever")]
pub(crate) fn read_text(a: &Args) -> Res<String> {
    let mut b = Vec::new();
    a.input()?.read_to_end(&mut b)?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}

#[cfg(feature = "html5ever")]
pub(crate) fn encode_html(a: &Args) -> Res<()> {
    let page = read_text(a)?;
    let header = if a.bare {
        Header::Bare { cookie: a.cookie }
    } else {
        Header::WithOptions { cookie: a.cookie }
    };
    let owned;
    let (set, opts): (&GrammarSet, Options) = match profile_version(None, a)? {
        Some(v) => {
            if a.preserve != Preserve::empty() || !a.schemas.is_empty() {
                return Err(
                    "--xhtml5 fixes the schema and options: leave out -s and --preserve".into(),
                );
            }
            (profile_grammars(v)?, a.recoded(profile_options(v)?)?)
        }
        None => {
            owned = if a.schemas.is_empty() {
                GrammarSet::schemaless()
            } else {
                load_schema(&a.schemas)?
            };
            let informed = !a.schemas.is_empty();
            let mut b = a.options(informed);
            if informed && !a.bare {
                b = b.schema_id(SchemaId::Id(owned.digest()?.into()));
            }
            (&owned, b.build()?)
        }
    };
    let strings = GlobalStrings::new(GlobalConfig::new())?;
    let g = set.attach(&strings)?;
    let mut w =
        Writer::new(IoSink(a.output()?), a.writer_config(opts, &g, header))?;
    let html_opts = exi::html::HtmlOptions::new()
        .keep_doctype(a.preserve.contains(Preserve::DTD));
    exi::html::encode_html(&page, &mut w, &html_opts)?;
    w.into_sink().0.flush()?;
    Ok(())
}

#[cfg(not(feature = "html5ever"))]
pub(crate) fn encode_html(_: &Args) -> Res<()> {
    Err(needs("html5ever", "reading HTML text"))
}

#[cfg(feature = "html5ever")]
pub(crate) fn xhtml(a: &Args) -> Res<()> {
    let page = read_text(a)?;
    let x = exi::html::html_to_xhtml(&page)?;
    let mut out = a.output()?;
    out.write_all(x.as_bytes())?;
    out.flush()?;
    Ok(())
}

#[cfg(not(feature = "html5ever"))]
pub(crate) fn xhtml(_: &Args) -> Res<()> {
    Err(needs("html5ever", "exi xhtml"))
}
