// src/grammar/exig/rust.rs
//
// Rust source for grammars
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Writes a model as Rust source that builds it.

use super::*;

/// Rust for the grammars of `m`: an expression of type
/// `Result<GrammarSet>` over `static` tables, whose parts are in
/// [`fixed`](crate::grammar::fixed). `exi` is the path of this crate.
pub(super) fn rust_of(m: &Model, exi: &str) -> Result<String> {
    // Building checks the model and adds what `.exig` leaves out.
    let set = m.build()?;
    let s = set.schema.as_ref().expect("built from a model");
    if Draft::needed(&m.simple) != Draft::One {
        return Err(Error::new(
            ErrorKind::Unsupported,
            "Rust from the types of EXIG 2",
        ));
    }
    let mut out = String::from("{\n");
    let o = &mut out;
    line(o, format!("use {exi}::grammar::fixed::*;"));

    for (i, u) in set.entries.uris.iter().enumerate() {
        table(o, &format!("P{i}"), "Text", &u.prefixes, |p| text(p));
        table(o, &format!("L{i}"), "Text", &u.locals, |l| text(l));
    }
    let uris: Vec<_> = set.entries.uris.iter().enumerate().collect();
    table(o, "URIS", "UriEntry", &uris, |(i, u)| {
        format!("uri({:?}, &P{i}, &L{i})", &*u.uri)
    });

    let simple: Vec<_> = s.simple.iter().enumerate().collect();
    for (i, rep) in &simple {
        if let Representation::Enumeration { values, .. } = rep {
            table(o, &format!("V{i}"), "Text", values, |v| text(v));
        }
    }
    table(o, "SIMPLE", "Representation", &simple, |(i, r)| rep(*i, r));
    table(o, "WHITE_SPACE", "WhiteSpace", &s.white_space, |w| {
        format!("WhiteSpace::{w:?}")
    });

    for (i, t) in s.types.iter().enumerate() {
        table(o, &format!("T{i}"), "IProd", &t.prods, production);
    }
    let types: Vec<_> = s.types.iter().enumerate().collect();
    table(o, "TYPES", "TypeDef", &types, |(i, t)| {
        let name = t.name.as_ref().map(name);
        let casts: Vec<_> =
            t.casts.iter().map(|c| format!("ty({})", c.0)).collect();
        format!(
            "TypeDef {{ name: {}, prods: table(&T{i}), ends: table(&{:?}), content: {}, castable: {}, casts: table(const {{ &[{}] }}), base: None }}",
            option(name),
            t.ends,
            t.content,
            t.castable,
            casts.join(", "),
        )
    });
    table(o, "ELEMENTS", "ElemDef", &s.elements, |e| {
        let NameId { uri, local } = e.id;
        let name = name(&e.name);
        format!("element({name}, {uri}, {local}, {}, {})", e.ty.0, e.nillable)
    });

    let elements = |list: &[ElementId]| {
        let ids: Vec<_> =
            list.iter().map(|e| format!("element_id({})", e.0)).collect();
        format!("table(const {{ &[{}] }})", ids.join(", "))
    };
    let attributes: Vec<_> = (s.attributes.iter())
        .map(|(n, t)| format!("attribute({}, {}, {})", n.uri, n.local, t.0))
        .collect();
    line(o, "static SCHEMA: Schema = Schema {");
    for (field, value) in [
        ("simple", "table(&SIMPLE)".into()),
        ("white_space", "table(&WHITE_SPACE)".into()),
        ("simple_names", "table(&[])".into()),
        ("simple_meta", "table(&[])".into()),
        ("types", "table(&TYPES)".into()),
        ("elements", "table(&ELEMENTS)".into()),
        ("globals", elements(&s.globals)),
        ("fragment", elements(&s.fragment)),
        ("relaxed", option(s.relaxed.map(|t| format!("ty({})", t.0)))),
        ("closed", s.closed.to_string()),
        ("builtin_only", s.builtin_only.to_string()),
        (
            "attributes",
            format!("table(const {{ &[{}] }})", attributes.join(", ")),
        ),
        ("substitutions", "table(&[])".into()),
    ] {
        line(o, format!("    {field}: {value},"));
    }
    line(o, "};");
    line(o, format!("{exi}::Result::Ok(set(&URIS, &SCHEMA))"));
    out.push_str("}\n");
    Ok(out)
}

fn line(out: &mut String, s: impl AsRef<str>) {
    out.push_str("    ");
    out.push_str(s.as_ref());
    out.push('\n');
}

/// `static {name}: [{ty}; …]`, with an item on each line.
fn table<T>(
    out: &mut String,
    name: &str,
    ty: &str,
    items: &[T],
    item: impl Fn(&T) -> String,
) {
    line(out, format!("static {name}: [{ty}; {}] = [", items.len()));
    for x in items {
        line(out, format!("    {},", item(x)));
    }
    line(out, "];");
}

fn option(s: Option<String>) -> String {
    s.map_or("None".into(), |s| format!("Some({s})"))
}

fn text(s: &str) -> String {
    format!("text({s:?})")
}

fn name(n: &OwnedName) -> String {
    format!("name({:?}, {:?})", &*n.uri, &*n.local)
}

/// Simple type `i`. The values of an enumeration are table `V{i}`.
fn rep(i: usize, r: &Representation) -> String {
    match r {
        Representation::String { charset: Some(cs) } => {
            format!("string(&{cs:?})")
        }
        Representation::List(item) => format!("list({})", item.0),
        Representation::Enumeration { base, .. } => {
            format!("enumeration(&V{i}, {})", base.0)
        }
        Representation::Integer(rep) => {
            format!("Representation::Integer(IntegerRep::{rep:?})")
        }
        Representation::Binary(k) => {
            format!("Representation::Binary(BinaryKind::{k:?})")
        }
        Representation::DateTime(k) => {
            format!("Representation::DateTime(DateTimeKind::{k:?})")
        }
        r => format!("Representation::{r:?}"),
    }
}

fn production(p: &IProd) -> String {
    let next = p.next;
    let ty = p.ty.map(|t| t.0);
    match p.term {
        Terminal::AT(n) => {
            format!("at({}, {}, {ty:?}, {next})", n.uri, n.local)
        }
        Terminal::AtUri(u) => format!("at_uri({u}, {next})"),
        Terminal::AtAny => format!("at_any({next})"),
        Terminal::SE(n) => {
            let e = p.elem.expect("element").0;
            format!("se({}, {}, {e}, {next})", n.uri, n.local)
        }
        Terminal::SeUri(u) => format!("se_uri({u}, {next})"),
        Terminal::SeAny => format!("se_any({next})"),
        Terminal::CH => format!("ch({ty:?}, {next})"),
        _ => "EE".into(),
    }
}

/// The source of [`exig_tables`](super::exig_tables).
#[cfg(all(test, feature = "xsd", feature = "std"))]
pub(crate) fn tables_of(m: &Model) -> String {
    let tables = rust_of(m, "crate").unwrap();
    format!(
        "// src/grammar/exig_tables.rs
//
// Generated EXIG schema grammar tables
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Generated from `schemas/exig-1.xsd` by
//! `cargo test --features xsd exig_tables_are_current` (EXIG_REGEN=1 writes this file).
//! Do not edit.

pub(crate) fn grammars() -> crate::Result<super::GrammarSet> {tables}"
    )
}
