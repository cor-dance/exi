// src/cli/info.rs
//
// exi info and exi features
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use std::io::Read;

use exi::header::parse_header;
use exi::{Coding, Limits, Preserve, SchemaId};

use crate::{Args, Res};

pub(crate) fn info(a: &Args) -> Res<()> {
    let mut data = Vec::new();
    a.input()?.take(1 << 16).read_to_end(&mut data)?;
    let h = parse_header(&data, &Limits::new())?
        .ok_or("the input ends inside the EXI header")?;
    println!("cookie: {}", if h.cookie { "yes" } else { "no" });
    println!("header: {} bits", h.body_offset_bits);
    match &h.options {
        None => println!("options: not in the stream (agreed out of band)"),
        Some(o) => {
            println!("coding: {:?}", o.coding());
            println!("strict: {}", o.strict());
            println!("fragment: {}", o.fragment());
            println!("self-contained: {}", o.self_contained());
            let p = o.preserve();
            let names: Vec<&str> = [
                (Preserve::COMMENTS, "comments"),
                (Preserve::PIS, "pis"),
                (Preserve::DTD, "dtd"),
                (Preserve::PREFIXES, "prefixes"),
                (Preserve::LEXICAL_VALUES, "lexical"),
            ]
            .iter()
            .filter(|(f, _)| p.contains(*f))
            .map(|(_, n)| *n)
            .collect();
            println!(
                "preserve: {}",
                if names.is_empty() { "none".into() } else { names.join(",") }
            );
            match o.schema_id() {
                SchemaId::Absent => println!("schema: not named"),
                SchemaId::Nil => println!("schema: none (schema-less)"),
                SchemaId::BuiltinTypes => {
                    println!("schema: built-in types only")
                }
                SchemaId::Id(id) => println!("schema: {id}"),
            }
            if matches!(
                o.coding(),
                Coding::Compression | Coding::PreCompression
            ) {
                println!("block size: {}", o.block_size());
            }
            if let Some(n) = o.value_max_length() {
                println!("value max length: {n}");
            }
            if let Some(n) = o.value_partition_capacity() {
                println!("value partition capacity: {n}");
            }
        }
    }
    Ok(())
}

pub(crate) fn features() {
    let f = [
        ("std", cfg!(feature = "std"), "standard library: files, IoSink"),
        (
            "xml",
            cfg!(feature = "xml"),
            "XML text reader and writer: encode, decode",
        ),
        ("xsd", cfg!(feature = "xsd"), "XSD compiler: compile, -s FILE.xsd"),
        (
            "bit-packed",
            cfg!(feature = "bit-packed"),
            "bit-packed bodies: --coding bit",
        ),
        (
            "compression",
            cfg!(feature = "compression"),
            "pre-compression and DEFLATE: --coding pre, --coding compression",
        ),
        (
            "dom",
            cfg!(feature = "dom"),
            "layer 2, the document tree (libxml2's tree API); learn",
        ),
        ("html", cfg!(feature = "html"), "HTML out: decode --html"),
        (
            "html5ever",
            cfg!(feature = "html5ever"),
            "HTML in: encode --html, xhtml",
        ),
        (
            "xhtml5",
            cfg!(feature = "xhtml5"),
            "the XHTML5 profile: --xhtml5, xhtml5 report|suggest",
        ),
        (
            "json",
            cfg!(feature = "json"),
            "EXI for JSON (EXI4JSON): --json",
        ),
        ("exi2", cfg!(feature = "exi2"), "EXI 2 streams (preview, library)"),
        ("capi", cfg!(feature = "capi"), "the C ABI (libexi.so)"),
    ];
    for (name, on, what) in f {
        println!("{} {name:11} {what}", if on { "+" } else { "-" });
    }
    let codings = [
        ("byte-aligned", true),
        ("bit-packed", cfg!(feature = "bit-packed")),
        ("pre-compression", cfg!(feature = "compression")),
        ("compression", cfg!(feature = "compression")),
    ];
    let built: Vec<&str> =
        codings.iter().filter(|c| c.1).map(|c| c.0).collect();
    println!("codings: {}", built.join(", "));
}
