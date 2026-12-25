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
//! Builds the exact `GrammarSet` corresponding to `schemas/exi4json.xsd`
//! without requiring the `xsd` feature.

use alloc::vec;

use crate::grammar::GrammarSet;
use crate::grammar::informed::{IntegerRep, Prod, Representation};
use crate::value::{BinaryKind, DateTimeKind};
use crate::OwnedName;

use super::NS;

fn j(local: &str) -> OwnedName {
    OwnedName::new(NS, local)
}

pub(crate) fn build() -> GrammarSet {
    let mut b = GrammarSet::builder();

    let st_string = b.simple_type(Some(j("stringType")), Representation::String { charset: None });
    let st_number = b.simple_type(Some(j("numberType")), Representation::Float);
    let st_boolean = b.simple_type(Some(j("booleanType")), Representation::Boolean { pattern: false });

    let st_b64 = b.simple_type(None, Representation::Binary(BinaryKind::Base64));
    let st_dt = b.simple_type(None, Representation::DateTime(DateTimeKind::DateTime));
    let st_time = b.simple_type(None, Representation::DateTime(DateTimeKind::Time));
    let st_date = b.simple_type(None, Representation::DateTime(DateTimeKind::Date));
    let st_int = b.simple_type(None, Representation::Integer(IntegerRep::Signed));
    let st_dec = b.simple_type(None, Representation::Decimal);

    let ty_b64 = b.simple_content_type(None, st_b64);
    let ty_dt = b.simple_content_type(None, st_dt);
    let ty_time = b.simple_content_type(None, st_time);
    let ty_date = b.simple_content_type(None, st_date);
    let ty_int = b.simple_content_type(None, st_int);
    let ty_dec = b.simple_content_type(None, st_dec);

    let el_b64 = b.element(j("base64Binary"), ty_b64, false);
    let el_dt = b.element(j("dateTime"), ty_dt, false);
    let el_time = b.element(j("time"), ty_time, false);
    let el_date = b.element(j("date"), ty_date, false);
    let el_int = b.element(j("integer"), ty_int, false);
    let el_dec = b.element(j("decimal"), ty_dec, false);

    let ty_map = b.complex_type(
        Some(j("mapType")),
        vec![vec![
            Prod::SeUri { uri: NS.into(), next: 0 },
            Prod::EE,
        ]],
    );
    let ty_array = b.reserve_type(Some(j("arrayType")));
    let ty_string = b.simple_content_type(Some(j("stringType")), st_string);
    let ty_number = b.simple_content_type(Some(j("numberType")), st_number);
    let ty_boolean = b.simple_content_type(Some(j("booleanType")), st_boolean);
    let ty_null = b.empty_type(Some(j("nullType")));
    let ty_other = b.complex_type(
        Some(j("otherType")),
        vec![
            vec![
                Prod::Se { element: el_b64, next: 1 },
                Prod::Se { element: el_dt, next: 1 },
                Prod::Se { element: el_time, next: 1 },
                Prod::Se { element: el_date, next: 1 },
                Prod::Se { element: el_int, next: 1 },
                Prod::Se { element: el_dec, next: 1 },
            ],
            vec![Prod::EE],
        ],
    );

    let el_map = b.element(j("map"), ty_map, false);
    let el_array = b.element(j("array"), ty_array, false);
    let el_string = b.element(j("string"), ty_string, false);
    let el_number = b.element(j("number"), ty_number, false);
    let el_boolean = b.element(j("boolean"), ty_boolean, false);
    let el_null = b.element(j("null"), ty_null, false);
    let el_other = b.element(j("other"), ty_other, false);

    b.set_states(
        ty_array,
        vec![vec![
            Prod::Se { element: el_map, next: 0 },
            Prod::Se { element: el_array, next: 0 },
            Prod::Se { element: el_string, next: 0 },
            Prod::Se { element: el_number, next: 0 },
            Prod::Se { element: el_boolean, next: 0 },
            Prod::Se { element: el_null, next: 0 },
            Prod::Se { element: el_other, next: 0 },
            Prod::EE,
        ]],
    );

    for e in [el_map, el_array, el_string, el_number, el_boolean, el_null, el_other] {
        b.global(e);
    }

    #[cfg(feature = "profile")]
    {
        // EXI Profile §3.1 uses xsd:anyType to cap unknown elements (e.g. map keys).
        let xsd_str = b.simple_type(
            Some(OwnedName::new("http://www.w3.org/2001/XMLSchema", "string")),
            Representation::String { charset: None },
        );
        let any_ty = b.complex_type(
            Some(OwnedName::new("http://www.w3.org/2001/XMLSchema", "anyType")),
            vec![vec![
                Prod::AtAny { next: 0 },
                Prod::SeAny { next: 0 },
                Prod::EE,
                Prod::Ch { ty: xsd_str, next: 0 },
            ]],
        );
        b.castable(any_ty);
    }

    b.build().expect("EXI4JSON grammar is valid")
}
