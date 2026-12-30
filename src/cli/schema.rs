// src/cli/schema.rs
//
// Schemas: exi compile, learn, exig and digest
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
use exi::xml::{XmlWriter, XmlWriterConfig};
use exi::{Reader, ReaderConfig};

#[allow(unused_imports)]
use crate::needs;
use crate::{Args, Res};

/// Whether a file is `.exig`, by its name or first octets.
pub(crate) fn is_exig(f: &str, b: &[u8]) -> bool {
    f.ends_with(".exig")
        || b.starts_with(b"$EXI")
        || b.first().is_some_and(|x| x & 0xC0 == 0x80)
}

/// Grammars from `-s` files: one `.exig`, or `.xsd` files with the
/// first as the main one.
pub(crate) fn load_schema(files: &[String]) -> Res<GrammarSet> {
    let read = |f: &String| std::fs::read(f).map_err(|e| format!("{f}: {e}"));
    let docs: Vec<(&String, Vec<u8>)> =
        files.iter().map(|f| Ok((f, read(f)?))).collect::<Res<_>>()?;
    match docs.as_slice() {
        [] => Err("no schema given".into()),
        [(f, b)] if is_exig(f, b) => {
            Ok(GrammarSet::from_exig(b).map_err(|e| format!("{f}: {e}"))?)
        }
        _ if docs.iter().any(|(f, b)| is_exig(f, b)) => {
            Err("give one .exig file, or .xsd files, not both".into())
        }
        _ => compile_xsd(&docs),
    }
}

#[cfg(feature = "xsd")]
pub(crate) fn compile_xsd(docs: &[(&String, Vec<u8>)]) -> Res<GrammarSet> {
    let mut c = exi::xsd::XsdCompiler::new();
    for (f, b) in docs {
        c = c.document(f, b);
    }
    Ok(c.compile(docs[0].0).map_err(|e| format!("{}: {e}", docs[0].0))?)
}

#[cfg(not(feature = "xsd"))]
pub(crate) fn compile_xsd(_: &[(&String, Vec<u8>)]) -> Res<GrammarSet> {
    Err(needs("xsd", "reading .xsd files"))
}

#[cfg(feature = "xsd")]
pub(crate) fn compile(a: &Args) -> Res<()> {
    if a.files.is_empty() {
        return Err("give the .xsd files to compile".into());
    }
    let out =
        a.out.as_deref().ok_or("give the output file with -o OUT.exig")?;
    let docs: Vec<(&String, Vec<u8>)> = a
        .files
        .iter()
        .map(|f| Ok((f, std::fs::read(f).map_err(|e| format!("{f}: {e}"))?)))
        .collect::<Res<_>>()?;
    let set = compile_xsd(&docs)?;
    write_exig(&set, out)
}

#[cfg(not(feature = "xsd"))]
pub(crate) fn compile(_: &Args) -> Res<()> {
    Err(needs("xsd", "exi compile"))
}

/// Writes `set` as `.exig` (`-` for standard output) and reports its
/// digest.
#[allow(dead_code)]
pub(crate) fn write_exig(set: &GrammarSet, out: &str) -> Res<()> {
    let bytes = set.to_exig()?;
    if out == "-" {
        std::io::stdout().lock().write_all(&bytes)?;
    } else {
        std::fs::write(out, &bytes).map_err(|e| format!("{out}: {e}"))?;
    }
    eprintln!("{out}: {} octets, {}", bytes.len(), set.digest()?);
    Ok(())
}

/// A learner with the fit the flags ask for.
#[cfg(feature = "dom")]
pub(crate) fn learner(a: &Args) -> exi::dom::learn::Learner {
    use exi::dom::learn::{Fit, Learner};
    let learn =
        Learner::new().fit(if a.exact { Fit::Exact } else { Fit::General });
    match a.max_enum {
        Some(n) => learn.max_enumeration(n),
        None => learn,
    }
}

#[cfg(feature = "dom")]
pub(crate) fn learn(a: &Args) -> Res<()> {
    use std::path::Path;
    if a.files.is_empty() {
        return Err("give one or more example documents".into());
    }
    let mut learn = learner(a);
    for f in &a.files {
        let mut b = Vec::new();
        if f == "-" {
            std::io::stdin().lock().read_to_end(&mut b)?;
        } else {
            b = std::fs::read(f).map_err(|e| format!("{f}: {e}"))?;
        }
        learn.xml(&b).map_err(|e| format!("{f}: {e}"))?;
    }
    let docs = learn.schemas();
    if let Some(dir) = &a.dir {
        std::fs::create_dir_all(dir)?;
        for d in &docs {
            let p = Path::new(dir).join(&d.location);
            std::fs::write(&p, &d.text)
                .map_err(|e| format!("{}: {e}", p.display()))?;
            eprintln!("{}: namespace `{}`", p.display(), d.namespace);
        }
    }
    if let Some(out) = &a.out {
        write_exig(&learn.grammars()?, out)?;
    }
    if a.dir.is_none() && a.out.is_none() {
        // Standard output: the one schema document; more need a
        // directory.
        match docs.as_slice() {
            [d] => print!("{}", d.text),
            _ => return Err(format!("the examples use {} namespaces, one schema document each: give a directory with -d", docs.len()).into()),
        }
    }
    Ok(())
}

#[cfg(not(feature = "dom"))]
pub(crate) fn learn(_: &Args) -> Res<()> {
    Err(needs("dom", "exi learn"))
}

pub(crate) fn exig_xml(a: &Args) -> Res<()> {
    let mut file = Vec::new();
    a.input()?.read_to_end(&mut file)?;
    let set = exi::grammar::exig::grammars_of(&file)?;
    let strings = GlobalStrings::new(GlobalConfig::new())?;
    let g = set.attach(&strings)?;
    let mut r: Reader = Reader::new(ReaderConfig::new(&g))?;
    let mut w = XmlWriter::new(
        IoSink(a.output()?),
        XmlWriterConfig::new().declaration(true),
    );
    r.decode_all(&file, &mut w)?;
    w.into_sink().0.flush()?;
    Ok(())
}

pub(crate) fn digest(a: &Args) -> Res<()> {
    if a.files.is_empty() {
        return Err("give an .exig file, or .xsd files".into());
    }
    println!("{}", load_schema(&a.files)?.digest()?);
    Ok(())
}
