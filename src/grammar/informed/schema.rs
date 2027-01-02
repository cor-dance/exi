// src/grammar/informed/schema.rs
//
// The built grammars
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! The built form, used by readers and writers.

use alloc::borrow::Cow;

use super::*;

/// Part of a schema: made when the schema is built, or constant data
/// in Rust made from an `.exig` file.
pub type Table<T> = Cow<'static, [T]>;

/// A production with its terminal resolved to fixed name numbers.
#[derive(Clone, Debug)]
pub struct IProd {
    pub(crate) term: Terminal,
    pub(crate) next: u32,
    /// The value's type: AT(name) and CH.
    pub(crate) ty: Option<SimpleTypeId>,
    /// The element: SE(name).
    pub(crate) elem: Option<ElementId>,
}

#[derive(Clone, Debug)]
pub struct TypeDef {
    pub name: Option<OwnedName>,
    /// The productions of every state, one state after the other.
    pub prods: Table<IProd>,
    /// Where each state ends in `prods`.
    pub ends: Table<u32>,
    pub content: u32,
    pub castable: bool,
    /// Named types derived from this one (itself included). `.exig`
    /// keeps them; `xsi:type` may name any type (EXI §8.5.4.4.2).
    #[cfg_attr(not(feature = "exig"), allow(dead_code))]
    pub casts: Table<TypeId>,
    /// The base of an anonymous complex type. `.exig` does not keep it.
    pub base: Option<TypeId>,
}

/// The content of a type with none: EE alone (EXI 8.5.4.1.3.2).
static NO_CONTENT: [IProd; 1] =
    [IProd { term: Terminal::EE, next: 0, ty: None, elem: None }];

impl TypeDef {
    /// The productions of `state`. A type whose states all take
    /// attributes has `content` one past them, and `.exig` keeps no
    /// state for its content: that state is EE alone. Content that is
    /// not declared moves there in streams that are not strict.
    pub fn state(&self, state: u32) -> &[IProd] {
        let i = state as usize;
        let Some(&end) = self.ends.get(i) else { return &NO_CONTENT };
        let start = if i == 0 { 0 } else { self.ends[i - 1] };
        &self.prods[start as usize..end as usize]
    }

    /// Every state, in order.
    pub fn states(&self) -> impl ExactSizeIterator<Item = &[IProd]> {
        (0..self.ends.len() as u32).map(|i| self.state(i))
    }

    /// `states` as `prods` and `ends`.
    pub fn flat(states: Vec<Vec<IProd>>) -> (Table<IProd>, Table<u32>) {
        let mut end = 0;
        let ends = states.iter().map(|st| {
            end += st.len() as u32;
            end
        });
        let ends = ends.collect();
        (states.into_iter().flatten().collect(), ends)
    }
}

#[derive(Clone, Debug)]
pub struct ElemDef {
    pub name: OwnedName,
    pub id: NameId,
    pub ty: TypeId,
    pub nillable: bool,
}

impl WhiteSpace {
    pub(crate) fn apply(self, s: &str) -> Cow<'_, str> {
        const BREAKS: [char; 3] = ['\t', '\n', '\r'];
        match self {
            Self::Replace if s.contains(BREAKS) => {
                s.replace(BREAKS, " ").into()
            }
            Self::Collapse
                if s.contains(BREAKS)
                    || s.starts_with(' ')
                    || s.ends_with(' ')
                    || s.contains("  ") =>
            {
                let words: Vec<&str> = crate::lexical::list_items(s).collect();
                words.join(" ").into()
            }
            _ => s.into(),
        }
    }
}

/// Validation-only metadata for a simple type (not used by the EXI wire
/// codec).
#[derive(Clone, Debug, Default)]
pub struct SimpleMeta {
    pub base: Option<SimpleTypeId>,
    pub union_members: Vec<SimpleTypeId>,
    pub length: Option<usize>,
    pub min_length: Option<usize>,
    pub max_length: Option<usize>,
    pub min_int: Option<i128>,
    pub max_int: Option<i128>,
    pub min_inclusive: Option<f64>,
    pub max_inclusive: Option<f64>,
    pub min_exclusive: Option<f64>,
    pub max_exclusive: Option<f64>,
    pub enumerations: Vec<Box<str>>,
    /// Whether a time zone is required (`true`) or prohibited.
    pub timezone: Option<bool>,
}

#[derive(Clone, Debug)]
pub struct Schema {
    pub simple: Table<Representation>,
    /// What [`white_space`](Self::white_space) gives for the types the
    /// builder takes it for; `Preserve` for the others.
    pub white_space: Table<WhiteSpace>,
    pub simple_names: Table<Option<OwnedName>>,
    pub simple_meta: Table<Option<Box<SimpleMeta>>>,
    pub types: Table<TypeDef>,
    pub elements: Table<ElemDef>,
    /// Global declarations, sorted by local name then URI.
    pub globals: Table<ElementId>,
    /// Every declared name for the fragment grammar, sorted (EXI
    /// §8.5.2).
    pub fragment: Table<ElementId>,
    /// The element fragment grammar's type (EXI §8.5.3), when a name
    /// needs it, and the declarations it adds. Building the set makes
    /// them, so `.exig` leaves them out.
    #[cfg_attr(not(feature = "exig"), allow(dead_code))]
    pub relaxed: Option<TypeId>,
    pub closed: bool,
    /// No names but those of the built-in types: what `schemaId` ""
    /// stands for.
    pub builtin_only: bool,
    /// Global attribute declarations, sorted by name: the type of an
    /// attribute AT(\*) matches (EXI §8.5.4.4.1).
    pub attributes: Table<(NameId, SimpleTypeId)>,
    /// Substitution group edges `(member, head)`.
    pub substitutions: Table<(ElementId, ElementId)>,
}

/// Whether values are Strings, or enumerated Strings: the types whose
/// `whiteSpace` their representation does not say.
pub(super) fn is_text<'a>(
    rep: &Representation,
    of: impl Fn(SimpleTypeId) -> &'a Representation,
) -> bool {
    match rep {
        Representation::String { .. } => true,
        Representation::Enumeration { base, .. } => {
            matches!(of(*base), Representation::String { .. })
        }
        _ => false,
    }
}

impl Schema {
    pub fn rep(&self, t: SimpleTypeId) -> &Representation {
        &self.simple[t.0 as usize]
    }
    pub fn simple_name(&self, t: SimpleTypeId) -> Option<&OwnedName> {
        self.simple_names.get(t.0 as usize).and_then(Option::as_ref)
    }
    pub fn simple_meta(&self, t: SimpleTypeId) -> Option<&SimpleMeta> {
        self.simple_meta.get(t.0 as usize).and_then(Option::as_deref)
    }
    /// The `whiteSpace` facet of a simple type. All but strings and
    /// their enumerations collapse (XML Schema Part 2 §4.3.6).
    pub fn white_space(&self, t: SimpleTypeId) -> WhiteSpace {
        #[cfg(feature = "exi2")]
        if let Representation::Sensitive(t) = self.rep(t) {
            return self.white_space(*t);
        }
        // Their members and pieces decide.
        #[cfg(feature = "exi2")]
        if matches!(
            self.rep(t),
            Representation::Pieces(_) | Representation::Union(_)
        ) {
            return WhiteSpace::Preserve;
        }
        match is_text(self.rep(t), |t| self.rep(t)) {
            true => self.white_space[t.0 as usize],
            false => WhiteSpace::Collapse,
        }
    }
    pub fn simple_named(
        &self,
        uri: &str,
        local: &str,
    ) -> Option<SimpleTypeId> {
        self.simple_names
            .iter()
            .position(|n| {
                n.as_ref().is_some_and(|n| n.as_name().is(uri, local))
            })
            .map(|i| SimpleTypeId(i as u32))
    }
    pub fn derives_from(&self, sub: TypeId, base: TypeId) -> bool {
        sub == base || self.ty(base).casts.contains(&sub)
    }
    /// What elements of a type contain. Only a type with simple content
    /// starts its content with a value and nothing else: mixed content
    /// can also end there or go on with an element.
    pub fn content(&self, t: TypeId) -> Option<TypeContent> {
        let def = self.types.get(t.0 as usize)?;
        let ch = |p: &IProd| p.term == Terminal::CH;
        Some(match def.state(def.content) {
            [p] if ch(p) && p.ty.is_some() => TypeContent::Simple(p.ty?),
            [p] if p.term == Terminal::EE => TypeContent::Empty,
            prods if prods.iter().any(ch) => TypeContent::Mixed,
            _ => TypeContent::ElementOnly,
        })
    }
    /// The type `t` derives from. For a named type, that is the type
    /// with the fewest casts of those that may be cast to it.
    pub fn base(&self, t: TypeId) -> Option<TypeId> {
        let def = self.types.get(t.0 as usize)?;
        if def.name.is_none() {
            return def.base;
        }
        (self.types.iter().enumerate())
            .map(|(i, base)| (TypeId(i as u32), base))
            .filter(|(b, base)| {
                *b != t && base.name.is_some() && base.casts.contains(&t)
            })
            .min_by_key(|(_, base)| base.casts.len())
            .map(|(b, _)| b)
    }
    pub fn ty(&self, t: TypeId) -> &TypeDef {
        &self.types[t.0 as usize]
    }
    pub fn elem(&self, e: ElementId) -> &ElemDef {
        &self.elements[e.0 as usize]
    }
    /// A global declaration with this name.
    pub fn global_named(&self, id: NameId) -> Option<ElementId> {
        self.globals.iter().copied().find(|e| self.elem(*e).id == id)
    }
    /// The type of the global attribute declaration named `id`.
    pub fn global_attribute(&self, id: NameId) -> Option<SimpleTypeId> {
        let i = self.attributes.binary_search_by_key(&id, |a| a.0).ok()?;
        Some(self.attributes[i].1)
    }
    /// A named type, by its name.
    pub fn type_named(&self, uri: &str, local: &str) -> Option<TypeId> {
        self.types
            .iter()
            .position(|t| {
                t.name.as_ref().is_some_and(|n| n.as_name().is(uri, local))
            })
            .map(|i| TypeId(i as u32))
    }
}
