// src/cli/exi2.rs
//
// EXI 2 streams (preview): exi encode --exi2, decode and info
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

/// Whether the input is an EXI 2 stream: the first octet of the
/// preview.
pub(crate) fn starts(data: &[u8]) -> bool {
    data.first() == Some(&0x91)
}

#[cfg(not(feature = "exi2"))]
pub(crate) use off::{decode, encode, info};
#[cfg(feature = "exi2")]
pub(crate) use on::{decode, encode, info};

#[cfg(not(feature = "exi2"))]
mod off {
    use std::io::Read;

    use crate::{Args, Res, needs};

    pub(crate) fn encode(_: &Args) -> Res<()> {
        Err(needs("exi2", "--exi2"))
    }

    pub(crate) fn decode(_: &Args, _: Vec<u8>, _: Box<dyn Read>) -> Res<()> {
        Err(needs("exi2", "reading EXI 2"))
    }

    pub(crate) fn info(_: &Args, _: Vec<u8>, _: Box<dyn Read>) -> Res<()> {
        Err(needs("exi2", "reading EXI 2"))
    }
}

#[cfg(feature = "exi2")]
mod on {
    use std::io::{Read, Write};

    use exi::coding::IoSink;
    use exi::exi2::{
        DocumentConfig, GrammarFile, StreamConfig, StreamReader, StreamWriter,
    };
    use exi::grammar::GrammarSet;
    use exi::strings::{GlobalConfig, GlobalStrings};
    use exi::xml::{
        PrefixPolicy, XmlConfig, XmlReader, XmlWriter, XmlWriterConfig,
    };
    use exi::{ErrorKind, Event, EventSink, Preserve, Step};

    use crate::decode::OutSink;
    use crate::schema::{is_exig, load_schema};
    use crate::{Args, CHUNK, Res};

    /// Fails for flags that EXI 2 has no use for.
    fn refuse(flags: &[(bool, &str)]) -> Res<()> {
        match flags.iter().find(|(given, _)| *given) {
            Some((_, flag)) => {
                Err(format!("{flag} does not work with EXI 2").into())
            }
            None => Ok(()),
        }
    }

    /// The grammar the `-s` files give.
    fn given(a: &Args) -> Res<GrammarFile> {
        if let [f] = &a.schemas[..] {
            // As it is: the digest is that of the file.
            let octets = std::fs::read(f).map_err(|e| format!("{f}: {e}"))?;
            if is_exig(f, &octets) {
                return Ok(GrammarFile::new(&octets)
                    .map_err(|e| format!("{f}: {e}"))?);
            }
        }
        Ok(GrammarFile::new(&load_schema(&a.schemas)?.to_exig()?)?)
    }

    #[cfg(feature = "dom")]
    fn learned(a: &Args, docs: &[(&str, Vec<u8>)]) -> Res<GrammarFile> {
        let mut learn = crate::schema::learner(a);
        for (name, xml) in docs {
            learn.xml(xml).map_err(|e| format!("{name}: {e}"))?;
        }
        Ok(GrammarFile::new(&learn.grammars()?.to_exig()?)?)
    }

    #[cfg(not(feature = "dom"))]
    fn learned(_: &Args, _: &[(&str, Vec<u8>)]) -> Res<GrammarFile> {
        Err(crate::needs(
            "dom",
            "learning a grammar (or give -s or --no-schema)",
        ))
    }

    pub(crate) fn encode(a: &Args) -> Res<()> {
        refuse(&[
            (a.bare, "--bare"),
            (a.cookie, "--cookie"),
            (a.canonical, "--canonical"),
            (a.utc_time, "--utc-time"),
            (a.level.is_some(), "--level"),
            (a.html, "--html"),
            (a.xhtml5, "--xhtml5"),
            (a.json, "--json"),
        ])?;
        let schema = !a.schemas.is_empty();
        if a.no_schema && schema {
            return Err("give --schema or --no-schema, not both".into());
        }
        if a.by_digest && !schema {
            return Err("--by-digest needs a --schema".into());
        }
        let mut docs = Vec::new();
        let stdin = ["-".to_owned()];
        let files = if a.files.is_empty() { &stdin } else { &a.files[..] };
        for f in files {
            let mut xml = Vec::new();
            if f == "-" {
                std::io::stdin().lock().read_to_end(&mut xml)?;
            } else {
                xml = std::fs::read(f).map_err(|e| format!("{f}: {e}"))?;
            }
            docs.push((f.as_str(), xml));
        }
        let file = match (schema, a.no_schema) {
            (true, _) => Some(given(a)?),
            (_, true) => None,
            _ => Some(learned(a, &docs)?),
        };
        // Made last, so that an error leaves no empty file.
        let mut w = StreamWriter::new(Vec::new())?;
        let number = match &file {
            Some(f) if a.by_digest => w.grammar_by_digest(f)?,
            Some(f) => w.grammar(f)?,
            None => 0,
        };
        // A grammar that was learned is not one that was asked for:
        // what a strict stream cannot have makes the stream not strict.
        let learned = file.is_some() && !schema;
        let strict = !learned || Preserve::LEXICAL_VALUES.contains(a.preserve);
        let config = |strict: bool| -> Res<DocumentConfig> {
            let mut options = a.options(file.is_some());
            if !strict {
                options = options.strict(false);
            }
            Ok(DocumentConfig::new(options.build()?).grammar(number))
        };
        for (name, xml) in &docs {
            let r = match document(a, &mut w, xml, config(strict)?) {
                Err(e) if learned && e.kind() == ErrorKind::Unencodable => {
                    w.cancel_document()?;
                    document(a, &mut w, xml, config(false)?)
                }
                r => r,
            };
            r.map_err(|e| format!("{name}: {e}"))?;
        }
        let mut out = a.output()?;
        out.write_all(w.sink())?;
        Ok(out.flush()?)
    }

    fn document(
        a: &Args,
        w: &mut StreamWriter<Vec<u8>>,
        xml: &[u8],
        cfg: DocumentConfig,
    ) -> exi::Result<()> {
        let xml_cfg = XmlConfig::new()
            .report_comments(a.preserve.contains(Preserve::COMMENTS))
            .report_pis(a.preserve.contains(Preserve::PIS))
            .report_doctype(a.preserve.contains(Preserve::DTD));
        let strings = GlobalStrings::new(GlobalConfig::new())?;
        let set = GrammarSet::schemaless();
        let g = set.attach(&strings)?;
        let mut x: XmlReader = XmlReader::from_slice(xml_cfg, &g, xml);
        // The version is known with the event after `StartDocument`.
        x.next()?;
        let first = match x.next()? {
            Step::Event(e, _) => Some(e.to_owned()),
            _ => None,
        };
        w.start_document(cfg.xml_1_1(x.is_xml_1_1()))?;
        if let Some(e) = first {
            w.event(&e.as_event())?;
        }
        exi::transcode(&mut x, w)?;
        Ok(())
    }

    /// Calls `each` with the events of a stream that starts with
    /// `data`, and with the reader when a document starts.
    fn read(
        a: &Args,
        mut data: Vec<u8>,
        mut input: Box<dyn Read>,
        mut each: impl FnMut(Option<&StreamReader>, &Event<'_>) -> Res<()>,
    ) -> Res<()> {
        let mut cfg = StreamConfig::new();
        if !a.schemas.is_empty() {
            cfg = cfg.known(given(a)?);
        }
        let mut r: StreamReader = StreamReader::new(cfg)?;
        let mut at = 0;
        loop {
            at += r.feed(&data[at..]);
            let starts = match r.next() {
                Ok(Step::Event(Event::StartDocument, _)) => true,
                Ok(Step::Event(e, _)) => {
                    each(None, &e)?;
                    false
                }
                Ok(Step::End) => return Ok(()),
                Ok(Step::NeedInput) => {
                    if at == data.len() {
                        data.resize(CHUNK, 0);
                        let n = input.read(&mut data)?;
                        data.truncate(n);
                        at = 0;
                        if n == 0 {
                            r.end_input();
                        }
                    }
                    false
                }
                Err(e) => {
                    let hint = match e.kind() {
                        ErrorKind::Schema => "; give the grammar with -s",
                        _ => "",
                    };
                    return Err(
                        format!("{e}{hint} (at {:?})", r.position()).into()
                    );
                }
            };
            if starts {
                each(Some(&r), &Event::StartDocument)?;
            }
        }
    }

    pub(crate) fn decode(
        a: &Args,
        data: Vec<u8>,
        input: Box<dyn Read>,
    ) -> Res<()> {
        refuse(&[
            (a.html, "--html"),
            (a.xhtml5, "--xhtml5"),
            (a.json, "--json"),
        ])?;
        let mut out = Some(IoSink(a.output()?));
        let mut writer: Option<XmlWriter<OutSink>> = None;
        read(a, data, input, |r, e| {
            if let Some(r) = r {
                let sink = match writer.take() {
                    Some(w) => {
                        let mut sink = w.into_sink();
                        sink.0.write_all(b"\n")?;
                        sink
                    }
                    None => out.take().expect("the first document"),
                };
                let has =
                    |p| r.options().is_some_and(|o| o.preserve().contains(p));
                let policy = if has(Preserve::PREFIXES) {
                    PrefixPolicy::FromEvents
                } else {
                    PrefixPolicy::Generate
                };
                let cfg = XmlWriterConfig::new()
                    .declaration(true)
                    .prefixes(policy)
                    .fragment(r.options().is_some_and(|o| o.fragment()))
                    .xml_1_1(r.is_xml_1_1());
                writer = Some(XmlWriter::new(sink, cfg));
            }
            Ok(writer.as_mut().expect("a document").event(e)?)
        })?;
        if let Some(mut sink) = writer.map(XmlWriter::into_sink).or(out) {
            sink.0.flush()?;
        }
        Ok(())
    }

    pub(crate) fn info(
        a: &Args,
        data: Vec<u8>,
        input: Box<dyn Read>,
    ) -> Res<()> {
        println!("version: EXI 2 (preview)");
        let mut n = 0;
        read(a, data, input, |r, _| {
            if let Some((r, o)) = r.and_then(|r| Some((r, r.options()?))) {
                n += 1;
                println!("document: {n}");
                println!("grammar: {}", r.grammar().unwrap_or(0));
                println!(
                    "xml: {}",
                    if r.is_xml_1_1() { "1.1" } else { "1.0" }
                );
                crate::info::options(o);
            }
            Ok(())
        })
    }
}
