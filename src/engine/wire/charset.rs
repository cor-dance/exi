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

use crate::grammar::informed::{Representation, Schema, SimpleTypeId};
use crate::value::BinaryKind;

// EXI Table 7-2 in code point order, including XML whitespace.
const fn chars<const N: usize>(bytes: &[u8; N]) -> [char; N] {
    let mut set = [' '; N];
    let mut i = 0;
    while i < N {
        assert!(bytes[i].is_ascii() && (i == 0 || bytes[i - 1] < bytes[i]));
        set[i] = bytes[i] as char;
        i += 1;
    }
    set
}

pub(super) const BOOLEAN: &[char] = &chars(b"\t\n\r 01aeflrstu");

/// The restricted character set a lexical value of `ty` is coded with
/// (EXI 7.1.10 and Table 7-2): the representation's, the item type's
/// for a list, the base type's for an enumeration. EXIficient writes
/// lexical strings without the pattern's restricted character set.
pub(super) fn lexical_charset(
    schema: &Schema,
    ty: SimpleTypeId,
) -> Option<&'static [char]> {
    use Representation::*;
    Some(match schema.rep(ty) {
        String { .. } => return None,
        Boolean { .. } => BOOLEAN,
        Integer(_) => &const { chars(b"\t\n\r +-0123456789") },
        Decimal => &const { chars(b"\t\n\r +-.0123456789") },
        Float => &const { chars(b"\t\n\r +-.0123456789EFINae") },
        Binary(BinaryKind::Hex) => {
            &const { chars(b"\t\n\r 0123456789ABCDEFabcdef") }
        }
        Binary(BinaryKind::Base64) => {
            &const {
                chars(b"\t\n\r +/0123456789=ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz")
            }
        }
        DateTime(_) => &const { chars(b"\t\n\r +-.0123456789:TZ") },
        #[cfg(feature = "exi2")]
        Union(_) | Pieces(_) | Sensitive(_) => return None,
        #[cfg(feature = "exi2")]
        Number { .. } => &const { chars(b"\t\n\r +-.0123456789") },
        List(item) | Enumeration { base: item, .. } => {
            return lexical_charset(schema, *item);
        }
    })
}
