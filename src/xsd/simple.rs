// src/xsd/simple.rs
//
// Simple types
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Simple types: what each derives from, and the representation its
//! facets give it (table in the module documentation of [`xsd`]).
//!
//! ```
//! use exi::{ErrorKind, grammar::GrammarSet};
//! let schema = |body: &str| {
//!     let xs = "http://www.w3.org/2001/XMLSchema";
//!     GrammarSet::from_xsd(format!(
//!         r#"<xs:schema xmlns:xs="{xs}"><xs:simpleType name="T">{body}</xs:simpleType></xs:schema>"#
//!     ).as_bytes())
//! };
//! assert!(schema(r#"<xs:list itemType="xs:int"/>"#).is_ok());
//! assert!(schema(r#"<xs:union memberTypes="xs:int xs:date"/>"#).is_ok());
//! // A list needs the type of its items.
//! assert_eq!(schema("<xs:list/>").unwrap_err().kind(), ErrorKind::Schema);
//! ```
//!
//! [`xsd`]: crate::xsd

use super::compile::Compiler;
use super::schema::{Decl, Kind};
use super::*;

impl<'s> Compiler<'s> {
    pub(super) fn info(&self, t: SimpleTypeId) -> &SInfo {
        &self.base.info[t.0 as usize]
    }

    pub(super) fn push_simple(
        &mut self,
        name: Option<OwnedName>,
        info: SInfo,
    ) -> SimpleTypeId {
        let id = self.b.simple_type(name, info.rep.clone());
        self.base.info.push(info);
        id
    }

    /// The simple type a QName names.
    pub(super) fn simple_named(
        &mut self,
        name: &Name,
    ) -> Result<SimpleTypeId> {
        if name.0 == XS {
            let t = self.base.simple.get(name.1.as_str()).copied();
            return t
                .ok_or_else(|| schema_err("an unknown built-in simple type"));
        }
        let decl = self.index.get(
            Kind::Type,
            name,
            "a reference to an undeclared type",
        )?;
        if !decl.is("simpleType") {
            return Err(schema_err(
                "a complex type where a simple type is needed",
            ));
        }
        self.simple_type(decl, Some(name))
    }

    /// The simple type of an `xs:simpleType` node, with its name when
    /// it is global.
    pub(super) fn simple_type(
        &mut self,
        decl: Decl<'s>,
        name: Option<&Name>,
    ) -> Result<SimpleTypeId> {
        if let Some(t) = self.simple.get(&decl.key()) {
            return Ok(*t);
        }
        let info = self.guard(decl, "cyclic simple type definition", |c| {
            c.simple_info(decl)
        })?;
        let t = self.push_simple(name.map(owned), info);
        self.simple.insert(decl.key(), t);
        Ok(t)
    }

    /// A type attribute or an inline `xs:simpleType` child; `None` when
    /// neither is there.
    pub(super) fn simple_ref(
        &mut self,
        decl: Decl<'s>,
        attr: &str,
    ) -> Result<Option<SimpleTypeId>> {
        if let Some(name) = decl.qname(attr)? {
            return self.simple_named(&name).map(Some);
        }
        decl.child(&["simpleType"])
            .map(|st| self.simple_type(st, None))
            .transpose()
    }

    fn simple_info(&mut self, decl: Decl<'s>) -> Result<SInfo> {
        if let Some(l) = decl.child(&["list"]) {
            let item = self
                .simple_ref(l, "itemType")?
                .ok_or_else(|| schema_err("xs:list without an item type"))?;
            return Ok(SInfo {
                prim: Prim::None,
                rep: Representation::List(item),
                ..plain_string()
            });
        }
        if decl.child(&["union"]).is_some() {
            return Ok(SInfo {
                prim: Prim::None,
                union: true,
                ..plain_string()
            });
        }
        let r = decl.child(&["restriction"]).ok_or_else(|| {
            schema_err("xs:simpleType without restriction, list or union")
        })?;
        let base = self
            .simple_ref(r, "base")?
            .ok_or_else(|| schema_err("xs:restriction without a base"))?;
        Ok(self.restrict(base, r))
    }

    /// `base` with the facets of a restriction node.
    pub(super) fn restrict(&self, base: SimpleTypeId, r: Decl<'_>) -> SInfo {
        let mut info = self.info(base).clone();
        // The bound a facet sets, `adj` away from its value.
        let bound = |name: &str, adj: i128| {
            let facet = r.child(&[name])?;
            let v = facet.attr("value")?.trim().trim_start_matches('+');
            v.parse::<i128>().ok().map(|v| v + adj)
        };
        if info.prim == Prim::Integer {
            let min =
                bound("minInclusive", 0).or_else(|| bound("minExclusive", 1));
            let max =
                bound("maxInclusive", 0).or_else(|| bound("maxExclusive", -1));
            info.min = info.min.max(min);
            info.max = [info.max, max].into_iter().flatten().min();
        }
        let patterns: Vec<String> = facet_values(r, "pattern");
        if !patterns.is_empty() {
            info.patterns = Some(patterns);
        }
        let values: Vec<Box<str>> = facet_values(r, "enumeration");
        if !values.is_empty() {
            // The values are of the nearest base that is not an
            // enumeration.
            let eb = self.info(base).enum_base.unwrap_or(base);
            let ebi = self.info(eb);
            info.rep = match ebi.rep {
                _ if ebi.union || ebi.prim == Prim::QName => {
                    Representation::String { charset: None }
                }
                Representation::List(item) => Representation::List(item),
                _ => Representation::Enumeration {
                    values: values.into(),
                    base: eb,
                },
            };
            info.enum_base = Some(eb);
        } else if info.enum_base.is_none() {
            info.rep = match charset(&info) {
                None => components::rep_for(&info),
                charset => Representation::String { charset },
            };
        }
        info
    }
}

/// The values of every facet of this name.
fn facet_values<T: for<'v> From<&'v str>>(r: Decl<'_>, name: &str) -> Vec<T> {
    r.xs()
        .filter(|c| c.local == name)
        .filter_map(|c| c.attr("value").map(T::from))
        .collect()
}

/// The characters the patterns of a string type allow, when there are
/// 255 or fewer.
fn charset(info: &SInfo) -> Option<Box<[char]>> {
    let list = matches!(info.rep, Representation::List(_));
    if list || info.union || info.prim != Prim::String {
        return None;
    }
    let mut all = BTreeSet::new();
    for p in info.patterns.as_ref()? {
        all.extend(regex::char_set(p)?);
    }
    (all.len() <= 255).then(|| all.into_iter().collect())
}
