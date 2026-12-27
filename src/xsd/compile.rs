// src/xsd/compile.rs
//
// Schema components to grammars
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Turns a schema's components into grammars. Each type grammar is
//! reserved where it is first named and built at the end, so a type may
//! contain elements of its own type. A definition made of itself is an
//! error:
//!
//! ```
//! use exi::{ErrorKind, grammar::GrammarSet};
//! let schema = |body: &str| {
//!     let xs = "http://www.w3.org/2001/XMLSchema";
//!     GrammarSet::from_xsd(format!(r#"<xs:schema xmlns:xs="{xs}">{body}</xs:schema>"#).as_bytes())
//! };
//! let tree = r#"<xs:complexType name="Tree"><xs:sequence>
//!   <xs:element name="leaf" type="Tree" minOccurs="0"/>
//! </xs:sequence></xs:complexType>"#;
//! assert!(schema(tree).is_ok());
//!
//! let cyclic = r#"<xs:simpleType name="A"><xs:restriction base="A"/></xs:simpleType>"#;
//! assert_eq!(schema(cyclic).unwrap_err().kind(), ErrorKind::Schema);
//! ```

use super::schema::{Decl, Doc, Index, Kind};
use super::*;

/// How deep definitions may hold or derive from others. A reference
/// takes no room in the schema, so `max_depth` does not limit these.
const MAX_DEPTH: usize = 128;

pub(super) struct Compiler<'s> {
    pub(super) index: &'s Index<'s>,
    pub(super) b: GrammarBuilder,
    pub(super) base: Builtins,
    max_states: usize,
    // What the schema defines, by `Decl::key`.
    pub(super) simple: BTreeMap<usize, SimpleTypeId>,
    pub(super) types: BTreeMap<usize, TypeId>,
    pub(super) parts: BTreeMap<usize, Parts>,
    pub(super) elements: BTreeMap<usize, ElementId>,
    /// Types reserved and not built, with the names of global ones.
    pub(super) pending: Vec<(Decl<'s>, Option<Name>, TypeId)>,
    /// Definitions being read.
    visiting: BTreeSet<usize>,
    /// Definitions and model groups open now.
    depth: usize,
}

impl<'s> Compiler<'s> {
    pub(super) fn new(index: &'s Index<'s>, max_states: usize) -> Self {
        let mut b = GrammarSet::builder();
        Compiler {
            index,
            base: Builtins::new(&mut b),
            b,
            max_states,
            simple: BTreeMap::new(),
            types: BTreeMap::new(),
            parts: BTreeMap::new(),
            elements: BTreeMap::new(),
            pending: Vec::new(),
            visiting: BTreeSet::new(),
            depth: 0,
        }
    }

    pub(super) fn run(mut self, docs: &[Doc]) -> Result<GrammarSet> {
        let index = self.index;
        for ((kind, name), decl) in &index.0 {
            match kind {
                Kind::Element => {
                    let e = self.global_element(name)?;
                    self.b.global(e);
                    if let Some(head_name) =
                        decl.qname("substitutionGroup")?
                    {
                        if let Ok(head) = self.global_element(&head_name) {
                            self.b.substitutes(e, head);
                        }
                    }
                }
                Kind::Type => {
                    self.named_type(name)?;
                }
                Kind::Attribute => {
                    let ty = self.simple_ref(*decl, "type")?;
                    let ty = ty.unwrap_or(self.base.string);
                    self.b.attribute(owned(name), ty);
                }
                Kind::Group | Kind::AttributeGroup => {}
            }
        }
        for d in docs {
            self.b.uri(&d.tns);
        }
        // Derivations among named user types: what makes a type
        // castable.
        for ((kind, name), decl) in &index.0 {
            if *kind != Kind::Type {
                continue;
            }
            let t = self.named_type(name)?;
            let base = match base_of(*decl)? {
                Some(base) => self.named_type(&base)?,
                None => self.base.any_type,
            };
            self.b.derives(t, base);
        }
        while let Some((decl, name, t)) = self.pending.pop() {
            let states = self.states_of(decl, name.as_ref(), t)?;
            self.b.set_states(t, states);
        }
        self.b.build()
    }

    /// The states of a reserved type.
    fn states_of(
        &mut self,
        decl: Decl<'s>,
        name: Option<&Name>,
        t: TypeId,
    ) -> Result<Vec<Vec<Prod>>> {
        if !decl.is("simpleType") {
            let parts = self.parts_of(decl)?;
            if name.is_none() {
                let base = match base_of(decl)? {
                    Some(base) => self.named_type(&base)?,
                    None => self.base.any_type,
                };
                self.b.set_base(t, base);
            }
            return assemble(&parts, self.base.string, self.max_states);
        }
        let st = self.simple_type(decl, name)?;
        // Anonymous restrictions of unions also admit xsi:type.
        if self.info(st).union {
            self.b.castable(t);
        }
        Ok(simple_states(st))
    }

    /// Reads a definition with `f`, unless it is being read already.
    pub(super) fn guard<T>(
        &mut self,
        decl: Decl<'s>,
        cyclic: &'static str,
        f: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        if !self.visiting.insert(decl.key()) {
            return Err(schema_err(cyclic));
        }
        let res = self.deeper(f);
        self.visiting.remove(&decl.key());
        res
    }

    /// Runs `f` one level down, or fails with `ErrorKind::Limit`.
    pub(super) fn deeper<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        if self.depth == MAX_DEPTH {
            return Err(Error::new(
                ErrorKind::Limit,
                "schema definitions nested too deep",
            ));
        }
        self.depth += 1;
        let res = f(self);
        self.depth -= 1;
        res
    }
}

/// The named base a type definition derives from; lists and unions
/// derive from anySimpleType; a complex type with neither content
/// element derives from anyType (`None`).
fn base_of(decl: Decl<'_>) -> Result<Option<Name>> {
    if decl.is("simpleType") {
        let named = match decl.child(&["restriction"]) {
            Some(r) => r.qname("base")?,
            None => None,
        };
        return Ok(named.or_else(|| Some((XS.into(), "anySimpleType".into()))));
    }
    for content in ["simpleContent", "complexContent"] {
        for by in ["extension", "restriction"] {
            let derived = decl.child(&[content]).and_then(|c| c.child(&[by]));
            if let Some(d) = derived {
                return d.qname("base");
            }
        }
    }
    Ok(None)
}
