// src/grammar/fixed.rs
//
// Grammars as constant data
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! What the Rust that `compile_to_rust` makes is written in: the parts
//! of a built schema as `static` tables, so a device keeps them in
//! flash and builds nothing at startup. Nothing here is checked: the
//! grammars were, before the Rust was made. Not a stable interface.
//! Generated code and the crate have to be of the same version.

pub use alloc::borrow::Cow;

use super::Terminal;
pub use super::informed::schema::{ElemDef, IProd, Schema, Table, TypeDef};
use super::informed::{ElementId, SimpleTypeId, TypeId};
pub use super::informed::{IntegerRep, Representation, WhiteSpace};
use crate::NameId;
pub use crate::tables::UriEntry;
pub use crate::{BinaryKind, DateTimeKind, OwnedName};
use crate::{grammar::GrammarSet, tables::InitialEntries};

pub type Text = Cow<'static, str>;

pub const fn text(s: &'static str) -> Text {
    Cow::Borrowed(s)
}

pub const fn table<T: Clone>(items: &'static [T]) -> Table<T> {
    Cow::Borrowed(items)
}

pub const fn name(uri: &'static str, local: &'static str) -> OwnedName {
    OwnedName::from_static(uri, local)
}

pub const fn uri(
    uri: &'static str,
    prefixes: &'static [Text],
    locals: &'static [Text],
) -> UriEntry {
    UriEntry {
        uri: text(uri),
        prefixes: table(prefixes),
        locals: table(locals),
    }
}

pub const fn string(charset: &'static [char]) -> Representation {
    Representation::String { charset: Some(table(charset)) }
}

pub const fn list(item: u32) -> Representation {
    Representation::List(SimpleTypeId(item))
}

pub const fn enumeration(
    values: &'static [Text],
    base: u32,
) -> Representation {
    Representation::Enumeration {
        values: table(values),
        base: SimpleTypeId(base),
    }
}

/// `next` is always given; the type of a value may differ between
/// declarations (EXI §8.5.3), and is then a String.
const fn production(term: Terminal, next: u32) -> IProd {
    IProd { term, next, ty: None, elem: None }
}

pub const EE: IProd = production(Terminal::EE, 0);

pub const fn at(uri: u32, local: u32, ty: Option<u32>, next: u32) -> IProd {
    let term = Terminal::AT(NameId { uri, local });
    IProd { ty: simple(ty), ..production(term, next) }
}

pub const fn at_uri(uri: u32, next: u32) -> IProd {
    production(Terminal::AtUri(uri), next)
}

pub const fn at_any(next: u32) -> IProd {
    production(Terminal::AtAny, next)
}

pub const fn se(uri: u32, local: u32, element: u32, next: u32) -> IProd {
    let term = Terminal::SE(NameId { uri, local });
    IProd { elem: Some(ElementId(element)), ..production(term, next) }
}

pub const fn se_uri(uri: u32, next: u32) -> IProd {
    production(Terminal::SeUri(uri), next)
}

pub const fn se_any(next: u32) -> IProd {
    production(Terminal::SeAny, next)
}

pub const fn ch(ty: Option<u32>, next: u32) -> IProd {
    IProd { ty: simple(ty), ..production(Terminal::CH, next) }
}

const fn simple(ty: Option<u32>) -> Option<SimpleTypeId> {
    match ty {
        Some(ty) => Some(SimpleTypeId(ty)),
        None => None,
    }
}

pub const fn ty(id: u32) -> TypeId {
    TypeId(id)
}

pub const fn element(
    name: OwnedName,
    uri: u32,
    local: u32,
    ty: u32,
    nillable: bool,
) -> ElemDef {
    ElemDef { name, id: NameId { uri, local }, ty: TypeId(ty), nillable }
}

pub const fn element_id(id: u32) -> ElementId {
    ElementId(id)
}

pub const fn attribute(
    uri: u32,
    local: u32,
    ty: u32,
) -> (NameId, SimpleTypeId) {
    (NameId { uri, local }, SimpleTypeId(ty))
}

/// The set these tables describe. It copies nothing.
pub fn set(uris: &'static [UriEntry], schema: &'static Schema) -> GrammarSet {
    GrammarSet::new(InitialEntries { uris: table(uris) }, Some(schema.clone()))
}
