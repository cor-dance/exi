// src/xsd/model.rs
//
// Content models
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Content models: the particles of a complex type, and the elements
//! they accept.
//!
//! ```
//! use exi::{ErrorKind, grammar::GrammarSet};
//! let schema = |body: &str| {
//!     let xs = "http://www.w3.org/2001/XMLSchema";
//!     GrammarSet::from_xsd(format!(r#"<xs:schema xmlns:xs="{xs}">{body}</xs:schema>"#).as_bytes())
//! };
//! let group = |inner: &str| format!(
//!     r#"<xs:group name="g"><xs:sequence>{inner}</xs:sequence></xs:group>
//!        <xs:complexType name="T"><xs:group ref="g" maxOccurs="2"/></xs:complexType>"#
//! );
//! assert!(schema(&group(r#"<xs:element name="a"/>"#)).is_ok());
//! // A group cannot hold itself.
//! let err = schema(&group(r#"<xs:group ref="g"/>"#)).unwrap_err();
//! assert_eq!(err.kind(), ErrorKind::Schema);
//! ```

use super::compile::Compiler;
use super::schema::{Decl, Kind};
use super::*;

/// The namespaces an `xs:any` or `xs:anyAttribute` accepts.
pub(super) fn wildcard(c: Decl<'_>) -> Wild {
    match c.attr("namespace").map(str::trim).unwrap_or("##any") {
        "##any" | "##other" => Wild::Any,
        list => {
            // SE(uri:*) codes follow schema order. AT(uri:*) codes are
            // sorted separately in sort_prods.
            let mut seen = BTreeSet::new();
            let uris = list.split_whitespace().map(|u| match u {
                "##local" => "",
                "##targetNamespace" => c.tns(),
                u => u,
            });
            Wild::List(
                uris.filter(|u| seen.insert(*u)).map(String::from).collect(),
            )
        }
    }
}

impl<'s> Compiler<'s> {
    /// The content model particle of a complex type or derivation node.
    pub(super) fn model(
        &mut self,
        decl: Decl<'s>,
    ) -> Result<Option<Particle>> {
        decl.child(&["sequence", "choice", "all", "group"])
            .map(|c| self.particle(c))
            .transpose()
    }

    fn particle(&mut self, c: Decl<'s>) -> Result<Particle> {
        let (min, max) = c.occurs()?;
        let term = match c.local.as_str() {
            "element" => Term::Elem(self.element_particle(c)?),
            "any" => Term::Any(wildcard(c)),
            "group" => self.group(c)?,
            kind => {
                let mut items = Vec::new();
                for x in c.xs() {
                    if matches!(
                        x.local.as_str(),
                        "element" | "any" | "group" | "sequence" | "choice"
                    ) {
                        items.push(self.deeper(|this| this.particle(x))?);
                    }
                }
                match kind {
                    "sequence" => Term::Seq(items),
                    "choice" => Term::Choice(items),
                    _ => Term::All(items),
                }
            }
        };
        Ok(Particle { term, min, max })
    }

    /// The model of the group a reference names. The occurrences are
    /// the reference's.
    fn group(&mut self, c: Decl<'s>) -> Result<Term> {
        let name = c
            .qname("ref")?
            .ok_or_else(|| schema_err("xs:group without ref"))?;
        let g = self.index.get(
            Kind::Group,
            &name,
            "a reference to an undeclared group",
        )?;
        let inner = g
            .child(&["sequence", "choice", "all"])
            .ok_or_else(|| schema_err("xs:group without a model group"))?;
        let p = self.guard(g, "cyclic group definition", |this| {
            this.particle(inner)
        })?;
        Ok(p.term)
    }

    /// The elements an element particle accepts: itself and its
    /// substitution group.
    fn element_particle(
        &mut self,
        c: Decl<'s>,
    ) -> Result<Vec<(ElementId, OwnedName)>> {
        let Some(name) = c.qname("ref")? else {
            let name = c.local_name(
                "elementFormDefault",
                "xs:element without name or ref",
            )?;
            let e = self.element(c, name.clone())?;
            return Ok(alloc::vec![(e, name)]);
        };
        let mut names = alloc::vec![name];
        // Substitution group members, transitively.
        let mut i = 0;
        while let Some(head) = names.get(i).cloned() {
            for ((kind, name), member) in &self.index.0 {
                if *kind == Kind::Element
                    && member.qnames("substitutionGroup")?.contains(&head)
                    && !names.contains(name)
                {
                    names.push(name.clone());
                }
            }
            i += 1;
        }
        names.sort_by(|a, b| (&a.1, &a.0).cmp(&(&b.1, &b.0)));
        names.iter().map(|n| Ok((self.global_element(n)?, owned(n)))).collect()
    }

    pub(super) fn global_element(&mut self, name: &Name) -> Result<ElementId> {
        let decl = self.index.get(
            Kind::Element,
            name,
            "a reference to an undeclared element",
        )?;
        self.element(decl, owned(name))
    }

    fn element(
        &mut self,
        decl: Decl<'s>,
        name: OwnedName,
    ) -> Result<ElementId> {
        if let Some(e) = self.elements.get(&decl.key()) {
            return Ok(*e);
        }
        let ty = self.element_type(decl)?;
        let nillable = decl.flag("nillable");
        let e = self.b.element(name, ty, nillable);
        self.elements.insert(decl.key(), e);
        Ok(e)
    }

    /// An element's type: its type attribute, an inline type, the type
    /// of its first substitution group head, or anyType.
    fn element_type(&mut self, decl: Decl<'s>) -> Result<TypeId> {
        if let Some(name) = decl.qname("type")? {
            return self.named_type(&name);
        }
        if let Some(inline) = decl.child(&["complexType", "simpleType"]) {
            return Ok(self.type_of(inline, None));
        }
        let heads = decl.qnames("substitutionGroup")?;
        let Some(head) = heads.first() else {
            return Ok(self.base.any_type);
        };
        let head = self.index.get(
            Kind::Element,
            head,
            "a substitution group head that is not declared",
        )?;
        self.guard(decl, "cyclic substitutionGroup definition", |this| {
            this.element_type(head)
        })
    }
}
