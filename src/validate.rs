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

use alloc::string::String;
use alloc::vec::Vec;

use crate::engine::{self, Slot};
use crate::event::Event;
use crate::grammar::informed::{Schema, SimpleTypeId, TypeId};
use crate::grammar::{Grammars, Terminal};
use crate::lexical;
use crate::name::OwnedName;
use crate::stream::EventSink;
use crate::value::{OwnedValue, Value};
use crate::{Error, ErrorKind, NameId, Result};

const XSI_NS: &str = "http://www.w3.org/2001/XMLSchema-instance";

fn invalid(detail: &'static str) -> Error {
    Error::new(ErrorKind::Unencodable, detail)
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

enum AttrVal {
    Text(String),
    QName(OwnedName),
    Typed(OwnedValue),
}

impl AttrVal {
    fn from_value(v: &Value<'_>) -> Result<Self> {
        match v {
            Value::QName(n) => Ok(AttrVal::QName(n.to_owned())),
            Value::Str(s) => Ok(AttrVal::Text((*s).into())),
            _ => Ok(AttrVal::Typed(v.to_owned())),
        }
    }

    fn as_value(&self) -> Value<'_> {
        match self {
            AttrVal::Text(s) => Value::Str(s),
            AttrVal::QName(n) => Value::QName(n.as_name()),
            AttrVal::Typed(v) => v.as_value(),
        }
    }
}

struct PendingTag {
    name: OwnedName,
    ns: Vec<(String, String)>,
    attrs: Vec<(OwnedName, AttrVal)>,
}

enum Frame {
    Informed {
        ty: TypeId,
        state: u32,
        empty: bool,
        nillable: bool,
        pending_text: String,
        ns_mark: usize,
    },
    Lax {
        ns_mark: usize,
    },
}

/// Type annotations collected by validating a
/// [`dom::Document`](crate::dom::Document) subtree.
///
/// ```
/// use exi::validate::ValidationResult;
/// let r = ValidationResult::default();
/// assert!(r.element_types.is_empty());
/// assert!(r.attribute_types.is_empty());
/// ```
#[cfg(feature = "dom")]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ValidationResult {
    pub element_types: Vec<(crate::dom::NodeId, OwnedName)>,
    pub attribute_types: Vec<(crate::dom::NodeId, OwnedName)>,
}

/// Validates `text` against simple type `ty`, checking union members,
/// list item types, and recorded restriction facets.
pub(crate) fn check_simple_facets(
    schema: &Schema,
    ty: SimpleTypeId,
    text: &str,
) -> Result<OwnedValue> {
    check_simple_facets_depth(schema, ty, text, 0)
}

fn valid_duration(text: &str, local: &str) -> bool {
    let s = text.trim();
    let s = s.strip_prefix('-').unwrap_or(s);
    let Some(rest) = s.strip_prefix('P') else {
        return false;
    };
    let (date, time) = match rest.split_once('T') {
        Some((d, t)) => {
            if t.is_empty() {
                return false;
            }
            (d, Some(t))
        }
        None => (rest, None),
    };
    if local == "dayTimeDuration" && (date.contains('Y') || date.contains('M'))
    {
        return false;
    }
    if local == "yearMonthDuration" && (date.contains('D') || time.is_some()) {
        return false;
    }
    let mut has_part = false;
    let check_part =
        |part: &str, allowed: &[u8], allow_frac: bool| -> Option<bool> {
            let mut saw = false;
            let mut i = 0;
            let bytes = part.as_bytes();
            let mut last_rank = 0usize;
            while i < bytes.len() {
                let start = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                if i == start {
                    return None;
                }
                let mut frac = false;
                if i < bytes.len() && bytes[i] == b'.' {
                    if !allow_frac {
                        return None;
                    }
                    frac = true;
                    i += 1;
                    let fstart = i;
                    while i < bytes.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                    if i == fstart {
                        return None;
                    }
                }
                if i >= bytes.len() {
                    return None;
                }
                let designator = bytes[i];
                let rank = allowed.iter().position(|&b| b == designator)? + 1;
                if rank <= last_rank || (frac && designator != b'S') {
                    return None;
                }
                last_rank = rank;
                i += 1;
                saw = true;
            }
            Some(saw)
        };
    if let Some(saw) = check_part(date, b"YMD", false) {
        has_part |= saw;
    } else {
        return false;
    }
    if let Some(t) = time {
        if let Some(saw) = check_part(t, b"HMS", true) {
            has_part |= saw;
        } else {
            return false;
        }
    }
    has_part
}

fn check_simple_facets_depth(
    schema: &Schema,
    ty: SimpleTypeId,
    text: &str,
    depth: usize,
) -> Result<OwnedValue> {
    if depth > 32 {
        return Err(invalid("simple type nesting limit exceeded"));
    }
    let meta = schema.simple_meta(ty);
    if let Some(meta) = meta {
        if !meta.union_members.is_empty() {
            for &member in &meta.union_members {
                if let Ok(val) =
                    check_simple_facets_depth(schema, member, text, depth + 1)
                {
                    if !meta.enumerations.is_empty()
                        && !meta
                            .enumerations
                            .iter()
                            .any(|e| e.as_ref() == text.trim())
                    {
                        return Err(invalid("value not in enumeration"));
                    }
                    return Ok(val);
                }
            }
            return Err(invalid("value does not match any union member"));
        }
    }
    if let crate::grammar::informed::Representation::List(item) =
        schema.rep(ty)
    {
        let mut items = Vec::new();
        for word in text.split_ascii_whitespace() {
            items.push(check_simple_facets_depth(
                schema,
                *item,
                word,
                depth + 1,
            )?);
        }
        if let Some(meta) = meta {
            let n = items.len();
            if meta.length.is_some_and(|l| n != l)
                || meta.min_length.is_some_and(|l| n < l)
                || meta.max_length.is_some_and(|l| n > l)
            {
                return Err(invalid("list length out of bounds"));
            }
            if !meta.enumerations.is_empty() {
                let norm: String = text
                    .split_ascii_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                if !meta.enumerations.iter().any(|e| {
                    let en: String = e
                        .split_ascii_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                    en == norm
                }) {
                    return Err(invalid("value not in enumeration"));
                }
            }
        }
        return Ok(OwnedValue::List(items));
    }
    let prepared = engine::prepare(
        Some(schema),
        Slot::Typed(ty),
        &Value::Str(text),
    )?;
    let val = prepared.into_value(schema, ty);
    let mut cur = Some(ty);
    for _ in 0..32 {
        let Some(id) = cur else { break };
        if let Some(name) = schema.simple_name(id) {
            let n = name.as_name();
            if n.uri() == "http://www.w3.org/2001/XMLSchema"
                && matches!(
                    n.local_name(),
                    "duration" | "dayTimeDuration" | "yearMonthDuration"
                )
            {
                if !valid_duration(text, n.local_name()) {
                    return Err(invalid("invalid duration"));
                }
                break;
            }
        }
        cur = schema.simple_meta(id).and_then(|m| m.base);
    }
    if let Some(meta) = meta {
        let len = match &val {
            OwnedValue::Binary(b, _) => b.len(),
            _ => text.chars().count(),
        };
        if !matches!(
            val,
            OwnedValue::Int(_)
                | OwnedValue::BigInt(_)
                | OwnedValue::Decimal(_)
                | OwnedValue::BigDecimal(_)
                | OwnedValue::Float(_)
                | OwnedValue::Bool(_)
                | OwnedValue::BoolDigit(_)
        ) && (meta.length.is_some_and(|l| len != l)
            || meta.min_length.is_some_and(|l| len < l)
            || meta.max_length.is_some_and(|l| len > l))
        {
            return Err(invalid("value length out of bounds"));
        }
        let int_val = match &val {
            OwnedValue::Int(i) => Some(*i as i128),
            OwnedValue::BigInt(s) => s.parse::<i128>().ok(),
            _ => None,
        };
        if let Some(i) = int_val {
            if meta.min_int.is_some_and(|m| i < m)
                || meta.max_int.is_some_and(|m| i > m)
            {
                return Err(invalid("integer value out of bounds"));
            }
        } else if matches!(
            val,
            OwnedValue::Decimal(_)
                | OwnedValue::BigDecimal(_)
                | OwnedValue::Float(_)
        ) {
            if let Ok(f) = text.trim().parse::<f64>() {
                if !f.is_nan()
                    && (meta.min_inclusive.is_some_and(|m| f < m)
                        || meta.max_inclusive.is_some_and(|m| f > m)
                        || meta.min_exclusive.is_some_and(|m| f <= m)
                        || meta.max_exclusive.is_some_and(|m| f >= m))
                {
                    return Err(invalid("numeric value out of bounds"));
                }
            }
        }
        if !meta.enumerations.is_empty()
            && !meta
                .enumerations
                .iter()
                .any(|e| e.as_ref() == text || e.as_ref() == text.trim())
        {
            return Err(invalid("value not in enumeration"));
        }
    }
    Ok(val)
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
            return Err(Error::new(
                ErrorKind::State,
                "end_document called twice",
            ));
        }
        self.flush_pending()?;
        if !self.stack.is_empty() {
            return Err(Error::new(
                ErrorKind::State,
                "end_document while elements are open",
            ));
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

    #[cfg(feature = "dom")]
    pub(crate) fn take_last_element_type(&mut self) -> Option<OwnedName> {
        self.last_element_type.take()
    }

    #[cfg(feature = "dom")]
    pub(crate) fn take_last_attr_types(&mut self) -> Vec<(usize, OwnedName)> {
        core::mem::take(&mut self.last_attr_types)
    }

    fn resolve_qname(
        &self,
        text: &str,
        ns: &[(String, String)],
    ) -> Option<OwnedName> {
        let text = text.trim();
        if text.is_empty()
            || text.starts_with(':')
            || text.ends_with(':')
            || text.contains(char::is_whitespace)
            || text.matches(':').nth(1).is_some()
        {
            return None;
        }
        let local_ns = ns.iter().rev().map(|(p, u)| (p.as_str(), u.as_str()));
        let outer =
            self.bindings.iter().rev().map(|(p, u)| (p.as_str(), u.as_str()));
        Some(engine::resolve_qname(text, local_ns.chain(outer)).to_owned())
    }

    fn name_id(&self, uri: &str, local: &str) -> Option<NameId> {
        self.grammars.set().name_id(uri, local)
    }

    fn uri_matches(&self, uid: u32, uri: &str) -> bool {
        self.grammars.set().uri_matches(uid, uri)
    }

    fn check_value(&self, ty: SimpleTypeId, v: &Value<'_>) -> Result<()> {
        if let Value::Str(text) = v {
            check_simple_facets(self.schema, ty, text)?;
            return Ok(());
        }
        engine::prepare(Some(self.schema), Slot::Typed(ty), v)?;
        Ok(())
    }

    fn flush_text(&mut self, on_end: bool) -> Result<()> {
        let Some(Frame::Informed { ty, state, empty, pending_text, .. }) =
            self.stack.last_mut()
        else {
            return Ok(());
        };
        let text = core::mem::take(pending_text);
        if text.is_empty() {
            if on_end && !*empty {
                let st = self.schema.ty(*ty).state(*state);
                if st.iter().any(|p| p.term == Terminal::EE) {
                    return Ok(());
                }
                if let Some(ch) = st.iter().find(|p| p.term == Terminal::CH) {
                    if let Some(sty) = ch.ty {
                        check_simple_facets(self.schema, sty, "")?;
                    }
                    let next = self.schema.ty(*ty).state(ch.next);
                    if next.iter().any(|p| p.term == Terminal::EE) {
                        *state = ch.next;
                        return Ok(());
                    }
                }
                return Err(invalid("missing required element content"));
            }
            return Ok(());
        }
        if *empty {
            if is_xml_ws(&text) {
                return Ok(());
            }
            return Err(invalid("character data in xsi:nil element"));
        }
        let st = self.schema.ty(*ty).state(*state);
        if let Some(ch) = st.iter().find(|p| p.term == Terminal::CH) {
            if let Some(sty) = ch.ty {
                check_simple_facets(self.schema, sty, &text)?;
            }
            *state = ch.next;
            Ok(())
        } else if is_xml_ws(&text) {
            Ok(())
        } else {
            Err(invalid("unexpected character data"))
        }
    }

    pub(crate) fn flush_pending(&mut self) -> Result<()> {
        let Some(tag) = self.pending.take() else {
            return Ok(());
        };
        self.last_element_type = None;
        self.last_attr_types.clear();

        let ns_mark = self.bindings.len();
        self.bindings.extend(tag.ns.iter().cloned());

        // Determine element declaration / frame from parent.
        let id = self.name_id(&tag.name.uri, &tag.name.local);
        let frame = if self.stack.is_empty() {
            if self.rooted {
                return Err(Error::new(
                    ErrorKind::State,
                    "a second document element",
                ));
            }
            self.rooted = true;
            if let Some(ty) = self.expected_root_type {
                Frame::Informed {
                    ty,
                    state: 0,
                    empty: false,
                    nillable: false,
                    pending_text: String::new(),
                    ns_mark,
                }
            } else if let Some(eid) =
                id.and_then(|i| self.schema.global_named(i))
            {
                let def = self.schema.elem(eid);
                Frame::Informed {
                    ty: def.ty,
                    state: 0,
                    empty: false,
                    nillable: def.nillable,
                    pending_text: String::new(),
                    ns_mark,
                }
            } else if self.mode == ValidationMode::Lax {
                Frame::Lax { ns_mark }
            } else {
                return Err(invalid("undeclared root element"));
            }
        } else {
            match self.stack.last() {
                Some(Frame::Lax { .. }) => {
                    if let Some(eid) =
                        id.and_then(|i| self.schema.global_named(i))
                    {
                        let def = self.schema.elem(eid);
                        Frame::Informed {
                            ty: def.ty,
                            state: 0,
                            empty: false,
                            nillable: def.nillable,
                            pending_text: String::new(),
                            ns_mark,
                        }
                    } else {
                        Frame::Lax { ns_mark }
                    }
                }
                Some(Frame::Informed { ty, state, empty, .. }) => {
                    if *empty {
                        return Err(invalid(
                            "child element inside xsi:nil element",
                        ));
                    }
                    let prods = self.schema.ty(*ty).state(*state);
                    let matched = id
                        .and_then(|i| {
                            prods.iter().find(|p| p.term == Terminal::SE(i))
                        })
                        .or_else(|| {
                            prods.iter().find(|p| match p.term {
                                Terminal::SeUri(uid) => {
                                    self.uri_matches(uid, &tag.name.uri)
                                }
                                _ => false,
                            })
                        })
                        .or_else(|| {
                            prods.iter().find(|p| p.term == Terminal::SeAny)
                        });
                    let Some(prod) = matched else {
                        return Err(invalid("unexpected child element"));
                    };
                    let next = prod.next;
                    let elem = prod.elem.or_else(|| {
                        id.and_then(|i| self.schema.global_named(i))
                    });
                    if let Some(Frame::Informed { state, .. }) =
                        self.stack.last_mut()
                    {
                        *state = next;
                    }
                    if let Some(eid) = elem {
                        let def = self.schema.elem(eid);
                        Frame::Informed {
                            ty: def.ty,
                            state: 0,
                            empty: false,
                            nillable: def.nillable,
                            pending_text: String::new(),
                            ns_mark,
                        }
                    } else {
                        Frame::Lax { ns_mark }
                    }
                }
                None => unreachable!(),
            }
        };

        self.stack.push(frame);
        self.validate_attrs(&tag)?;
        if let Some(Frame::Informed { ty, .. }) = self.stack.last() {
            let td = self.schema.ty(*ty);
            self.last_element_type = td.name.clone().or_else(|| {
                td.state(td.content)
                    .iter()
                    .find(|p| p.term == Terminal::CH)
                    .and_then(|p| p.ty)
                    .and_then(|st| self.schema.simple_name(st).cloned())
            });
        }
        Ok(())
    }

    fn validate_attrs(&mut self, tag: &PendingTag) -> Result<()> {
        let mut xsi_type: Option<(usize, &AttrVal)> = None;
        let mut xsi_nil: Option<&AttrVal> = None;
        let mut normal: Vec<(usize, &OwnedName, &AttrVal)> = Vec::new();
        for (idx, (name, val)) in tag.attrs.iter().enumerate() {
            if &*name.uri == XSI_NS {
                match &*name.local {
                    "type" => xsi_type = Some((idx, val)),
                    "nil" => xsi_nil = Some(val),
                    "schemaLocation" | "noNamespaceSchemaLocation" => {}
                    _ => normal.push((idx, name, val)),
                }
            } else {
                normal.push((idx, name, val));
            }
        }

        if let Some(Frame::Lax { .. }) = self.stack.last() {
            for (idx, name, val) in normal {
                if let Some(st) = self
                    .name_id(&name.uri, &name.local)
                    .and_then(|id| self.schema.global_attribute(id))
                {
                    self.check_value(st, &val.as_value())?;
                    if let Some(tname) = self.schema.simple_name(st) {
                        self.last_attr_types.push((idx, tname.clone()));
                    }
                }
            }
            return Ok(());
        }

        // Apply xsi:type first if present.
        if let Some((_, val)) = xsi_type {
            let qname = match val {
                AttrVal::QName(q) => q.clone(),
                _ => {
                    let s = engine::lexical_string(&val.as_value())?;
                    self.resolve_qname(&s, &tag.ns)
                        .ok_or_else(|| invalid("invalid xsi:type QName"))?
                }
            };
            let new_ty = self
                .schema
                .type_named(&qname.uri, &qname.local)
                .ok_or_else(|| invalid("unknown xsi:type"))?;
            if let Some(Frame::Informed { ty, state, .. }) =
                self.stack.last_mut()
            {
                if !self.schema.derives_from(new_ty, *ty) {
                    return Err(invalid(
                        "xsi:type does not derive from declared type",
                    ));
                }
                *ty = new_ty;
                *state = 0;
            }
        }

        // Apply xsi:nil if present.
        if let Some(val) = xsi_nil {
            let b = match val {
                AttrVal::Typed(OwnedValue::Bool(b))
                | AttrVal::Typed(OwnedValue::BoolDigit(b)) => *b,
                _ => {
                    let s = engine::lexical_string(&val.as_value())?;
                    lexical::parse_bool(&s)
                        .map(|(b, _)| b)
                        .ok_or_else(|| invalid("xsi:nil is not a Boolean"))?
                }
            };
            if let Some(Frame::Informed { nillable, empty, .. }) =
                self.stack.last_mut()
            {
                if !*nillable {
                    return Err(invalid("xsi:nil on non-nillable element"));
                }
                *empty |= b;
            }
        }

        // Match remaining attributes in EXI's sorted (local, uri)
        // order.
        normal.sort_by(|a, b| {
            (&*a.1.local, &*a.1.uri).cmp(&(&*b.1.local, &*b.1.uri))
        });
        for (idx, name, val) in normal {
            let id = self.name_id(&name.uri, &name.local);
            let (ty, state) = match self.stack.last() {
                Some(Frame::Informed { ty, state, .. }) => (*ty, *state),
                _ => continue,
            };
            let prods = self.schema.ty(ty).state(state);
            let matched = id
                .and_then(|i| prods.iter().find(|p| p.term == Terminal::AT(i)))
                .or_else(|| {
                    prods.iter().find(|p| match p.term {
                        Terminal::AtUri(uid) => {
                            self.uri_matches(uid, &name.uri)
                        }
                        _ => false,
                    })
                })
                .or_else(|| prods.iter().find(|p| p.term == Terminal::AtAny));
            let Some(prod) = matched else {
                return Err(invalid("undeclared attribute"));
            };
            let next = prod.next;
            let st = prod
                .ty
                .or_else(|| id.and_then(|i| self.schema.global_attribute(i)));
            if let Some(st) = st {
                self.check_value(st, &val.as_value())?;
                if let Some(tname) = self.schema.simple_name(st) {
                    self.last_attr_types.push((idx, tname.clone()));
                }
            }
            if let Some(Frame::Informed { state, .. }) = self.stack.last_mut()
            {
                *state = next;
            }
        }
        Ok(())
    }
}

impl EventSink for Validator<'_> {
    fn event(&mut self, ev: &Event<'_>) -> Result<()> {
        if self.done {
            return Err(Error::new(
                ErrorKind::State,
                "event after end_document",
            ));
        }
        match *ev {
            Event::StartDocument => {
                if self.started {
                    return Err(Error::new(
                        ErrorKind::State,
                        "duplicate start_document",
                    ));
                }
                self.started = true;
                Ok(())
            }
            Event::EndDocument => self.end_document(),
            Event::StartElement(name) => {
                self.started = true;
                self.flush_pending()?;
                self.flush_text(false)?;
                self.pending = Some(PendingTag {
                    name: name.to_owned(),
                    ns: Vec::new(),
                    attrs: Vec::new(),
                });
                Ok(())
            }
            Event::Namespace(ns) => {
                if let Some(tag) = &mut self.pending {
                    tag.ns.push((ns.prefix.into(), ns.uri.into()));
                }
                Ok(())
            }
            Event::Attribute(name, ref value) => {
                let Some(tag) = &mut self.pending else {
                    return Err(Error::new(
                        ErrorKind::State,
                        "attribute outside start tag",
                    ));
                };
                tag.attrs.push((name.to_owned(), AttrVal::from_value(value)?));
                Ok(())
            }
            Event::Characters(ref value) => {
                self.flush_pending()?;
                let text = match value.as_str() {
                    Some(s) => s.into(),
                    None => engine::lexical_string(value)?,
                };
                if let Some(Frame::Informed { pending_text, .. }) =
                    self.stack.last_mut()
                {
                    pending_text.push_str(&text);
                } else if self.stack.is_empty() && !is_xml_ws(&text) {
                    return Err(invalid(
                        "character data outside root element",
                    ));
                }
                Ok(())
            }
            Event::EndElement(_) => {
                self.flush_pending()?;
                self.flush_text(true)?;
                let Some(frame) = self.stack.pop() else {
                    return Err(Error::new(
                        ErrorKind::State,
                        "end_element with no element open",
                    ));
                };
                match frame {
                    Frame::Informed { ty, state, empty, ns_mark, .. } => {
                        self.bindings.truncate(ns_mark);
                        let td = self.schema.ty(ty);
                        let st = td.state(state);
                        let can_end = if empty {
                            state >= td.content
                                || st.iter().any(|p| {
                                    !matches!(
                                        p.term,
                                        Terminal::AT(_)
                                            | Terminal::AtUri(_)
                                            | Terminal::AtAny
                                    )
                                })
                        } else {
                            st.iter().any(|p| p.term == Terminal::EE)
                                || (empty && state < td.content)
                        };
                        if !can_end {
                            return Err(invalid(
                                "missing required content or attribute",
                            ));
                        }
                    }
                    Frame::Lax { ns_mark } => {
                        self.bindings.truncate(ns_mark);
                    }
                }
                Ok(())
            }
            Event::Comment(_)
            | Event::ProcessingInstruction { .. }
            | Event::Doctype(_)
            | Event::EntityReference(_)
            | Event::SelfContained => {
                self.flush_pending()?;
                Ok(())
            }
        }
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
    id: crate::dom::NodeId,
    v: &mut Validator<'_>,
    out: &mut ValidationResult,
) -> Result<()> {
    use crate::dom::NodeKind;
    match doc.kind(id) {
        NodeKind::Element => {
            let name = doc
                .name(id)
                .ok_or_else(|| invalid("element without a name"))?;
            v.event(&Event::StartElement(name))?;
            for (prefix, uri) in doc.namespaces(id) {
                v.event(&Event::Namespace(crate::event::NsDecl {
                    prefix: prefix.unwrap_or(""),
                    uri,
                    local_element_ns: false,
                }))?;
            }
            let mut attr_ids = Vec::new();
            for aid in doc.attributes(id) {
                let aname = doc
                    .name(aid)
                    .ok_or_else(|| invalid("attribute without a name"))?;
                let val = doc.content(aid);
                v.event(&Event::Attribute(aname, Value::Str(&val)))?;
                attr_ids.push(aid);
            }
            v.flush_pending()?;
            if let Some(et) = v.take_last_element_type() {
                out.element_types.push((id, et));
            }
            for (idx, at) in v.take_last_attr_types() {
                if let Some(&aid) = attr_ids.get(idx) {
                    out.attribute_types.push((aid, at));
                }
            }
            for child in doc.children(id) {
                walk(doc, child, v, out)?;
            }
            v.event(&Event::EndElement(name))?;
        }
        NodeKind::Text => {
            let text = doc.content(id);
            v.event(&Event::Characters(Value::Str(&text)))?;
        }
        _ => {}
    }
    Ok(())
}
