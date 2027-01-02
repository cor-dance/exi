// src/xsd/types.rs
//
// Complex types and attributes
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Complex types: their attributes, content and what they derive from.
//!
//! ```
//! use exi::{ErrorKind, grammar::GrammarSet};
//! let schema = |body: &str| {
//!     let xs = "http://www.w3.org/2001/XMLSchema";
//!     GrammarSet::from_xsd(format!(
//!         r#"<xs:schema xmlns:xs="{xs}"><xs:complexType name="T">{body}</xs:complexType></xs:schema>"#
//!     ).as_bytes())
//! };
//! assert!(schema(r#"<xs:attribute name="a" type="xs:int"/>"#).is_ok());
//! // Attributes of the xml prefix are declared in xml.xsd.
//! let err = schema(r#"<xs:attribute ref="xml:lang"/>"#).unwrap_err();
//! assert_eq!(err.kind(), ErrorKind::Schema);
//! // Derived content says what it derives from.
//! assert!(schema("<xs:simpleContent/>").is_err());
//! ```

use super::compile::Compiler;
use super::schema::{Decl, Kind};
use super::*;

/// Parts with this content and nothing else.
fn bare(content: Content) -> Parts {
    Parts { attrs: Vec::new(), wild: None, content, open: None, mixed: false }
}

/// The extension or restriction in a content element: whether it
/// extends, and its base.
fn derivation<'s>(
    content: Decl<'s>,
    neither: &'static str,
) -> Result<(Decl<'s>, bool, Name)> {
    let ext = content.child(&["extension"]);
    let x = ext
        .or_else(|| content.child(&["restriction"]))
        .ok_or_else(|| schema_err(neither))?;
    let base = x
        .qname("base")?
        .ok_or_else(|| schema_err("a derivation without a base"))?;
    Ok((x, ext.is_some(), base))
}

impl<'s> Compiler<'s> {
    /// The type grammar a QName names, reserved now and built later.
    pub(super) fn named_type(&mut self, name: &Name) -> Result<TypeId> {
        // XMLSchema.xsd declares types of its own in the XSD namespace
        // (`xs:openAttrs`); the built-in types come first.
        if name.0 == XS {
            self.base.add_1_1(&mut self.b, &name.1);
            if let Some(t) = self.base.types.get(name.1.as_str()) {
                return Ok(*t);
            }
        }
        let decl = self.index.get(
            Kind::Type,
            name,
            "a reference to an undeclared type",
        )?;
        Ok(self.type_of(decl, Some(name)))
    }

    /// The type grammar of a definition, with its name when it is
    /// global.
    pub(super) fn type_of(
        &mut self,
        decl: Decl<'s>,
        name: Option<&Name>,
    ) -> TypeId {
        if let Some(t) = self.types.get(&decl.key()) {
            return *t;
        }
        let t = self.b.reserve_type(name.map(owned));
        self.types.insert(decl.key(), t);
        self.pending.push((decl, name.cloned(), t));
        t
    }

    /// The parts of the complex type a QName names.
    fn named_parts(&mut self, name: &Name) -> Result<Parts> {
        if name.0 == XS && name.1 == "anyType" {
            let any =
                Particle { term: Term::Any(Wild::Any), min: 0, max: None };
            return Ok(Parts {
                wild: Some(Wild::Any),
                mixed: true,
                ..bare(Content::Model(any))
            });
        }
        let decl = self.index.get(
            Kind::Type,
            name,
            "a reference to an undeclared type",
        )?;
        self.parts_of(decl)
    }

    /// The parts of a complex type, with what it derives from merged
    /// in.
    pub(super) fn parts_of(&mut self, decl: Decl<'s>) -> Result<Parts> {
        if let Some(p) = self.parts.get(&decl.key()) {
            return Ok(p.clone());
        }
        if !decl.is("complexType") {
            return Err(schema_err(
                "a simple type where a complex type is needed",
            ));
        }
        let p = self.guard(decl, "cyclic complex type derivation", |c| {
            c.build_parts(decl)
        })?;
        self.parts.insert(decl.key(), p.clone());
        Ok(p)
    }

    fn build_parts(&mut self, decl: Decl<'s>) -> Result<Parts> {
        let mut p = self.own_parts(decl)?;
        let apply = decl.attr("defaultAttributesApply");
        if apply.and_then(crate::lexical::parse_bool).is_none_or(|(b, _)| b) {
            if let Some(name) = decl.schema().qname("defaultAttributes")? {
                self.attribute_group(&name, &mut p)?;
            }
        }
        Ok(p)
    }

    fn own_parts(&mut self, decl: Decl<'s>) -> Result<Parts> {
        let mixed = decl.flag("mixed");
        if let Some(c) = decl.child(&["simpleContent"]) {
            return self.simple_content(c);
        }
        if let Some(c) = decl.child(&["complexContent"]) {
            return self.complex_content(c, mixed);
        }
        let own = self.model(decl)?.map_or(Content::Empty, Content::Model);
        let mut p = Parts { mixed, ..bare(own) };
        open_content(decl, &mut p);
        self.attributes(decl, &mut p, true)?;
        Ok(p)
    }

    fn simple_content(&mut self, content: Decl<'s>) -> Result<Parts> {
        let (x, ext, base) = derivation(
            content,
            "xs:simpleContent without extension or restriction",
        )?;
        let key = (Kind::Type, base);
        let user = self.index.0.get(&key);
        let is_simple = user.is_some_and(|d| d.is("simpleType"));
        let base = key.1;
        let mut p = if is_simple || base.0 == XS && base.1 != "anyType" {
            bare(Content::Simple(self.simple_named(&base)?))
        } else {
            self.named_parts(&base)?
        };
        let mut st = match p.content {
            Content::Simple(st) => st,
            _ => self.base.string,
        };
        if !ext {
            // A restriction: the base's simple type, or an inline one,
            // with this node's facets.
            let inner = x.child(&["simpleType"]);
            if let Some(inner) = inner {
                st = self.simple_type(inner, None)?;
            }
            let facet = |c: Decl<'_>| {
                !matches!(
                    c.local.as_str(),
                    "simpleType"
                        | "attribute"
                        | "attributeGroup"
                        | "anyAttribute"
                        | "assert"
                )
            };
            if inner.is_none() || x.xs().any(facet) {
                let info = self.restrict(st, x);
                let meta = self.restrict_meta(st, x);
                st = self.push_simple(None, info)?;
                self.b.set_simple_meta(st, meta);
            }
        }
        p.content = Content::Simple(st);
        p.mixed = false;
        self.attributes(x, &mut p, ext)?;
        Ok(p)
    }

    fn complex_content(
        &mut self,
        content: Decl<'s>,
        mixed: bool,
    ) -> Result<Parts> {
        let (x, ext, base) = derivation(
            content,
            "xs:complexContent without extension or restriction",
        )?;
        let mut p = self.named_parts(&base)?;
        let own = self.model(x)?;
        let mixed = match content.attr("mixed") {
            Some(_) => content.flag("mixed"),
            None => mixed,
        };
        // An extension that adds no content keeps its base's.
        p.mixed = mixed || (ext && own.is_none() && p.mixed);
        p.content = match (p.content, own) {
            // XSD 1.1: one xs:all of both.
            (
                Content::Model(Particle {
                    term: Term::All(mut items), ..
                }),
                Some(Particle { term: Term::All(own), min, max }),
            ) if ext => {
                items.extend(own);
                Content::Model(Particle { term: Term::All(items), min, max })
            }
            (Content::Model(b), Some(own)) if ext => {
                // One sequence, however long the chain of extensions.
                let term = match b {
                    Particle {
                        term: Term::Seq(mut items),
                        min: 1,
                        max: Some(1),
                    } => {
                        items.push(own);
                        Term::Seq(items)
                    }
                    b => Term::Seq(alloc::vec![b, own]),
                };
                Content::Model(Particle { term, min: 1, max: Some(1) })
            }
            (inherited, None) if ext => inherited,
            (_, own) => own.map_or(Content::Empty, Content::Model),
        };
        if !ext {
            p.wild = None;
            p.open = None;
        }
        open_content(x, &mut p);
        self.attributes(x, &mut p, ext)?;
        Ok(p)
    }

    /// Adds the attribute uses, groups and wildcard of `decl` to `p`.
    /// In a restriction (`ext` false) a use replaces the base's of the
    /// same name, and `use="prohibited"` removes it.
    fn attributes(
        &mut self,
        decl: Decl<'s>,
        p: &mut Parts,
        ext: bool,
    ) -> Result<()> {
        for c in decl.xs() {
            match c.local.as_str() {
                "attribute" => {
                    let (name, ty) = self.attribute_decl(c)?;
                    p.attrs.retain(|a| a.name != name);
                    if c.attr("use") != Some("prohibited") {
                        let required = c.attr("use") == Some("required");
                        p.attrs.push(AttrUse { name, ty, required });
                    }
                }
                "attributeGroup" => {
                    let name = c.qname("ref")?.ok_or_else(|| {
                        schema_err("xs:attributeGroup without ref")
                    })?;
                    self.attribute_group(&name, p)?;
                }
                "anyAttribute" => {
                    let own = wildcard(c);
                    p.wild = Some(match p.wild.take() {
                        Some(inherited) if ext => union_wild(inherited, own),
                        _ => own,
                    });
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn attribute_group(&mut self, name: &Name, p: &mut Parts) -> Result<()> {
        let g = self.index.get(
            Kind::AttributeGroup,
            name,
            "a reference to an undeclared attribute group",
        )?;
        self.guard(g, "cyclic attributeGroup definition", |this| {
            this.attributes(g, p, true)
        })
    }

    /// The name and type of an attribute declaration or reference.
    fn attribute_decl(
        &mut self,
        c: Decl<'s>,
    ) -> Result<(OwnedName, SimpleTypeId)> {
        let (decl, name) = match c.qname("ref")? {
            Some(name) => {
                let undeclared = if name.0 == XML_NS {
                    "xml: attributes need the xml.xsd document"
                } else {
                    "a reference to an undeclared attribute"
                };
                let g = self.index.get(Kind::Attribute, &name, undeclared)?;
                (g, owned(&name))
            }
            None => {
                let name = c.local_name(
                    "attributeFormDefault",
                    "xs:attribute without name or ref",
                )?;
                (c, name)
            }
        };
        let ty = self.simple_ref(decl, "type")?.unwrap_or(self.base.string);
        Ok((name, ty))
    }
}

/// Adds the open content of `decl`, or the schema's default, to what
/// `p` has from its base (XSD 1.1 Part 1, 3.4.2.3.3).
fn open_content(decl: Decl<'_>, p: &mut Parts) {
    let empty = !p.mixed
        && p.open.is_none()
        && match &p.content {
            Content::Model(m) => {
                m.max == Some(0)
                    || matches!(&m.term, Term::Seq(items) | Term::Choice(items)
                        | Term::All(items) if items.is_empty())
            }
            _ => true,
        };
    let own = decl.child(&["openContent"]).or_else(|| {
        let default = decl.schema().child(&["defaultOpenContent"])?;
        (!empty || default.flag("appliesToEmpty")).then_some(default)
    });
    // `mode="none"` has no wildcard, and keeps the base's.
    let Some((own, any)) = own.and_then(|o| Some((o, o.child(&["any"])?)))
    else {
        return;
    };
    let wild = match p.open.take() {
        Some(base) => union_wild(base.wild, wildcard(any)),
        None => wildcard(any),
    };
    let interleave = own.attr("mode") != Some("suffix");
    p.open = Some(Open { wild, interleave });
}

fn union_wild(a: Wild, b: Wild) -> Wild {
    match (a, b) {
        (Wild::List(mut x), Wild::List(y)) => {
            x.extend(y);
            x.sort();
            x.dedup();
            Wild::List(x)
        }
        _ => Wild::Any,
    }
}
