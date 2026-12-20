// src/engine/wire/charset.rs
//
// Restricted character sets of lexical values
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use alloc::boxed::Box;
use alloc::vec::Vec;

use crate::grammar::informed::{Representation, Schema, SimpleTypeId};
use crate::value::BinaryKind;

/// The Boolean character set of EXI Table 7-2.
pub(super) fn boolean_charset() -> Box<[char]> {
    let mut v: Vec<char> = "\t\n\r 01aeflrstu".chars().collect();
    v.sort_unstable();
    v.into_boxed_slice()
}

/// The restricted character set a lexical value of `ty` is coded with
/// (EXI 7.1.10 and Table 7-2): the representation's, the item type's
/// for a list, the base type's for an enumeration. EXIficient writes
/// lexical strings without the pattern's restricted character set.
pub(super) fn lexical_charset(
    schema: &Schema,
    ty: SimpleTypeId,
) -> Option<Box<[char]>> {
    const WS: &str = "\t\n\r ";
    let set = |chars: &str| -> Option<Box<[char]>> {
        let mut v: Vec<char> = WS.chars().chain(chars.chars()).collect();
        v.sort_unstable();
        Some(v.into_boxed_slice())
    };
    match schema.rep(ty) {
        Representation::String { .. } => None,
        Representation::Boolean { .. } => set("01aeflrstu"),
        Representation::Integer(_) => set("+-0123456789"),
        Representation::Decimal => set("+-.0123456789"),
        Representation::Float => set("+-.0123456789EFINae"),
        Representation::Binary(BinaryKind::Hex) => {
            set("0123456789ABCDEFabcdef")
        }
        Representation::Binary(BinaryKind::Base64) => set(
            "+/0123456789=ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz",
        ),
        Representation::DateTime(_) => set("+-.0123456789:TZ"),
        Representation::List(item) => lexical_charset(schema, *item),
        Representation::Enumeration { base, .. } => {
            lexical_charset(schema, *base)
        }
    }
}
