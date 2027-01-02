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
use crate::grammar::informed::{SimpleMeta, WhiteSpace};

impl<'s> Compiler<'s> {
    pub(super) fn info(&self, t: SimpleTypeId) -> &SInfo {
        &self.base.info[t.0 as usize]
    }

    pub(super) fn push_simple(
        &mut self,
        name: Option<OwnedName>,
        info: SInfo,
    ) -> Result<SimpleTypeId> {
        #[cfg(feature = "exi2")]
        if info.sensitive {
            let rep = match info.prim {
                Prim::String => Representation::String { charset: None },
                Prim::Binary(kind) => Representation::Binary(kind),
                _ => {
                    return Err(schema_err(
                        "a sensitive type that is not a string or binary",
                    ));
                }
            };
            let plain = SInfo { sensitive: false, rep, ..info.clone() };
            let inner = self.push_simple(None, plain)?;
            let rep = Representation::Sensitive(inner);
            let id = self.b.simple_type(name, rep);
            self.base.info.push(info);
            return Ok(id);
        }
        let id = components::add_simple(&mut self.b, name, &info);
        self.base.info.push(info);
        Ok(id)
    }

    /// The simple type a QName names.
    pub(super) fn simple_named(
        &mut self,
        name: &Name,
    ) -> Result<SimpleTypeId> {
        if name.0 == XS {
            self.base.add_1_1(&mut self.b, &name.1);
            if let Some(t) = self.base.simple.get(name.1.as_str()) {
                return Ok(*t);
            }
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
        let (mut info, meta) =
            self.guard(decl, "cyclic simple type definition", |c| {
                c.simple_info(decl)
            })?;
        info.sensitive |= decl.flag("exig:sensitive");
        let t = self.push_simple(name.map(owned), info)?;
        if let Some(meta) = meta {
            self.b.set_simple_meta(t, meta);
        }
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

    fn simple_info(
        &mut self,
        decl: Decl<'s>,
    ) -> Result<(SInfo, Option<SimpleMeta>)> {
        if let Some(l) = decl.child(&["list"]) {
            let item = self
                .simple_ref(l, "itemType")?
                .ok_or_else(|| schema_err("xs:list without an item type"))?;
            return Ok((
                SInfo {
                    prim: Prim::None,
                    rep: Representation::List(item),
                    ..plain_string()
                },
                None,
            ));
        }
        if let Some(u) = decl.child(&["union"]) {
            let mut members = Vec::new();
            for qname in u.qnames("memberTypes")? {
                members.push(self.simple_named(&qname)?);
            }
            for child in u.xs().filter(|c| c.local == "simpleType") {
                members.push(self.simple_type(child, None)?);
            }
            // EXI codes a union as a string, whatever its members are.
            if members.iter().any(|&t| self.info(t).sensitive) {
                return Err(schema_err("a union with a sensitive member"));
            }
            let meta = (!members.is_empty()).then_some(SimpleMeta {
                union_members: members,
                ..SimpleMeta::default()
            });
            return Ok((
                SInfo { prim: Prim::None, union: true, ..plain_string() },
                meta,
            ));
        }
        let r = decl.child(&["restriction"]).ok_or_else(|| {
            schema_err("xs:simpleType without restriction, list or union")
        })?;
        let base = self
            .simple_ref(r, "base")?
            .ok_or_else(|| schema_err("xs:restriction without a base"))?;
        let info = self.restrict(base, r);
        let meta = self.restrict_meta(base, r);
        Ok((info, Some(meta)))
    }

    pub(super) fn restrict_meta(
        &self,
        base: SimpleTypeId,
        r: Decl<'_>,
    ) -> SimpleMeta {
        let mut meta = self.b.simple_meta(base).cloned().unwrap_or_default();
        meta.base = Some(base);
        // A restriction can only narrow what its base allows.
        fn narrow<T: PartialOrd>(
            slot: &mut Option<T>,
            new: Option<T>,
            tighter: fn(&T, &T) -> bool,
        ) {
            if let Some(v) = new {
                if slot.as_ref().is_none_or(|old| tighter(&v, old)) {
                    *slot = Some(v);
                }
            }
        }
        if let Some(v) = facet(r, "length") {
            meta.length = Some(v);
        }
        narrow(&mut meta.min_length, facet(r, "minLength"), usize::gt);
        narrow(&mut meta.max_length, facet(r, "maxLength"), usize::lt);
        let above =
            facet(r, "minExclusive").map(|v: i128| v.saturating_add(1));
        let below =
            facet(r, "maxExclusive").map(|v: i128| v.saturating_sub(1));
        narrow(&mut meta.min_int, facet(r, "minInclusive"), i128::gt);
        narrow(&mut meta.min_int, above, i128::gt);
        narrow(&mut meta.max_int, facet(r, "maxInclusive"), i128::lt);
        narrow(&mut meta.max_int, below, i128::lt);
        narrow(&mut meta.min_inclusive, facet(r, "minInclusive"), f64::gt);
        narrow(&mut meta.max_inclusive, facet(r, "maxInclusive"), f64::lt);
        narrow(&mut meta.min_exclusive, facet(r, "minExclusive"), f64::gt);
        narrow(&mut meta.max_exclusive, facet(r, "maxExclusive"), f64::lt);
        let values = self.enumeration(base, r);
        if !values.is_empty() {
            meta.enumerations = values;
        }
        match facet::<String>(r, "explicitTimezone").as_deref() {
            Some("required") => meta.timezone = Some(true),
            Some("prohibited") => meta.timezone = Some(false),
            _ => {}
        }
        meta
    }

    /// The enumerated values of a restriction node: values of `base`,
    /// so in the form its `whiteSpace` gives them.
    fn enumeration(&self, base: SimpleTypeId, r: Decl<'_>) -> Vec<Box<str>> {
        let ws = self.info(base).white_space;
        facet_values::<String>(r, "enumeration")
            .iter()
            .map(|v| ws.apply(v).into())
            .collect()
    }

    /// `base` with the facets of a restriction node.
    pub(super) fn restrict(&self, base: SimpleTypeId, r: Decl<'_>) -> SInfo {
        let mut info = self.info(base).clone();
        // The bound a facet sets, `adj` away from its value.
        let bound = |name: &str, adj: i128| {
            let facet = r.child(&[name])?;
            let v = facet.attr("value")?.trim().trim_start_matches('+');
            v.parse::<i128>().ok().map(|v| v.saturating_add(adj))
        };
        if info.prim == Prim::Integer {
            let min =
                bound("minInclusive", 0).or_else(|| bound("minExclusive", 1));
            let max =
                bound("maxInclusive", 0).or_else(|| bound("maxExclusive", -1));
            info.min = info.min.max(min);
            info.max = [info.max, max].into_iter().flatten().min();
        }
        let facet = r.child(&["whiteSpace"]);
        let facet = facet.as_ref().and_then(|f| f.attr("value"));
        let white_space = match facet.map(str::trim) {
            Some("replace") => WhiteSpace::Replace,
            Some("collapse") => WhiteSpace::Collapse,
            _ => WhiteSpace::Preserve,
        };
        info.white_space = info.white_space.max(white_space);
        let patterns: Vec<String> = facet_values(r, "pattern");
        if !patterns.is_empty() {
            info.patterns = Some(patterns);
        }
        let values = self.enumeration(base, r);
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
                    values: values
                        .into_iter()
                        .map(|v| v.into_string().into())
                        .collect(),
                    base: eb,
                },
            };
            info.enum_base = Some(eb);
        } else if info.enum_base.is_none() {
            info.rep = match charset(&info) {
                None => components::rep_for(&info),
                charset => Representation::String {
                    charset: charset.map(|c| c.into_vec().into()),
                },
            };
        }
        info
    }
}

/// The value of the facet of this name, when it has the type `T`.
fn facet<T: core::str::FromStr>(r: Decl<'_>, name: &str) -> Option<T> {
    r.child(&[name])?.attr("value")?.trim().parse().ok()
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
