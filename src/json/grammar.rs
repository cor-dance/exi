// src/json/grammar.rs
//
// EXI4JSON schema-informed grammar (W3C Appendix B)
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Builds the exact `GrammarSet` corresponding to
//! `schemas/exi4json.xsd` without requiring the `xsd` feature.

use alloc::vec;

use super::NS;
use crate::OwnedName;
use crate::grammar::GrammarSet;
use crate::grammar::informed::{IntegerRep, Prod, Representation as Rep};
use crate::value::{BinaryKind, DateTimeKind};

fn j(local: &str) -> OwnedName {
    OwnedName::new(NS, local)
}

pub(crate) fn build() -> GrammarSet {
    let mut b = GrammarSet::builder();

    let typed = [
        ("base64Binary", Rep::Binary(BinaryKind::Base64)),
        ("dateTime", Rep::DateTime(DateTimeKind::DateTime)),
        ("time", Rep::DateTime(DateTimeKind::Time)),
        ("date", Rep::DateTime(DateTimeKind::Date)),
        ("integer", Rep::Integer(IntegerRep::Signed)),
        ("decimal", Rep::Decimal),
    ]
    .map(|(name, rep)| {
        let simple = b.simple_type(None, rep);
        let ty = b.simple_content_type(None, simple);
        Prod::Se { element: b.element(j(name), ty, false), next: 1 }
    });
    let ty_other = b.complex_type(
        Some(j("otherType")),
        vec![typed.to_vec(), vec![Prod::EE]],
    );
    let ty_map = b.complex_type(
        Some(j("mapType")),
        vec![vec![Prod::SeUri { uri: NS.into(), next: 0 }, Prod::EE]],
    );
    let ty_array = b.reserve_type(Some(j("arrayType")));
    let [ty_string, ty_number, ty_boolean] = [
        ("stringType", Rep::String { charset: None }),
        ("numberType", Rep::Float),
        ("booleanType", Rep::Boolean { pattern: false }),
    ]
    .map(|(name, rep)| {
        let simple = b.simple_type(Some(j(name)), rep);
        b.simple_content_type(Some(j(name)), simple)
    });
    let ty_null = b.empty_type(Some(j("nullType")));

    let mut items = [
        ("map", ty_map),
        ("array", ty_array),
        ("string", ty_string),
        ("number", ty_number),
        ("boolean", ty_boolean),
        ("null", ty_null),
        ("other", ty_other),
    ]
    .map(|(name, ty)| {
        let element = b.element(j(name), ty, false);
        b.global(element);
        Prod::Se { element, next: 0 }
    })
    .to_vec();
    items.push(Prod::EE);
    b.set_states(ty_array, vec![items]);

    #[cfg(feature = "profile")]
    {
        // EXI Profile §3.1 caps elements without a declaration (map
        // keys) with xsd:anyType.
        use crate::name::XSD_NS;
        let string = b.simple_type(
            Some(OwnedName::new(XSD_NS, "string")),
            Rep::String { charset: None },
        );
        let any = b.complex_type(
            Some(OwnedName::new(XSD_NS, "anyType")),
            vec![vec![
                Prod::AtAny { next: 0 },
                Prod::SeAny { next: 0 },
                Prod::EE,
                Prod::Ch { ty: string, next: 0 },
            ]],
        );
        b.castable(any);
    }

    b.build().expect("EXI4JSON grammar is valid")
}
