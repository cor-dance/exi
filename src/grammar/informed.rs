// src/grammar/informed.rs
//
// Schema-informed grammars
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! A schema compiler (or a `.exig` file, later) produces these;
//! [`GrammarBuilder`] builds them in code, which is how this skeleton's
//! tests make them. The engine never derives a grammar from a schema
//! itself: it is given the derived states, with their productions in
//! event-code order.
//!
//! # Parts
//!
//! | Part | Is |
//! |---|---|
//! | Simple type | how a value is coded: a [`Representation`] |
//! | Type grammar | numbered states, each a list of productions in code order; state 0 is the start. A type's `content` index is the first state with no AT production: states before it hold the attributes |
//! | Element declaration | a name, its type, and whether it is nillable |
//! | Global elements | the declarations that may be a document's root |
//!
//! # Production order within a state
//!
//! A state's productions get codes `0, 1, 2, …` in the order listed,
//! and that order must be:
//!
//! 1. AT(name) productions, sorted by local name, then URI;
//! 2. AT(uri:\*) productions, sorted by URI;
//! 3. AT(\*), at most one;
//! 4. SE(name) productions, in schema order (the order the schema
//!    compiler gives);
//! 5. SE(uri:\*) productions, in schema order;
//! 6. SE(\*), at most one;
//! 7. EE, at most one;
//! 8. CH, at most one.
//!
//! No two productions of a state may have the same terminal: the
//! grammar would then not say which one an event is.
//! [`GrammarBuilder::build`] checks all of this.
//!
//! # The document grammar
//!
//! | State | Productions, in code order |
//! |---|---|
//! | Document | SD → DocContent |
//! | DocContent | SE(G₀) … SE(Gₙ₋₁) → DocEnd, sorted by local name then URI; then SE(\*) → DocEnd; then (second level, when kept) DT, CM, PI |
//! | DocEnd | ED; then (second level, when kept) CM, PI |
//!
//! where G₀ … Gₙ₋₁ are the global elements. An SE(\*) at the top of a
//! strict stream uses a built-in element grammar for its element (to be
//! confirmed against a fixture).
//!
//! The fragment grammar of a schema-informed stream (option `fragment`)
//! lists every declared element name, global and local, in the same
//! sorted order, then SE(\*), then ED. When one name has declarations
//! with different types or nillability, it uses the element fragment
//! grammar instead (`informed/fragment.rs`).
//!
//! # What strict adds
//!
//! Under `strict`, state 0 of an element's grammar gains, as
//! second-level codes after its declared productions (first part `n`,
//! the number of declared productions in state 0):
//!
//! | Production | Code | When |
//! |---|---|---|
//! | AT(xsi:type) → state 0, then the named type's grammar | n.0 | the element's type has named sub-types or is a union (`castable`) |
//! | AT(xsi:nil) → state 0, then TypeEmpty when the value is true | n.0, or n.1 after AT(xsi:type) | the element is nillable |
//!
//! Only one of the two may appear on one element, and before any other
//! attribute. The value of `xsi:type` is a name (URI, local name); the
//! grammar then continues with that type's grammar from its state 0.
//! The value of `xsi:nil` is a Boolean.
//!
//! **TypeEmpty** keeps the attribute productions and replaces the
//! content choices with EE. Required attributes must still precede EE
//! (see the `nil-required` fixtures).
//!
//! Without `strict`, EXI adds undeclared productions to every state
//! (EXI §8.5.4.4); the reader and writer add them to the code tables.
//!
//! # Values
//!
//! An AT(name) production carries the attribute's simple type; a CH
//! production the element's. An attribute AT(\*) or AT(uri:\*) matches
//! takes the type of the global attribute declaration of its name, if
//! any (EXI §8.5.4.4.1). The value is coded by the type's
//! [`Representation`] ([`crate::coding::datatypes`]), in
//! `Channel::Value(name)`. String values use the session's value
//! tables; no other representation does. With `Preserve.lexicalValues`
//! every value is coded as a String instead.

mod build;
mod check;
mod fragment;
mod minimize;
pub(super) mod schema;

use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::cmp::Ordering;

use crate::grammar::{GrammarSet, Terminal};
use crate::tables::InitialEntries;
use crate::value::{BinaryKind, DateTimeKind};
use crate::{Error, ErrorKind, NameId, OwnedName, Result};

use check::{check_nesting, check_rep, check_state};
use fragment::fragment;
use minimize::minimize;
use schema::is_text;
pub(crate) use schema::{ElemDef, IProd, Schema, SimpleMeta, TypeDef};

pub(super) fn schema_err(detail: &'static str) -> Error {
    Error::new(ErrorKind::Schema, detail)
}

/// The `whiteSpace` facet (XML Schema Part 2 §4.3.6): what happens to
/// white space in a value before it is checked, and in Canonical EXI
/// before it is written. A restriction can only move it down this list.
///
/// ```
/// use exi::grammar::informed::WhiteSpace;
/// assert_eq!(WhiteSpace::default(), WhiteSpace::Preserve);
/// assert!(WhiteSpace::Replace < WhiteSpace::Collapse);
/// ```
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum WhiteSpace {
    /// Nothing changes.
    #[default]
    Preserve,
    /// Each tab, line feed and carriage return becomes a space.
    Replace,
    /// Then runs of spaces become one, and none stay at the ends.
    Collapse,
}

/// Index of a simple type in its grammar set.
///
/// ```
/// use exi::grammar::{GrammarSet, informed::{Representation, SimpleTypeId}};
/// let mut b = GrammarSet::builder();
/// assert_eq!(b.simple_type(None, Representation::Decimal), SimpleTypeId::first());
/// ```
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SimpleTypeId(pub(crate) u32);
/// Index of a type (and its grammar) in its grammar set.
///
/// ```
/// use exi::grammar::GrammarSet;
/// let mut b = GrammarSet::builder();
/// let (first, second) = (b.empty_type(None), b.empty_type(None));
/// assert!(first < second);
/// ```
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TypeId(pub(crate) u32);
/// What the elements of a type contain: the {variety} of its content
/// type (XSD 1.1 Part 1 §3.4.1).
///
/// ```
/// use exi::grammar::{GrammarSet, informed::TypeContent};
/// let mut b = GrammarSet::builder();
/// let ty = b.empty_type(None);
/// assert_eq!(b.build()?.type_content(ty), Some(TypeContent::Empty));
/// # Ok::<(), exi::Error>(())
/// ```
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TypeContent {
    /// Nothing.
    Empty,
    /// A value of this type, and no elements.
    Simple(SimpleTypeId),
    /// Elements. Text between them is white space without meaning.
    ElementOnly,
    /// Elements and text.
    Mixed,
}
/// Index of an element declaration in its grammar set.
///
/// ```
/// use exi::{OwnedName, grammar::{GrammarSet, informed::ElementId}};
/// let mut b = GrammarSet::builder();
/// let empty = b.empty_type(None);
/// let br: ElementId = b.element(OwnedName::new("", "br"), empty, false);
/// b.global(br);
/// assert_eq!(b.build()?.stats().element_declarations, 1);
/// # Ok::<(), exi::Error>(())
/// ```
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ElementId(pub(crate) u32);

/// How an Integer type is coded.
///
/// ```
/// use exi::grammar::{GrammarSet, informed::{IntegerRep, Representation}};
/// let build = |max| {
///     let mut b = GrammarSet::builder();
///     let rep = IntegerRep::Bounded { min: 0, max };
///     b.simple_type(None, Representation::Integer(rep));
///     b.build()
/// };
/// assert!(build(4095).is_ok());
/// assert!(build(4096).is_err());                  // too many values: use Unsigned
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum IntegerRep {
    /// Sign and magnitude.
    Signed,
    /// The type's minimum is 0 or more: an Unsigned Integer.
    Unsigned,
    /// `max − min + 1 ≤ 4096`: an n-bit offset from `min`.
    Bounded { min: i64, max: i64 },
}

/// How a simple type's values are coded (see
/// [`crate::coding::datatypes`]).
///
/// ```
/// use exi::grammar::{GrammarSet, informed::Representation};
/// let mut b = GrammarSet::builder();
/// let base = b.simple_type(None, Representation::String { charset: None });
/// let values = ["red", "green"].map(Into::into).to_vec();
/// b.simple_type(None, Representation::Enumeration { values: values.into(), base });
/// assert_eq!(b.build()?.stats().simple_types, 2);
/// # Ok::<(), exi::Error>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Representation {
    /// `charset`: a restricted character set, sorted, 1 to 255 members.
    String {
        charset: Option<Cow<'static, [char]>>,
    },
    /// `pattern`: the type has a pattern facet (2-bit form).
    Boolean {
        pattern: bool,
    },
    Integer(IntegerRep),
    Decimal,
    Float,
    Binary(BinaryKind),
    DateTime(DateTimeKind),
    List(SimpleTypeId),
    /// The values in the type's order; ordinals index this list. `base`
    /// codes them when `Preserve.lexicalValues` is off and a value is
    /// not in the list (it is not encodable under strict).
    Enumeration {
        values: Cow<'static, [Cow<'static, str>]>,
        base: SimpleTypeId,
    },
    /// EXI 2 preview: a decimal as one integer and its number of
    /// decimal places, at most `places`. Without `signed` there are no
    /// negative ones.
    #[cfg(feature = "exi2")]
    Number {
        places: u32,
        signed: bool,
    },
    /// EXI 2 preview: text in typed pieces.
    #[cfg(feature = "exi2")]
    Pieces(Pieces),
    /// EXI 2 preview: the first member that takes the value codes it.
    #[cfg(feature = "exi2")]
    Union(Vec<SimpleTypeId>),
    /// EXI 2 preview: a string or binary value that the string tables
    /// never hold, and that is masked. [`exi2`](crate::exi2) says how.
    #[cfg(feature = "exi2")]
    Sensitive(SimpleTypeId),
}

/// Text in typed pieces, from state 0 to an end (EXI 2 preview).
///
/// ```
/// use exi::grammar::{GrammarSet, informed::{Piece, Pieces, Representation}};
/// let mut b = GrammarSet::builder();
/// let ty = b.simple_type(None, Representation::Number { places: 2, signed: true });
/// // One state: numbers, until the end.
/// let states = vec![vec![Piece::Value { ty, next: 0 }, Piece::End]];
/// b.simple_type(None, Representation::Pieces(Pieces { exact: true, tokens: false, states }));
/// assert_eq!(b.build()?.stats().simple_types, 2);
/// # Ok::<(), exi::Error>(())
/// ```
#[cfg(feature = "exi2")]
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Pieces {
    /// Whether only the numbers that come back as they were spelled are
    /// numbers. The others are text.
    pub exact: bool,
    /// Whether each value runs up to the next text of the state after
    /// it, whatever its type. A state with a value then has nothing
    /// else, the state after it has none, and no text is empty.
    pub tokens: bool,
    /// What may come next in each state: each text once at most, one
    /// [`Number`](Representation::Number), one other type and one end.
    /// Every state has a way to an end.
    pub states: Vec<Vec<Piece>>,
}

/// What may come next in [`Pieces`]. `next` is the state after it.
///
/// ```
/// use exi::grammar::informed::Piece;
/// assert_ne!(Piece::Text { text: "M ".into(), next: 1 }, Piece::End);
/// ```
#[cfg(feature = "exi2")]
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Piece {
    /// This text, as it is. It goes before a type that takes it too.
    Text {
        text: Box<str>,
        next: u32,
    },
    /// A value of a simple type. One space between two numbers is not
    /// written.
    Value {
        ty: SimpleTypeId,
        next: u32,
    },
    End,
}

impl Representation {
    /// The simple types this one refers to.
    pub(crate) fn refs(&self) -> Vec<SimpleTypeId> {
        let mut out = Vec::new();
        self.clone().renumber(|t| {
            out.push(t);
            t
        });
        out
    }

    /// This one with each simple type it refers to replaced.
    pub(crate) fn renumber(
        mut self,
        mut f: impl FnMut(SimpleTypeId) -> SimpleTypeId,
    ) -> Representation {
        match &mut self {
            Self::List(t) | Self::Enumeration { base: t, .. } => *t = f(*t),
            #[cfg(feature = "exi2")]
            Self::Sensitive(t) => *t = f(*t),
            #[cfg(feature = "exi2")]
            Self::Union(members) => {
                members.iter_mut().for_each(|t| *t = f(*t))
            }
            #[cfg(feature = "exi2")]
            Self::Pieces(p) => {
                for piece in p.states.iter_mut().flatten() {
                    if let Piece::Value { ty, .. } = piece {
                        *ty = f(*ty);
                    }
                }
            }
            _ => {}
        }
        self
    }
}

/// A production of a schema-informed state. `next` is a state number in
/// the same type grammar.
///
/// ```
/// use exi::grammar::{GrammarSet, informed::{Prod, Representation}};
/// let mut b = GrammarSet::builder();
/// let ty = b.simple_type(None, Representation::Decimal);
/// // State 0 takes the value and leads to state 1, which ends the element.
/// b.complex_type(None, vec![vec![Prod::Ch { ty, next: 1 }], vec![Prod::EE]]);
/// let stats = b.build()?.stats();
/// assert_eq!((stats.states, stats.productions), (2, 2));
/// # Ok::<(), exi::Error>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Prod {
    At { name: OwnedName, ty: SimpleTypeId, next: u32 },
    AtUri { uri: Box<str>, next: u32 },
    AtAny { next: u32 },
    Se { element: ElementId, next: u32 },
    SeUri { uri: Box<str>, next: u32 },
    SeAny { next: u32 },
    EE,
    Ch { ty: SimpleTypeId, next: u32 },
}

impl Prod {
    /// The state the production leads to; `None` for EE.
    pub(crate) fn next(&self) -> Option<u32> {
        match self {
            Prod::At { next, .. }
            | Prod::AtUri { next, .. }
            | Prod::AtAny { next }
            | Prod::Se { next, .. }
            | Prod::SeUri { next, .. }
            | Prod::SeAny { next }
            | Prod::Ch { next, .. } => Some(*next),
            Prod::EE => None,
        }
    }

    /// The same production leading to state `f(next)`.
    pub(crate) fn map_next(&self, f: impl FnOnce(u32) -> u32) -> Prod {
        let mut p = self.clone();
        match &mut p {
            Prod::At { next, .. }
            | Prod::AtUri { next, .. }
            | Prod::AtAny { next }
            | Prod::Se { next, .. }
            | Prod::SeUri { next, .. }
            | Prod::SeAny { next }
            | Prod::Ch { next, .. } => *next = f(*next),
            Prod::EE => {}
        }
        p
    }

    /// The order EXI assigns event codes in: attributes by local name
    /// then URI, then AT(uri:*) by URI, AT(*), SE, SE(uri:*), SE(*),
    /// EE, CH. SE productions are equal, as are SE(uri:*) ones: theirs
    /// is schema order.
    pub(crate) fn code_order(&self, other: &Prod) -> Ordering {
        fn rank(p: &Prod) -> u8 {
            match p {
                Prod::At { .. } => 1,
                Prod::AtUri { .. } => 2,
                Prod::AtAny { .. } => 3,
                Prod::Se { .. } => 4,
                Prod::SeUri { .. } => 5,
                Prod::SeAny { .. } => 6,
                Prod::EE => 7,
                Prod::Ch { .. } => 8,
            }
        }
        match (self, other) {
            (Prod::At { name: a, .. }, Prod::At { name: b, .. }) => {
                local_first(a).cmp(&local_first(b))
            }
            (Prod::AtUri { uri: a, .. }, Prod::AtUri { uri: b, .. }) => {
                a.cmp(b)
            }
            _ => rank(self).cmp(&rank(other)),
        }
    }
}

/// A name's sort key in schema-informed grammars: local name, then URI.
pub(super) fn local_first(n: &OwnedName) -> (&str, &str) {
    (&n.local, &n.uri)
}

/// The states of a type whose content is one value.
pub(crate) fn simple_states(ty: SimpleTypeId) -> Vec<Vec<Prod>> {
    alloc::vec![alloc::vec![Prod::Ch { ty, next: 1 }], alloc::vec![Prod::EE]]
}

/// Builds a schema-informed [`GrammarSet`] in code.
///
/// The schema below: `<reading unit="…"><temp>int</temp></reading>`,
/// target namespace `urn:example:sensor:1`, with `unit` an attribute in
/// no namespace.
///
/// ```
/// use exi::grammar::{GrammarSet, informed::{Prod, Representation, IntegerRep}};
/// use exi::OwnedName;
/// const NS: &str = "urn:example:sensor:1";
/// let mut b = GrammarSet::builder();
/// let int = b.simple_type(None, Representation::Integer(IntegerRep::Signed));
/// let string = b.simple_type(None, Representation::String { charset: None });
/// let temp_type = b.simple_content_type(None, int);
/// let temp = b.element(OwnedName::new(NS, "temp"), temp_type, false);
/// let reading_type = b.complex_type(None, vec![
///     vec![Prod::At { name: OwnedName::new("", "unit"), ty: string, next: 1 }],
///     vec![Prod::Se { element: temp, next: 2 }],
///     vec![Prod::EE],
/// ]);
/// let reading = b.element(OwnedName::new(NS, "reading"), reading_type, false);
/// b.global(reading);
/// let g = b.build()?;
/// assert!(g.is_schema_informed() && g.is_closed());
/// assert_eq!(g.name_id(NS, "temp"), Some(exi::NameId { uri: 4, local: 1 }));
/// assert_eq!(g.stats().element_declarations, 2);
/// # Ok::<(), exi::Error>(())
/// ```
///
/// What `build` rejects, all `ErrorKind::Schema`:
///
/// ```
/// use exi::grammar::{GrammarSet, informed::{Prod, Representation}};
/// use exi::{OwnedName, ErrorKind};
/// let string = |b: &mut exi::grammar::informed::GrammarBuilder| b.simple_type(None, Representation::String { charset: None });
/// let check = |states: Vec<Vec<Prod>>| {
///     let mut b = GrammarSet::builder();
///     let s = string(&mut b);
///     let _ = s;
///     let t = b.complex_type(None, states);
///     let e = b.element(OwnedName::new("", "e"), t, false);
///     b.global(e);
///     b.build().map(|_| ()).map_err(|e| e.kind())
/// };
/// let s0 = exi::grammar::informed::SimpleTypeId::first();
/// let at = |l: &str, next| Prod::At { name: OwnedName::new("", l), ty: s0, next };
/// assert_eq!(check(vec![vec![at("b", 0), at("a", 0), Prod::EE]]), Err(ErrorKind::Schema)); // unsorted
/// assert_eq!(check(vec![vec![at("a", 0), at("a", 0), Prod::EE]]), Err(ErrorKind::Schema)); // duplicate
/// assert_eq!(check(vec![vec![Prod::EE, at("a", 0)]]), Err(ErrorKind::Schema));             // AT after EE
/// assert_eq!(check(vec![vec![at("a", 5)]]), Err(ErrorKind::Schema));                      // no state 5
/// assert_eq!(check(vec![]), Err(ErrorKind::Schema));                                       // no state 0
/// assert_eq!(check(vec![vec![]]), Err(ErrorKind::Schema));                                 // a state with nothing
/// assert_eq!(check(vec![vec![Prod::EE, Prod::EE]]), Err(ErrorKind::Schema));
/// assert_eq!(check(vec![vec![at("a", 1)], vec![Prod::EE]]), Ok(()));
/// ```
pub struct GrammarBuilder {
    simple: Vec<(Option<OwnedName>, Representation)>,
    white_space: Vec<WhiteSpace>,
    simple_meta: Vec<Option<Box<SimpleMeta>>>,
    types: Vec<(Option<OwnedName>, Vec<Vec<Prod>>)>,
    castable: Vec<TypeId>,
    derives: Vec<(TypeId, TypeId)>,
    /// The bases of anonymous complex types.
    bases: Vec<(TypeId, TypeId)>,
    elements: Vec<(OwnedName, TypeId, bool)>,
    globals: Vec<ElementId>,
    /// Global attribute declarations.
    attributes: Vec<(OwnedName, SimpleTypeId)>,
    /// Substitution group edges `(member, head)`.
    substitutions: Vec<(ElementId, ElementId)>,
    /// Names and URIs for the initial string table that no declaration
    /// above uses.
    extra_names: Vec<OwnedName>,
    extra_uris: Vec<Box<str>>,
}

impl SimpleTypeId {
    /// The first simple type a builder creates. For tests.
    ///
    /// ```
    /// use exi::grammar::{GrammarSet, informed::{Representation, SimpleTypeId}};
    /// let mut b = GrammarSet::builder();
    /// assert_eq!(b.simple_type(None, Representation::Decimal), SimpleTypeId::first());
    /// ```
    pub const fn first() -> Self {
        SimpleTypeId(0)
    }
}

impl GrammarBuilder {
    pub(crate) fn new() -> Self {
        GrammarBuilder {
            simple: Vec::new(),
            white_space: Vec::new(),
            simple_meta: Vec::new(),
            types: Vec::new(),
            castable: Vec::new(),
            derives: Vec::new(),
            bases: Vec::new(),
            elements: Vec::new(),
            globals: Vec::new(),
            attributes: Vec::new(),
            substitutions: Vec::new(),
            extra_names: Vec::new(),
            extra_uris: Vec::new(),
        }
    }
    /// A simple type. `name` is its name when the schema names it.
    ///
    /// Representations are checked by `build`: a restricted character
    /// set must be sorted, without duplicates, with 1 to 255 members; a
    /// bounded integer must have `min ≤ max` and at most 4096 values;
    /// an enumeration at least one value; a list's item type must
    /// not itself be a list.
    ///
    /// ```
    /// use exi::grammar::informed::Representation;
    /// use exi::{OwnedName, grammar::GrammarSet};
    /// let mut b = GrammarSet::builder();
    /// let a = b.simple_type(None, Representation::Decimal);
    /// let c = b.simple_type(None, Representation::Float);
    /// assert_ne!(a, c);
    /// ```
    pub fn simple_type(
        &mut self,
        name: Option<OwnedName>,
        rep: Representation,
    ) -> SimpleTypeId {
        self.simple.push((name, rep));
        self.white_space.push(WhiteSpace::Preserve);
        self.simple_meta.push(None);
        SimpleTypeId(self.simple.len() as u32 - 1)
    }
    /// Sets the `whiteSpace` facet of a String, or of an enumeration of
    /// Strings. The default is [`WhiteSpace::Preserve`]. Every other
    /// type collapses white space, so `build` rejects the facet there.
    ///
    /// ```
    /// use exi::grammar::informed::{Representation, WhiteSpace};
    /// use exi::{ErrorKind, OwnedValue, grammar::GrammarSet};
    /// let mut b = GrammarSet::builder();
    /// let token = b.simple_type(None, Representation::String { charset: None });
    /// b.white_space(token, WhiteSpace::Collapse);
    /// let set = b.build()?;
    /// assert_eq!(set.check_simple_value(token, " a  b ")?, OwnedValue::Str("a b".into()));
    ///
    /// let mut b = GrammarSet::builder();
    /// let n = b.simple_type(None, Representation::Decimal);
    /// b.white_space(n, WhiteSpace::Collapse);
    /// assert_eq!(b.build().unwrap_err().kind(), ErrorKind::Schema);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn white_space(&mut self, ty: SimpleTypeId, facet: WhiteSpace) {
        if let Some(slot) = self.white_space.get_mut(ty.0 as usize) {
            *slot = facet;
        }
    }
    #[cfg_attr(not(feature = "xsd"), allow(dead_code))]
    pub(crate) fn set_simple_meta(
        &mut self,
        id: SimpleTypeId,
        meta: SimpleMeta,
    ) {
        if let Some(slot) = self.simple_meta.get_mut(id.0 as usize) {
            *slot = Some(Box::new(meta));
        }
    }
    #[cfg_attr(not(feature = "xsd"), allow(dead_code))]
    pub(crate) fn substitutes(&mut self, member: ElementId, head: ElementId) {
        self.substitutions.push((member, head));
    }
    #[cfg_attr(not(feature = "xsd"), allow(dead_code))]
    pub(crate) fn simple_meta(&self, id: SimpleTypeId) -> Option<&SimpleMeta> {
        self.simple_meta.get(id.0 as usize).and_then(Option::as_deref)
    }
    /// A type with simple content of type `ty`: states `[CH(ty) → 1]`,
    /// `[EE]`; `content` 0.
    ///
    /// ```
    /// use exi::grammar::informed::Representation;
    /// use exi::{OwnedName, grammar::GrammarSet};
    /// let mut b = GrammarSet::builder();
    /// let scalar = b.simple_type(None, Representation::Decimal);
    /// b.simple_content_type(None, scalar);
    /// assert!(b.build()?.is_schema_informed());
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn simple_content_type(
        &mut self,
        name: Option<OwnedName>,
        ty: SimpleTypeId,
    ) -> TypeId {
        self.complex_type(name, simple_states(ty))
    }
    /// A type with no content and no attributes: `[EE]`.
    ///
    /// ```
    /// use exi::{OwnedName, grammar::GrammarSet};
    /// let mut b = GrammarSet::builder();
    /// let ty = b.empty_type(Some(OwnedName::new("urn:demo", "Empty")));
    /// let root = b.element(OwnedName::new("urn:demo", "root"), ty, false);
    /// b.global(root);
    /// assert_eq!(b.build()?.stats().states, 1);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn empty_type(&mut self, name: Option<OwnedName>) -> TypeId {
        self.complex_type(name, alloc::vec![alloc::vec![Prod::EE]])
    }
    /// A type from its states, state 0 first, each in code order
    /// (module documentation). `content` is computed: the first state
    /// with no AT production.
    ///
    /// ```
    /// use exi::grammar::informed::Prod;
    /// use exi::{OwnedName, grammar::GrammarSet};
    /// let mut b = GrammarSet::builder();
    /// b.complex_type(None, vec![vec![Prod::EE]]);
    /// assert_eq!(b.build()?.stats().productions, 1);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn complex_type(
        &mut self,
        name: Option<OwnedName>,
        states: Vec<Vec<Prod>>,
    ) -> TypeId {
        self.types.push((name, states));
        TypeId(self.types.len() as u32 - 1)
    }
    /// Marks a type as having named sub-types or being a union: strict
    /// grammars then allow `xsi:type` on elements of this type.
    ///
    /// ```
    /// use exi::{OwnedName, grammar::GrammarSet};
    /// let mut b = GrammarSet::builder();
    /// let ty = b.empty_type(None);
    /// b.castable(ty);
    /// assert!(b.build()?.is_schema_informed());
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn castable(&mut self, t: TypeId) {
        self.castable.push(t);
    }
    /// Declares that named type `sub` derives from `t`, so `xsi:type`
    /// may name `sub` where `t` is expected. Implies `castable(t)`.
    ///
    /// ```
    /// use exi::{OwnedName, grammar::GrammarSet};
    /// let mut b = GrammarSet::builder();
    /// let base = b.empty_type(Some(OwnedName::new("", "Base")));
    /// let derived = b.empty_type(Some(OwnedName::new("", "Derived")));
    /// b.derives(derived, base);
    /// assert!(b.build()?.is_schema_informed());
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn derives(&mut self, sub: TypeId, t: TypeId) {
        self.castable.push(t);
        self.derives.push((sub, t));
    }
    /// Notes what an anonymous complex type derives from. `xsi:type`
    /// cannot name the type, so its base is not `castable` for it.
    #[cfg_attr(not(feature = "xsd"), allow(dead_code))]
    pub(crate) fn set_base(&mut self, sub: TypeId, base: TypeId) {
        self.bases.push((sub, base));
    }
    /// An element declaration.
    ///
    /// ```
    /// use exi::{OwnedName, grammar::GrammarSet};
    /// let mut b = GrammarSet::builder();
    /// let ty = b.empty_type(None);
    /// b.element(OwnedName::new("", "root"), ty, false);
    /// assert_eq!(b.build()?.stats().element_declarations, 1);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn element(
        &mut self,
        name: OwnedName,
        ty: TypeId,
        nillable: bool,
    ) -> ElementId {
        self.elements.push((name, ty, nillable));
        ElementId(self.elements.len() as u32 - 1)
    }
    /// A type whose states come later, from [`set_states`](Self::set_states): for types
    /// that contain themselves, and for compilers that number types
    /// before building them. `build` fails with `ErrorKind::Schema` if
    /// a reserved type never gets states.
    ///
    /// ```
    /// use exi::grammar::{GrammarSet, informed::Prod};
    /// use exi::{ErrorKind, OwnedName};
    /// let mut b = GrammarSet::builder();
    /// let t = b.reserve_type(None);
    /// let e = b.element(OwnedName::new("", "node"), t, false);
    /// b.set_states(t, vec![vec![Prod::Se { element: e, next: 0 }, Prod::EE]]);   // node*
    /// b.global(e);
    /// assert!(b.build().is_ok());
    ///
    /// let mut b = GrammarSet::builder();
    /// b.reserve_type(None);
    /// assert_eq!(b.build().unwrap_err().kind(), ErrorKind::Schema);
    /// ```
    pub fn reserve_type(&mut self, name: Option<OwnedName>) -> TypeId {
        self.types.push((name, Vec::new()));
        TypeId(self.types.len() as u32 - 1)
    }

    /// The states of a type from [`reserve_type`](Self::reserve_type). Replaces any given
    /// before.
    ///
    /// ```
    /// use exi::grammar::informed::Prod;
    /// use exi::{OwnedName, grammar::GrammarSet};
    /// let mut b = GrammarSet::builder();
    /// let ty = b.reserve_type(None);
    /// b.set_states(ty, vec![vec![Prod::EE]]);
    /// assert!(b.build()?.is_schema_informed());
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn set_states(&mut self, t: TypeId, states: Vec<Vec<Prod>>) {
        if let Some(slot) = self.types.get_mut(t.0 as usize) {
            slot.1 = states;
        }
    }

    /// A name for the initial string table that no declaration uses,
    /// such as a global attribute no type refers to. EXI pre-loads the
    /// local names of every declaration and named type in a schema.
    ///
    /// ```
    /// use exi::{OwnedName, grammar::GrammarSet};
    /// let mut b = GrammarSet::builder();
    /// b.name(OwnedName::new("urn:demo", "unused"));
    /// assert!(b.build()?.name_id("urn:demo", "unused").is_some());
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn name(&mut self, name: OwnedName) {
        self.extra_names.push(name);
    }

    /// A global attribute declaration. Its name joins the initial
    /// string table, and the element fragment grammar (EXI §8.5.3)
    /// lists it with its type.
    ///
    /// ```
    /// use exi::grammar::informed::Representation;
    /// use exi::{OwnedName, grammar::GrammarSet};
    /// let mut b = GrammarSet::builder();
    /// let date = b.simple_type(None, Representation::Decimal);
    /// b.attribute(OwnedName::new("urn:demo", "when"), date);
    /// assert!(b.build()?.name_id("urn:demo", "when").is_some());
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn attribute(&mut self, name: OwnedName, ty: SimpleTypeId) {
        self.attributes.push((name, ty));
    }

    /// A URI for the initial string table, such as a target namespace
    /// with no names.
    ///
    /// ```
    /// use exi::{OwnedName, grammar::GrammarSet};
    /// let mut b = GrammarSet::builder();
    /// b.uri("urn:demo");
    /// b.name(OwnedName::new("urn:later", "entry"));
    /// assert_eq!(b.build()?.name_id("urn:later", "entry").unwrap().uri, 5);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn uri(&mut self, uri: &str) {
        self.extra_uris.push(uri.into());
    }

    /// Makes a declaration global: a possible document root.
    ///
    /// ```
    /// use exi::{OwnedName, grammar::GrammarSet};
    /// let mut b = GrammarSet::builder();
    /// let ty = b.empty_type(None);
    /// let root = b.element(OwnedName::new("", "root"), ty, false);
    /// b.global(root);
    /// assert!(b.build()?.is_schema_informed());
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn global(&mut self, e: ElementId) {
        self.globals.push(e);
    }
}

// The built form, used by readers and writers.
