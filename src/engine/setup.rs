// src/engine/setup.rs
//
// Checking options and starting a stream
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! What a stream needs before its first event: options this build can
//! code, a grammar state and empty session tables.

use super::{State, err};
use crate::grammar::Grammars;
use crate::name::XML_NS;
use crate::options::{Coding, SchemaId};
use crate::tables::{Initial, SessionTables, ValueRules};
use crate::{ErrorKind, Limits, Name, Options, Result};

/// Checks that this build can code a stream with `opts` and `g` (reader
/// and writer tables).
pub(crate) fn check_options(opts: &Options, g: &Grammars<'_>) -> Result<()> {
    match opts.coding() {
        Coding::ByteAligned => {}
        Coding::BitPacked if cfg!(feature = "bit-packed") => {}
        Coding::BitPacked => {
            return Err(err(
                ErrorKind::Unsupported,
                "bit-packed bodies need the feature bit-packed",
            ));
        }
        Coding::PreCompression | Coding::Compression
            if cfg!(feature = "compression") => {}
        Coding::PreCompression | Coding::Compression => {
            return Err(err(
                ErrorKind::Unsupported,
                "pre-compression and compression need the feature compression",
            ));
        }
    }
    let informed = g.set().schema.as_ref();
    match (opts.schema_id(), informed.is_some()) {
        (SchemaId::Nil, true) => {
            return Err(err(
                ErrorKind::Schema,
                "schemaId nil with schema-informed grammars",
            ));
        }
        (SchemaId::Id(_), false) => {
            return Err(err(
                ErrorKind::Schema,
                "schemaId names a schema but the grammars are schema-less",
            ));
        }
        (SchemaId::BuiltinTypes, _)
            if !informed.is_some_and(|s| s.builtin_only) =>
        {
            return Err(err(
                ErrorKind::Schema,
                "schemaId \"\" needs the grammars of the built-in types alone",
            ));
        }
        _ => {}
    }
    #[cfg(feature = "profile")]
    if let Some(p) = opts.profile() {
        if p.caps_grammars() && informed.is_none() {
            return Err(err(
                ErrorKind::Schema,
                "EXI Profile grammar capping requires schema-informed grammars",
            ));
        }
    }
    Ok(())
}

/// The name in a lexical xsi:type, or `None` when it cannot be a
/// `QName`. Not a full NCName check, but no name has whitespace, a
/// second colon, or an empty part.
pub(crate) fn parse_qname<'a>(
    text: &'a str,
    bindings: impl Iterator<Item = (&'a str, &'a str)>,
) -> Option<Name<'a>> {
    let text = text.trim();
    let bad = text.is_empty()
        || text.starts_with(':')
        || text.ends_with(':')
        || text.contains(char::is_whitespace)
        || text.matches(':').nth(1).is_some();
    (!bad).then(|| resolve_qname(text, bindings))
}

/// Resolve a lexical xsi:type with the innermost bindings first.
/// An unbound prefix stays in the local name (EXI §8.4.3, §8.5.4.4.1).
pub(crate) fn resolve_qname<'a>(
    text: &'a str,
    mut bindings: impl Iterator<Item = (&'a str, &'a str)>,
) -> Name<'a> {
    let (prefix, local) = text.split_once(':').unwrap_or(("", text));
    let uri = match prefix {
        "xml" => XML_NS,
        _ => bindings.find(|(p, _)| *p == prefix).map_or("", |(_, u)| u),
    };
    if prefix.is_empty() {
        Name::new(uri, local)
    } else if uri.is_empty() {
        Name::local(text)
    } else {
        Name::new(uri, local).with_prefix(prefix)
    }
}

/// Starts a stream with its grammar state and empty session partitions.
pub(crate) fn new_session<'g>(
    opts: Options,
    grammars: &'g Grammars<'g>,
    limits: Limits,
    make_tables: impl FnOnce(
        &'g Initial<'g>,
        ValueRules,
        &Limits,
    ) -> SessionTables<'g>,
) -> (State<'g>, SessionTables<'g>) {
    let rules = ValueRules::unbounded()
        .capacity(opts.value_partition_capacity())
        .max_length(opts.value_max_length());
    #[cfg(feature = "profile")]
    let rules = rules.local_partitions(
        opts.profile().is_none_or(|p| p.local_value_partitions),
    );
    let tables = make_tables(grammars.initial(), rules, &limits);
    (State::new(opts, grammars, limits), tables)
}
