// src/engine/wire/decode.rs
//
// Decoding events
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! One event at a time: its code, its names, then its value or text.

use alloc::string::String;
use alloc::vec::Vec;

use super::decode_value;
use crate::coding::datatypes::*;
use crate::coding::names::{self, ReadTables, ValueRead};
use crate::coding::{Channel, Decoder};
use crate::engine::{Slot, State, Table, err, internal};
use crate::grammar::{EventCode, Terminal};
use crate::value::OwnedValue;
use crate::{ErrorKind, Limits, NameId, Result};

/// A decoded value, before names are turned into strings.
#[derive(Clone, Debug, Default)]
pub(crate) enum DVal {
    #[default]
    None,
    /// A string with the value tables: a hit, or a literal in
    /// `Decoded::text`.
    Str(ValueRead),
    /// A name: URI number, local-name number, prefix number.
    QName(NameId, Option<u32>),
    Nil(bool),
    Typed(OwnedValue),
}

/// One decoded event, in numbers.
#[derive(Clone, Debug, Default)]
pub(crate) struct Decoded {
    pub term: Option<Terminal>,
    pub code: Option<EventCode>,
    /// Next state of a typed AT or CH from a flat table. A split value
    /// must finish decoding before the reader commits this transition.
    pub value_next: Option<u32>,
    pub name: Option<(NameId, Option<u32>)>,
    pub value: DVal,
    pub slot: Option<Slot>,
    pub ns: Option<(u32, u32, bool)>,
    /// Literal text: a string value, or the strings of CM, PI, DT, ER
    /// in order.
    pub text: String,
    pub texts: Vec<String>,
    /// The value goes in a value channel and was not decoded
    /// (pre-compression and compression decode a block's values after
    /// its structure).
    pub deferred: bool,
    /// The grammar of an embedded fragment.
    #[cfg(feature = "exi2")]
    pub grammar: u64,
}

impl Decoded {
    pub fn clear(&mut self) {
        self.term = None;
        self.code = None;
        self.value_next = None;
        self.name = None;
        self.value = DVal::None;
        self.slot = None;
        self.ns = None;
        self.text.clear();
        self.texts.clear();
        self.deferred = false;
    }
}

fn read_string<D: Decoder>(d: &mut D, limits: &Limits) -> Result<String> {
    let len =
        read_uint(d, Channel::Structure, limits.get_max_integer_octets())?;
    if len > limits.get_max_value_chars() {
        return Err(err(
            ErrorKind::Limit,
            "string longer than max_value_chars",
        ));
    }
    let mut s = String::new();
    read_chars(d, Channel::Structure, len, &mut s)?;
    Ok(s)
}

/// Decodes one event at the decoder's position. With `defer`, a value
/// that belongs in a value channel is left for later
/// ([`Decoded::deferred`]).
pub(crate) fn decode<D: Decoder, T: ReadTables + ?Sized>(
    st: &State<'_>,
    d: &mut D,
    t: &mut T,
    out: &mut Decoded,
    defer: bool,
) -> Result<()> {
    out.clear();
    let limits = st.limits;
    let (term, code, typed) = {
        let table = st.table()?;
        let mut part = |count| {
            if count == 0 {
                return Err(err(
                    ErrorKind::Grammar,
                    "no event may follow here",
                ));
            }
            if count == 1 { Ok(0) } else { read_code_part(d, count) }
        };
        let first = part(table.count(&[]))?;
        if let Table::Flat(prods) = table {
            let prod = &prods[first as usize];
            (
                prod.term,
                EventCode::new(&[first]),
                prod.ty.map(|ty| (ty, prod.next)),
            )
        } else {
            let table = table.explicit().unwrap();
            let mut parts = [first, 0, 0];
            let mut len = 1;
            loop {
                if let Some((term, code)) = table.lookup(&parts[..len]) {
                    break (term, code, None);
                }
                if len == parts.len() {
                    return Err(internal(
                        "event code longer than three parts",
                    ));
                }
                parts[len] = part(table.count(&parts[..len]))?;
                len += 1;
            }
        }
    };
    out.term = Some(term);
    out.code = Some(code);
    let prefixes = st.prefixes();
    let qname = |d: &mut D, t: &mut T| {
        let id = match term {
            Terminal::SE(id) | Terminal::AT(id) => id,
            Terminal::SeUri(uri) | Terminal::AtUri(uri) => {
                NameId { uri, local: names::read_local(d, t, uri, &limits)? }
            }
            _ => return names::read_name(d, t, prefixes, &limits),
        };
        let p =
            if prefixes { names::read_prefix(d, t, id.uri)? } else { None };
        Ok((id, p))
    };
    match term {
        Terminal::SE(_) | Terminal::SeUri(_) | Terminal::SeAny => {
            out.name = Some(qname(d, t)?);
        }
        Terminal::AT(_)
        | Terminal::AtUri(_)
        | Terminal::AtAny
        | Terminal::CH => {
            let id = if term == Terminal::CH {
                st.stack
                    .last()
                    .ok_or_else(|| internal("CH outside an element"))?
                    .name
            } else {
                let (id, p) = qname(d, t)?;
                out.name = Some((id, p));
                id
            };
            let slot = match typed {
                Some((ty, next)) => {
                    out.value_next = Some(next);
                    st.typed_slot(ty)
                }
                None if term == Terminal::CH => st.ch_slot(code.into()),
                None => st.at_slot(term, code.into(), id),
            };
            out.slot = Some(slot);
            if defer && slot.in_value_channel(id) {
                out.deferred = true;
            } else {
                out.value = decode_value(st, d, t, slot, id, &mut out.text)?;
            }
        }
        Terminal::NS => out.ns = Some(names::read_ns(d, t, &limits)?),
        Terminal::CM | Terminal::ER => {
            out.texts.push(read_string(d, &limits)?)
        }
        Terminal::PI => {
            out.texts.push(read_string(d, &limits)?);
            out.texts.push(read_string(d, &limits)?);
        }
        Terminal::DT => {
            for _ in 0..4 {
                out.texts.push(read_string(d, &limits)?);
            }
        }
        Terminal::SC | Terminal::EE | Terminal::ED => {}
        #[cfg(feature = "exi2")]
        Terminal::FR => {
            let octets = limits.get_max_integer_octets();
            out.grammar = read_uint(d, Channel::Structure, octets)?;
        }
    }
    Ok(())
}
