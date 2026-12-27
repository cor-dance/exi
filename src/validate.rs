// src/validate.rs
//
// Standalone schema and grammar validation
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Validates an event stream or `dom::Document`
//! against a schema-informed [`Grammars`] without encoding EXI bytes.
//!
//! ```
//! # #[cfg(feature = "xsd")] {
//! use exi::{EventSink, ErrorKind, grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
//! use exi::validate::{ValidationMode, Validator};
//! let strings = GlobalStrings::new(GlobalConfig::new())?;
//! let set = GrammarSet::from_xsd(br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
//!   <xs:element name="count" type="xs:int"/>
//! </xs:schema>"#)?;
//! let g = set.attach(&strings)?;
//!
//! let mut ok = Validator::new(&g, ValidationMode::Strict)?;
//! ok.start_element("count")?;
//! ok.text("42")?;
//! ok.end_element()?;
//! ok.end_document()?;
//!
//! let mut bad = Validator::new(&g, ValidationMode::Strict)?;
//! bad.start_element("count")?;
//! bad.text("nope")?;
//! assert_eq!(bad.end_element().unwrap_err().kind(), ErrorKind::Unencodable);
//! # }
//! # Ok::<(), exi::Error>(())
//! ```
//!
//! These rules of XSD are not checked, because EXI grammars do not hold
//! them:
//!
//! - `pattern` facets, `unique`, `key` and `keyref`;
//! - the XPath of XSD 1.1: `assert`, `assertion`, and `alternative`,
//!   whose element has its declared type;
//! - that each element of an `xs:all` group occurs, and at most once;
//! - the bounds of dates, times and durations;
//! - what `##other`, `notNamespace` and `notQName` exclude;
//! - the prefixes of enumerated `xs:QName` and `xs:NOTATION` values.
//!
//! The bounds of `xs:decimal` are compared as `f64`.

use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;
use core::mem::replace;

use crate::chars;
use crate::engine::{self, Slot};
use crate::event::Event;
use crate::grammar::informed::{
    ElementId, IProd, Representation, Schema, SimpleMeta, SimpleTypeId, TypeId,
};
use crate::grammar::{Grammars, Terminal};
use crate::lexical;
use crate::name::{OwnedName, XSD_NS, XSI_NS};
use crate::stream::EventSink;
use crate::value::{OwnedValue, Value};
use crate::{Error, ErrorKind, NameId, Result};

fn invalid(detail: &'static str) -> Error {
    Error::new(ErrorKind::Unencodable, detail)
}

fn state(detail: &'static str) -> Error {
    Error::new(ErrorKind::State, detail)
}

fn is_xml_ws(s: &str) -> bool {
    s.bytes().all(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
}

/// How [`Validator`] handles elements without a schema declaration.
///
/// ```
/// use exi::validate::ValidationMode;
/// assert_ne!(ValidationMode::Strict, ValidationMode::Lax);
/// ```
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ValidationMode {
    /// Every element must match a declaration or wildcard.
    Strict,
    /// Elements without a declaration are checked laxly; declared
    /// descendants are still validated strictly.
    Lax,
}

struct PendingTag {
    name: OwnedName,
    ns: Vec<(String, String)>,
    attrs: Vec<(OwnedName, OwnedValue)>,
}

struct Frame {
    /// `None`: an element without a declaration, in lax validation.
    open: Option<Open>,
    ns_mark: usize,
}

/// An element with a declaration.
struct Open {
    ty: TypeId,
    state: u32,
    /// `xsi:nil="true"`.
    empty: bool,
    nillable: bool,
    text: String,
}

impl Open {
    fn new(ty: TypeId, nillable: bool) -> Self {
        Open { ty, state: 0, empty: false, nillable, text: String::new() }
    }
}

/// Type annotations collected by validating a
/// [`dom::Document`](crate::dom::Document) subtree.
///
/// ```
/// use exi::validate::ValidationResult;
/// let r = ValidationResult::default();
/// assert!(r.element_types.is_empty());
/// assert!(r.attribute_types.is_empty());
/// assert!(r.element_type_ids.is_empty());
/// ```
#[cfg(feature = "dom")]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ValidationResult {
    pub element_types: Vec<(crate::dom::NodeId, OwnedName)>,
    pub attribute_types: Vec<(crate::dom::NodeId, OwnedName)>,
    /// The type of each element, also of those whose type has no name.
    pub element_type_ids: Vec<(crate::dom::NodeId, TypeId)>,
    /// The type of each attribute, also of those whose type has no
    /// name.
    pub attribute_type_ids: Vec<(crate::dom::NodeId, SimpleTypeId)>,
}

/// Whether `text` has the form of the built-in type `local`. `None` for
/// a type whose form is checked elsewhere, or that allows any text.
fn valid_form(text: &str, local: &str) -> Option<bool> {
    Some(match local {
        "duration" | "dayTimeDuration" | "yearMonthDuration" => {
            valid_duration(text, local)
        }
        // XSD 1.1: the type without values.
        "error" => false,
        "Name" => chars::is_name(text),
        "NCName" | "ID" | "IDREF" | "ENTITY" => chars::is_ncname(text),
        "NMTOKEN" => !text.is_empty() && text.chars().all(chars::is_name_char),
        "QName" | "NOTATION" => chars::split_qname(text).is_some(),
        "language" => text.split('-').enumerate().all(|(i, part)| {
            (1..=8).contains(&part.len())
                && part.bytes().all(|b| {
                    b.is_ascii_alphabetic() || (i > 0 && b.is_ascii_digit())
                })
        }),
        _ => return None,
    })
}

/// `P1Y2M3DT4H5M6.7S`, with the units `local` allows.
fn valid_duration(text: &str, local: &str) -> bool {
    let Some(rest) = text.strip_prefix('-').unwrap_or(text).strip_prefix('P')
    else {
        return false;
    };
    let units = match local {
        "dayTimeDuration" => "D",
        "yearMonthDuration" => "YM",
        _ => "YMD",
    };
    match rest.split_once('T') {
        None => !rest.is_empty() && valid_units(rest, units),
        Some((date, time)) => {
            local != "yearMonthDuration"
                && !time.is_empty()
                && valid_units(date, units)
                && valid_units(time, "HMS")
        }
    }
}

/// Digits before each unit, the units in order and each at most once.
/// Only seconds can have a fraction.
fn valid_units(mut text: &str, units: &str) -> bool {
    for unit in units.chars() {
        let Some((number, rest)) = text.split_once(unit) else { continue };
        let digits = match number.split_once('.') {
            Some((whole, fraction)) if unit == 'S' => {
                lexical::digits(whole) && lexical::digits(fraction)
            }
            _ => lexical::digits(number),
        };
        if !digits {
            return false;
        }
        text = rest;
    }
    text.is_empty()
}

fn check_enumeration(
    meta: &SimpleMeta,
    same: impl Fn(&str) -> bool,
) -> Result<()> {
    if meta.enumerations.is_empty()
        || meta.enumerations.iter().any(|e| same(e))
    {
        return Ok(());
    }
    Err(invalid("value not in enumeration"))
}

fn check_length(meta: &SimpleMeta, n: usize) -> Result<()> {
    if meta.length.is_some_and(|l| n != l)
        || meta.min_length.is_some_and(|l| n < l)
        || meta.max_length.is_some_and(|l| n > l)
    {
        return Err(invalid("value length out of bounds"));
    }
    Ok(())
}

/// Validates `text` against simple type `ty`, checking union members,
/// list item types, and recorded restriction facets.
pub(crate) fn check_simple(
    schema: &Schema,
    ty: SimpleTypeId,
    text: &str,
) -> Result<OwnedValue> {
    check_nested(schema, ty, text, 0)
}

fn check_nested(
    schema: &Schema,
    ty: SimpleTypeId,
    text: &str,
    depth: usize,
) -> Result<OwnedValue> {
    if depth > 32 {
        return Err(invalid("simple type nesting limit exceeded"));
    }
    let none = SimpleMeta::default();
    let meta = schema.simple_meta(ty).unwrap_or(&none);
    let text = &*schema.white_space(ty).apply(text);
    if !meta.union_members.is_empty() {
        let value = meta
            .union_members
            .iter()
            .find_map(|&m| check_nested(schema, m, text, depth + 1).ok())
            .ok_or_else(|| invalid("value does not match any union member"))?;
        check_enumeration(meta, |e| e == text.trim())?;
        return Ok(value);
    }
    if let Representation::List(item) = schema.rep(ty) {
        let items = text
            .split_ascii_whitespace()
            .map(|word| check_nested(schema, *item, word, depth + 1))
            .collect::<Result<Vec<_>>>()?;
        check_length(meta, items.len())?;
        check_enumeration(meta, |e| {
            e.split_ascii_whitespace().eq(text.split_ascii_whitespace())
        })?;
        return Ok(OwnedValue::List(items));
    }
    let slot = Slot::Typed(ty);
    let value = engine::prepare(Some(schema), slot, &Value::Str(text))?
        .into_value(schema, ty);
    check_form(schema, ty, text)?;
    match &value {
        OwnedValue::Bool(_) | OwnedValue::BoolDigit(_) => {}
        OwnedValue::Int(_) | OwnedValue::BigInt(_) => {
            let int = match &value {
                OwnedValue::Int(i) => Some(*i as i128),
                // Past `i128`, only the sign matters.
                OwnedValue::BigInt(s) => {
                    Some(s.parse().unwrap_or(if s.starts_with('-') {
                        i128::MIN
                    } else {
                        i128::MAX
                    }))
                }
                _ => None,
            };
            if int.is_some_and(|i| {
                meta.min_int.is_some_and(|m| i < m)
                    || meta.max_int.is_some_and(|m| i > m)
            }) {
                return Err(invalid("integer value out of bounds"));
            }
        }
        OwnedValue::Decimal(_)
        | OwnedValue::BigDecimal(_)
        | OwnedValue::Float(_) => {
            // No bound holds for NaN.
            if text.trim().parse().is_ok_and(|f: f64| {
                meta.min_inclusive.is_some_and(|m| f < m)
                    || meta.max_inclusive.is_some_and(|m| f > m)
                    || meta.min_exclusive.is_some_and(|m| f <= m)
                    || meta.max_exclusive.is_some_and(|m| f >= m)
            }) {
                return Err(invalid("numeric value out of bounds"));
            }
        }
        // Already matched by value: `01` is the enumerated `1`. A
        // String has only one form.
        OwnedValue::Enum { text: listed, .. } => {
            let string = matches!(
                schema.rep(ty),
                Representation::Enumeration { base, .. }
                    if matches!(schema.rep(*base), Representation::String { .. })
            );
            if string && **listed != *text {
                return Err(invalid("value not in enumeration"));
            }
            return Ok(value);
        }
        OwnedValue::DateTime(d) => {
            if meta.timezone.is_some_and(|z| z != d.tz_minutes.is_some()) {
                return Err(invalid("the time zone is missing or prohibited"));
            }
            if d.day > 0
                && d.month > 0
                && d.day > crate::canonical::days_in(d.year, d.month)
            {
                return Err(invalid("a day that its month does not have"));
            }
        }
        OwnedValue::Binary(octets, _) => check_length(meta, octets.len())?,
        _ => check_length(meta, text.chars().count())?,
    }
    // The schema may bind other prefixes than the document, so the
    // prefixes of two names may differ, but both have one or neither.
    let named = matches!(built_in(schema, ty), Some("QName" | "NOTATION"));
    check_enumeration(meta, |e| {
        e == text
            || e == text.trim()
            || named
                && e.split_once(':')
                    .zip(text.trim().split_once(':'))
                    .is_some_and(|(e, t)| e.1 == t.1)
    })?;
    Ok(value)
}

/// The built-in type that `ty` is or restricts.
fn built_in(schema: &Schema, ty: SimpleTypeId) -> Option<&str> {
    let mut next = Some(ty);
    for _ in 0..32 {
        let id = next?;
        match schema.simple_name(id) {
            Some(name) if &*name.uri == XSD_NS => return Some(&name.local),
            _ => next = schema.simple_meta(id).and_then(|m| m.base),
        }
    }
    None
}

/// EXI codes durations and names as Strings, so their form is checked
/// here.
fn check_form(schema: &Schema, ty: SimpleTypeId, text: &str) -> Result<()> {
    let mut next = Some(ty);
    for _ in 0..32 {
        let Some(id) = next else { break };
        if let Some(name) = schema.simple_name(id) {
            if &*name.uri == XSD_NS {
                if let Some(valid) = valid_form(text.trim(), &name.local) {
                    return if valid {
                        Ok(())
                    } else {
                        Err(invalid("not in the form of its built-in type"))
                    };
                }
            }
        }
        next = schema.simple_meta(id).and_then(|m| m.base);
    }
    Ok(())
}

/// Validates an event stream against a schema-informed [`Grammars`]
/// without writing EXI output.
pub struct Validator<'g> {
    grammars: &'g Grammars<'g>,
    schema: &'g Schema,
    mode: ValidationMode,
    expected_root_type: Option<TypeId>,
    started: bool,
    rooted: bool,
    done: bool,
    bindings: Vec<(String, String)>,
    stack: Vec<Frame>,
    pending: Option<PendingTag>,
    /// Type name resolved for the most recently flushed element.
    last_element_type: Option<OwnedName>,
    /// Type names resolved for attributes of the most recently flushed
    /// element, in input order.
    last_attr_types: Vec<(usize, OwnedName)>,
    /// The same, as ids.
    last_type_id: Option<TypeId>,
    last_attr_type_ids: Vec<(usize, SimpleTypeId)>,
}

impl<'g> Validator<'g> {
    /// Creates a validator for a document or fragment stream.
    ///
    /// # Errors
    ///
    /// `ErrorKind::Schema` when `grammars` is not schema-informed.
    ///
    /// ```
    /// # #[cfg(feature = "xsd")] {
    /// use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// use exi::validate::{ValidationMode, Validator};
    /// let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// let set = GrammarSet::schemaless();
    /// let g = set.attach(&strings)?;
    /// assert!(Validator::new(&g, ValidationMode::Strict).is_err());
    /// # }
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn new(
        grammars: &'g Grammars<'g>,
        mode: ValidationMode,
    ) -> Result<Self> {
        let schema = grammars.set().schema.as_ref().ok_or_else(|| {
            Error::new(
                ErrorKind::Schema,
                "validator requires a schema-informed grammar set",
            )
        })?;
        Ok(Validator {
            grammars,
            schema,
            mode,
            expected_root_type: None,
            started: false,
            rooted: false,
            done: false,
            bindings: Vec::new(),
            stack: Vec::new(),
            pending: None,
            last_element_type: None,
            last_attr_types: Vec::new(),
            last_type_id: None,
            last_attr_type_ids: Vec::new(),
        })
    }

    /// Creates a validator that checks the single root element against
    /// type `ty` regardless of its element name.
    ///
    /// # Errors
    ///
    /// `ErrorKind::Schema` when `grammars` is not schema-informed or
    /// `ty` is out of bounds.
    ///
    /// ```
    /// # #[cfg(feature = "xsd")] {
    /// use exi::{EventSink, grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// use exi::validate::Validator;
    /// let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// let set = GrammarSet::from_xsd(br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"/>"#)?;
    /// let ty = set.type_id("http://www.w3.org/2001/XMLSchema", "int").unwrap();
    /// let g = set.attach(&strings)?;
    /// let mut v = Validator::with_type(&g, ty)?;
    /// v.start_element("anything")?;
    /// v.text("7")?;
    /// v.end_element()?;
    /// v.end_document()?;
    /// # }
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn with_type(grammars: &'g Grammars<'g>, ty: TypeId) -> Result<Self> {
        let v = Self::new(grammars, ValidationMode::Strict)?;
        if (ty.0 as usize) >= v.schema.types.len() {
            return Err(Error::new(ErrorKind::Schema, "unknown type id"));
        }
        Ok(Validator { expected_root_type: Some(ty), ..v })
    }

    /// Finishes validation, checking that all elements are closed and
    /// that a strict document has a root element.
    ///
    /// # Errors
    ///
    /// `ErrorKind::State` if elements remain open;
    /// `ErrorKind::Unencodable` if a strict document had no root.
    ///
    /// ```
    /// # #[cfg(feature = "xsd")] {
    /// use exi::{ErrorKind, grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// use exi::validate::{ValidationMode, Validator};
    /// let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// let set = GrammarSet::from_xsd(br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"/>"#)?;
    /// let g = set.attach(&strings)?;
    /// let mut v = Validator::new(&g, ValidationMode::Strict)?;
    /// assert_eq!(v.end_document().unwrap_err().kind(), ErrorKind::Unencodable);
    /// # }
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn end_document(&mut self) -> Result<()> {
        if self.done {
            return Err(state("end_document called twice"));
        }
        self.flush_pending()?;
        if !self.stack.is_empty() {
            return Err(state("end_document while elements are open"));
        }
        if !self.rooted
            && (self.mode == ValidationMode::Strict
                || self.expected_root_type.is_some())
        {
            return Err(invalid("document has no root element"));
        }
        self.done = true;
        Ok(())
    }

    fn name_id(&self, name: &OwnedName) -> Option<NameId> {
        self.grammars.set().name_id(&name.uri, &name.local)
    }

    fn check_value(&self, ty: SimpleTypeId, v: &OwnedValue) -> Result<()> {
        if let OwnedValue::Str(text) = v {
            check_simple(self.schema, ty, text)?;
        } else {
            let slot = Slot::Typed(ty);
            engine::prepare(Some(self.schema), slot, &v.as_value())?;
        }
        Ok(())
    }

    /// Checks the text since the last tag. `on_end`: the element ends
    /// after it.
    fn flush_text(&mut self, on_end: bool) -> Result<()> {
        let schema = self.schema;
        let Some(Frame { open: Some(open), .. }) = self.stack.last_mut()
        else {
            return Ok(());
        };
        let text = core::mem::take(&mut open.text);
        if open.empty {
            return if is_xml_ws(&text) {
                Ok(())
            } else {
                Err(invalid("character data in xsi:nil element"))
            };
        }
        let prods = schema.ty(open.ty).state(open.state);
        if text.is_empty() && (!on_end || can_end(prods)) {
            return Ok(());
        }
        let Some(ch) = prods.iter().find(|p| p.term == Terminal::CH) else {
            return if text.is_empty() {
                Err(invalid("missing required element content"))
            } else if is_xml_ws(&text) {
                Ok(())
            } else {
                Err(invalid("unexpected character data"))
            };
        };
        if let Some(ty) = ch.ty {
            check_simple(schema, ty, &text)?;
        }
        if text.is_empty() && !can_end(schema.ty(open.ty).state(ch.next)) {
            return Err(invalid("missing required element content"));
        }
        open.state = ch.next;
        Ok(())
    }

    fn flush_pending(&mut self) -> Result<()> {
        let Some(tag) = self.pending.take() else {
            return Ok(());
        };
        self.last_element_type = None;
        self.last_attr_types.clear();
        self.last_type_id = None;
        self.last_attr_type_ids.clear();

        let ns_mark = self.bindings.len();
        self.bindings.extend(tag.ns);

        let id = self.name_id(&tag.name);
        let schema = self.schema;
        let set = self.grammars.set();
        let global = || schema.global_named(id?);
        let open = |element: ElementId| {
            let def = schema.elem(element);
            Open::new(def.ty, def.nillable)
        };
        let open = match self.stack.last_mut() {
            None => {
                if self.rooted {
                    return Err(state("a second document element"));
                }
                self.rooted = true;
                let root = match self.expected_root_type {
                    Some(ty) => Some(Open::new(ty, false)),
                    None => global().map(open),
                };
                if root.is_none() && self.mode == ValidationMode::Strict {
                    return Err(invalid("undeclared root element"));
                }
                root
            }
            Some(Frame { open: None, .. }) => global().map(open),
            Some(Frame { open: Some(parent), .. }) => {
                if parent.empty {
                    return Err(invalid(
                        "child element inside xsi:nil element",
                    ));
                }
                let prods = schema.ty(parent.ty).state(parent.state);
                let prod = first(
                    prods,
                    |t| id.is_some_and(|i| t == Terminal::SE(i)),
                    |t| match t {
                        Terminal::SeUri(u) => {
                            set.uri_matches(u, &tag.name.uri)
                        }
                        _ => false,
                    },
                    Terminal::SeAny,
                )
                .ok_or_else(|| invalid("unexpected child element"))?;
                parent.state = prod.next;
                prod.elem.or_else(global).map(open)
            }
        };

        self.stack.push(Frame { open, ns_mark });
        self.validate_attrs(tag.attrs)?;
        if let Some(Frame { open: Some(open), .. }) = self.stack.last() {
            let td = self.schema.ty(open.ty);
            self.last_type_id = Some(open.ty);
            self.last_element_type = td.name.clone().or_else(|| {
                let content = td.state(td.content);
                let ch = content.iter().find(|p| p.term == Terminal::CH)?;
                self.schema.simple_name(ch.ty?).cloned()
            });
        }
        Ok(())
    }

    /// The name an `xsi:type` gives.
    fn type_name(&self, val: &OwnedValue) -> Result<OwnedName> {
        match val {
            OwnedValue::QName(q) => Ok(q.clone()),
            _ => {
                let text = engine::lexical_string(&val.as_value())?;
                let bindings = self
                    .bindings
                    .iter()
                    .rev()
                    .map(|(p, u)| (p.as_str(), u.as_str()));
                engine::parse_qname(&text, bindings)
                    .map(|n| n.to_owned())
                    .ok_or_else(|| invalid("invalid xsi:type QName"))
            }
        }
    }

    fn validate_attrs(
        &mut self,
        attrs: Vec<(OwnedName, OwnedValue)>,
    ) -> Result<()> {
        let schema = self.schema;
        let mut xsi_type = None;
        let mut xsi_nil = None;
        let mut normal = Vec::new();
        for (idx, (name, val)) in attrs.iter().enumerate() {
            match (&*name.uri, &*name.local) {
                (XSI_NS, "type") => xsi_type = Some(val),
                (XSI_NS, "nil") => xsi_nil = Some(val),
                (XSI_NS, "schemaLocation" | "noNamespaceSchemaLocation") => {}
                _ => normal.push((idx, name, val)),
            }
        }

        // Both have types of their own (XSD 1.0 Part 1, §3.2.7), also
        // on an element without a declaration.
        let named = match xsi_type {
            Some(val) => {
                let name = self.type_name(val)?;
                Some(schema.type_named(&name.uri, &name.local))
            }
            None => None,
        };
        let mut nil = xsi_nil.map(nil_value).transpose()?;

        // Without a declaration, an `xsi:type` the schema has gives the
        // type (XSD 1.0 Part 1, cvc-assess-elt). `xsi:nil` is about
        // declarations.
        if let Some(Frame { open: None, .. }) = self.stack.last() {
            let ty = named.flatten();
            if let (Some(ty), Some(frame)) = (ty, self.stack.last_mut()) {
                frame.open = Some(Open::new(ty, false));
                nil = None;
            }
        }

        let Some(Frame { open: Some(open), .. }) = self.stack.last() else {
            for (idx, name, val) in normal {
                let ty = self
                    .name_id(name)
                    .and_then(|id| schema.global_attribute(id));
                self.check_attr(idx, ty, val)?;
            }
            return Ok(());
        };
        let mut ty = open.ty;
        let mut state = open.state;
        let mut empty = false;

        if let Some(new) = named {
            let new = new.ok_or_else(|| invalid("unknown xsi:type"))?;
            if !schema.derives_from(new, ty) {
                return Err(invalid(
                    "xsi:type does not derive from declared type",
                ));
            }
            (ty, state) = (new, 0);
        }

        if let Some(nil) = nil {
            if !open.nillable {
                return Err(invalid("xsi:nil on non-nillable element"));
            }
            empty = nil;
        }

        // The other attributes, in EXI's order.
        normal.sort_by_key(|(_, name, _)| (&*name.local, &*name.uri));
        let set = self.grammars.set();
        for (idx, name, val) in normal {
            let id = self.name_id(name);
            let prod = first(
                schema.ty(ty).state(state),
                |t| id.is_some_and(|i| t == Terminal::AT(i)),
                |t| match t {
                    Terminal::AtUri(u) => set.uri_matches(u, &name.uri),
                    _ => false,
                },
                Terminal::AtAny,
            )
            .ok_or_else(|| invalid("undeclared attribute"))?;
            let global = || schema.global_attribute(id?);
            self.check_attr(idx, prod.ty.or_else(global), val)?;
            state = prod.next;
        }
        if let Some(Frame { open: Some(open), .. }) = self.stack.last_mut() {
            open.ty = ty;
            open.state = state;
            open.empty = empty;
        }
        Ok(())
    }

    /// Checks an attribute's value and notes the name of its type.
    fn check_attr(
        &mut self,
        idx: usize,
        ty: Option<SimpleTypeId>,
        val: &OwnedValue,
    ) -> Result<()> {
        let Some(ty) = ty else { return Ok(()) };
        self.check_value(ty, val)?;
        self.last_attr_type_ids.push((idx, ty));
        if let Some(name) = self.schema.simple_name(ty) {
            self.last_attr_types.push((idx, name.clone()));
        }
        Ok(())
    }

    fn end_element(&mut self) -> Result<()> {
        self.flush_pending()?;
        self.flush_text(true)?;
        let Some(frame) = self.stack.pop() else {
            return Err(state("end_element with no element open"));
        };
        self.bindings.truncate(frame.ns_mark);
        let Some(open) = frame.open else { return Ok(()) };
        let td = self.schema.ty(open.ty);
        let prods = td.state(open.state);
        let ends = if open.empty {
            // Without content, all that can be missing is an attribute.
            open.state >= td.content
                || prods.iter().any(|p| {
                    !matches!(
                        p.term,
                        Terminal::AT(_) | Terminal::AtUri(_) | Terminal::AtAny
                    )
                })
        } else {
            can_end(prods)
        };
        if !ends {
            return Err(invalid("missing required content or attribute"));
        }
        Ok(())
    }
}

fn can_end(prods: &[IProd]) -> bool {
    prods.iter().any(|p| p.term == Terminal::EE)
}

/// The Boolean an `xsi:nil` gives.
fn nil_value(val: &OwnedValue) -> Result<bool> {
    let val = val.as_value();
    if let Some(b) = val.as_bool() {
        return Ok(b);
    }
    lexical::parse_bool(&engine::lexical_string(&val)?)
        .map(|(b, _)| b)
        .ok_or_else(|| invalid("xsi:nil is not a Boolean"))
}

/// The production for a name: its own, else its namespace's wildcard,
/// else `any`.
fn first(
    prods: &[IProd],
    name: impl Fn(Terminal) -> bool,
    namespace: impl Fn(Terminal) -> bool,
    any: Terminal,
) -> Option<&IProd> {
    prods
        .iter()
        .find(|p| name(p.term))
        .or_else(|| prods.iter().find(|p| namespace(p.term)))
        .or_else(|| prods.iter().find(|p| p.term == any))
}

impl EventSink for Validator<'_> {
    fn event(&mut self, ev: &Event<'_>) -> Result<()> {
        if self.done {
            return Err(state("event after end_document"));
        }
        match *ev {
            Event::StartDocument => {
                if replace(&mut self.started, true) {
                    return Err(state("duplicate start_document"));
                }
            }
            Event::EndDocument => self.end_document()?,
            Event::StartElement(name) => {
                self.started = true;
                self.flush_pending()?;
                self.flush_text(false)?;
                self.pending = Some(PendingTag {
                    name: name.to_owned(),
                    ns: Vec::new(),
                    attrs: Vec::new(),
                });
            }
            Event::Namespace(ns) => {
                if let Some(tag) = &mut self.pending {
                    tag.ns.push((ns.prefix.into(), ns.uri.into()));
                }
            }
            Event::Attribute(name, ref value) => {
                let Some(tag) = &mut self.pending else {
                    return Err(state("attribute outside start tag"));
                };
                tag.attrs.push((name.to_owned(), value.to_owned()));
            }
            Event::Characters(ref value) => {
                self.flush_pending()?;
                let text = match value.as_str() {
                    Some(s) => Cow::Borrowed(s),
                    None => Cow::Owned(engine::lexical_string(value)?),
                };
                match self.stack.last_mut() {
                    Some(Frame { open: Some(open), .. }) => {
                        open.text.push_str(&text);
                    }
                    None if !is_xml_ws(&text) => {
                        return Err(invalid(
                            "character data outside root element",
                        ));
                    }
                    _ => {}
                }
            }
            Event::EndElement(_) => self.end_element()?,
            Event::Comment(_)
            | Event::ProcessingInstruction { .. }
            | Event::Doctype(_)
            | Event::EntityReference(_)
            | Event::SelfContained => self.flush_pending()?,
        }
        Ok(())
    }
}

#[cfg(feature = "dom")]
pub(crate) fn validate_dom<'g>(
    doc: &crate::dom::Document<'_>,
    root: Option<crate::dom::NodeId>,
    grammars: &'g Grammars<'g>,
    mode: ValidationMode,
    expected_type: Option<TypeId>,
) -> Result<ValidationResult> {
    let mut v = match expected_type {
        Some(ty) => Validator::with_type(grammars, ty)?,
        None => Validator::new(grammars, mode)?,
    };
    let mut result = ValidationResult::default();
    let Some(start) = root else {
        v.end_document()?;
        return Ok(result);
    };
    walk(doc, start, &mut v, &mut result)?;
    v.end_document()?;
    Ok(result)
}

#[cfg(feature = "dom")]
fn walk(
    doc: &crate::dom::Document<'_>,
    root: crate::dom::NodeId,
    v: &mut Validator<'_>,
    out: &mut ValidationResult,
) -> Result<()> {
    let mut node = root;
    loop {
        enter(doc, node, v, out)?;
        if let Some(child) = doc.first_child(node) {
            node = child;
            continue;
        }
        loop {
            if doc.kind(node) == crate::dom::NodeKind::Element {
                v.end_element()?;
            }
            if node == root {
                return Ok(());
            }
            if let Some(next) = doc.next_sibling(node) {
                node = next;
                break;
            }
            let Some(parent) = doc.parent(node) else { return Ok(()) };
            node = parent;
        }
    }
}

/// A text node, or an element's start tag and types.
#[cfg(feature = "dom")]
fn enter(
    doc: &crate::dom::Document<'_>,
    node: crate::dom::NodeId,
    v: &mut Validator<'_>,
    out: &mut ValidationResult,
) -> Result<()> {
    match doc.kind(node) {
        crate::dom::NodeKind::Element => {}
        crate::dom::NodeKind::Text => {
            let text = doc.content(node);
            return v.event(&Event::Characters(Value::Str(&text)));
        }
        _ => return Ok(()),
    }
    let name =
        doc.name(node).ok_or_else(|| invalid("element without a name"))?;
    v.event(&Event::StartElement(name))?;
    for (prefix, uri) in doc.namespaces(node) {
        v.event(&Event::Namespace(crate::event::NsDecl {
            prefix: prefix.unwrap_or(""),
            uri,
            local_element_ns: false,
        }))?;
    }
    let mut attrs = Vec::new();
    for attr in doc.attributes(node) {
        let name = doc
            .name(attr)
            .ok_or_else(|| invalid("attribute without a name"))?;
        let val = doc.content(attr);
        v.event(&Event::Attribute(name, Value::Str(&val)))?;
        attrs.push(attr);
    }
    v.flush_pending()?;
    out.element_types.extend(v.last_element_type.take().map(|ty| (node, ty)));
    out.attribute_types
        .extend(v.last_attr_types.drain(..).map(|(i, ty)| (attrs[i], ty)));
    out.element_type_ids.extend(v.last_type_id.take().map(|ty| (node, ty)));
    out.attribute_type_ids
        .extend(v.last_attr_type_ids.drain(..).map(|(i, ty)| (attrs[i], ty)));
    Ok(())
}
