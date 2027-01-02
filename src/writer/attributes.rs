// src/writer/attributes.rs
//
// EXI start tag and attribute writing
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Pending start tags, namespace bindings, and attribute value coding.

use alloc::vec::Vec;
use core::cmp::Ordering;

use super::{
    DeviationKind, Held, HeldName, HeldValue, Tag, WriteCode, Writer, state,
    unencodable,
};
use crate::coding::{Sink, names};
use crate::engine::{self, Code, FrameKind, Prepared, Slot, err};
use crate::event::NsDecl;
use crate::grammar::Terminal;
use crate::grammar::informed::{SimpleTypeId, TypeId};
use crate::name::{Name, XSI_NS};
use crate::value::{OwnedValue, Value};
use crate::{ErrorKind, NameId, OwnedName, Result};

/// Where an attribute goes in a start tag: `xsi:type`, `xsi:nil`, then
/// the others, with `sort_names` by the first octets of their names.
/// Equal ranks need [`by_name`].
pub(super) fn attr_rank(name: Name<'_>, sort_names: bool) -> (u8, u64) {
    match (name.uri(), name.local_name()) {
        (XSI_NS, "type") => (0, 0),
        (XSI_NS, "nil") => (1, 0),
        (_, local) if sort_names => {
            let mut head = [0; 8];
            for (to, from) in head.iter_mut().zip(local.bytes()) {
                *to = from;
            }
            (2, u64::from_be_bytes(head))
        }
        _ => (2, 0),
    }
}

pub(super) fn by_name(a: Name<'_>, b: Name<'_>) -> Ordering {
    (a.local_name(), a.uri()).cmp(&(b.local_name(), b.uri()))
}

/// Sets `order` to the places of `n` attributes in the order `cmp`
/// gives.
pub(super) fn sort_attrs(
    order: &mut Vec<usize>,
    n: usize,
    cmp: impl Fn(usize, usize) -> Ordering,
) {
    order.clear();
    order.extend(0..n);
    order.sort_by(|&a, &b| cmp(a, b));
}

impl HeldName {
    /// The name of an attribute kept as it was given; no name for a
    /// declared one.
    fn given<'a>(&self, text: &'a str) -> Name<'a> {
        let HeldName::Given { uri, local, prefix } = self else {
            return Name::local("");
        };
        let n = Name::new(&text[uri.clone()], &text[local.clone()]);
        match prefix {
            Some(p) => n.with_prefix(&text[p.clone()]),
            None => n,
        }
    }
}

impl<'g, S: Sink> Writer<'g, S> {
    fn resolve_qname(&self, text: &str) -> Option<OwnedName> {
        let bindings = self
            .bindings
            .iter()
            .rev()
            .map(|(p, u, _)| (p.as_str(), u.as_str()));
        engine::parse_qname(text, bindings).map(|n| n.to_owned())
    }

    /// A value for a QName slot: a QName, or text resolved with the
    /// bindings in scope.
    fn qname_value(&self, v: &Value<'_>) -> Result<OwnedValue> {
        match v {
            Value::QName(n) => Ok(OwnedValue::QName(n.to_owned())),
            _ => {
                let text = engine::lexical_string(v)?;
                self.resolve_qname(&text).map(OwnedValue::QName).ok_or_else(
                    || unencodable("xsi:type needs a QName value"),
                )
            }
        }
    }

    /// The slot and prepared value of an attribute against the current
    /// state; refuses (`Unencodable`) before anything is written.
    fn prepare_attr<'a>(
        &self,
        t: Terminal,
        code: Code<'g>,
        n: Name<'_>,
        v: &Value<'a>,
    ) -> Result<(Slot, Prepared<'a>, Option<TypeId>)> {
        let id = match t {
            Terminal::AT(id) => Some(id),
            // Without a schema only xsi:type has a type.
            _ if self.st.schema.is_none() => {
                n.is(XSI_NS, "type").then_some(engine::XSI_TYPE)
            }
            // AT(*) types a global attribute by its name.
            _ => self.tables.find_name(n.uri(), n.local_name()),
        }
        .unwrap_or(NameId { uri: u32::MAX, local: u32::MAX });
        let slot = self.st.at_slot(t, code, id);
        let prepared = match slot {
            Slot::QName | Slot::TypeName => {
                let owned = self.qname_value(v)?;
                engine::prepare(self.st.schema, slot, &owned.as_value())?
                    .into_owned()
            }
            _ => {
                let p = engine::prepare(self.st.schema, slot, v)?;
                match self.cfg.canonical {
                    true => self.white_space(slot, p),
                    false => p,
                }
            }
        };
        let ty = match &prepared {
            Prepared::QName(uri, local, _) => self.st.xsi_type(uri, local),
            Prepared::Str(text, _) if slot == Slot::TypeText => {
                // Only declarations the stream carries: the reader
                // resolves the prefix with those.
                let n = self
                    .st
                    .prefixes()
                    .then(|| self.resolve_qname(text))
                    .flatten()
                    .unwrap_or_else(|| OwnedName::new("", text.trim()));
                self.st.xsi_type(&n.uri, &n.local)
            }
            _ => None,
        };
        Ok((slot, prepared, ty))
    }

    /// Writes an attribute now, in the current state.
    pub(super) fn write_attr(
        &mut self,
        n: Name<'_>,
        v: &Value<'_>,
    ) -> Result<()> {
        let loose = self.informed_non_strict();
        let informed = matches!(
            self.st.stack.last().map(|f| f.kind),
            Some(engine::FrameKind::Informed { .. })
        );
        if informed && n.is(XSI_NS, "nil") && !self.st.lexical() {
            // Non-strict streams can encode non-Boolean nil values as
            // untyped attributes.
            match engine::prepare(None, Slot::Nil, v) {
                Err(_) if loose => {
                    let code = self
                        .find_added(Terminal::AtAny, 3)?
                        .ok_or_else(|| {
                            err(
                                ErrorKind::Internal,
                                "no AT(*) [untyped value] production",
                            )
                        })?;
                    return self.write_attr_as(
                        Terminal::AtAny,
                        code,
                        Slot::Str,
                        engine::prepare(None, Slot::Str, v)?,
                        None,
                        n,
                    );
                }
                _ => {}
            }
        }
        #[cfg(feature = "profile")]
        if self.st.is_capped_builtin() && n.is(XSI_NS, "type") {
            let code = self
                .find_added(Terminal::AtAny, 2)?
                .ok_or_else(|| err(ErrorKind::Internal, "no AT(*) production"))?;
            let (slot, prepared, ty) =
                self.prepare_attr(Terminal::AtAny, code.code, n, v)?;
            return self.write_attr_as(
                Terminal::AtAny,
                code,
                slot,
                prepared,
                ty,
                n,
            );
        }
        let (t, code) =
            self.match_name(n.uri(), n.local_name(), false)?.ok_or_else(
                || unencodable("no production for this attribute here"),
            )?;
        let (t, code, slot, prepared, ty) =
            match self.prepare_attr(t, code.code, n, v) {
                Ok((slot, prepared, ty)) => (t, code, slot, prepared, ty),
                // Not strict: a value its type cannot hold goes
                // untyped, through the declared attribute's AT [untyped
                // value] production, or AT(*)'s.
                Err(e) if e.kind() == ErrorKind::Unencodable && loose => {
                    let (t2, code2) = match self.find_added(t, 3)? {
                        Some(c) if matches!(t, Terminal::AT(_)) => (t, c),
                        _ => (
                            Terminal::AtAny,
                            self.find_added(Terminal::AtAny, 3)?.ok_or(e)?,
                        ),
                    };
                    (
                        t2,
                        code2,
                        Slot::Str,
                        engine::prepare(None, Slot::Str, v)?,
                        None,
                    )
                }
                Err(e) => return Err(e),
            };
        self.write_attr_as(t, code, slot, prepared, ty, n)
    }

    /// Whether the grammars want attributes in the order of their
    /// names.
    pub(super) fn sort_names(&self) -> bool {
        self.st.schema.is_some() || self.cfg.canonical
    }

    /// Writes an attribute that waited, with its text in `text`.
    fn write_held(&mut self, text: &str, a: &mut Held) -> Result<()> {
        let (id, ty) = match a.name {
            HeldName::Declared(id, ty) => (id, ty),
            HeldName::Given { .. } => {
                let n = a.name.given(text);
                return match &a.value {
                    HeldValue::Given(v) => self.write_attr(n, &v.as_value()),
                    HeldValue::Text(s) => {
                        self.write_attr(n, &Value::Str(&text[s.clone()]))
                    }
                    HeldValue::Ready(_) => {
                        unreachable!("its name is declared")
                    }
                };
            }
        };
        let v = match core::mem::replace(&mut a.value, HeldValue::Text(0..0)) {
            HeldValue::Ready(v) => v,
            HeldValue::Text(s) => Prepared::Str(text[s].into(), None),
            HeldValue::Given(_) => unreachable!("its value is checked"),
        };
        let t = Terminal::AT(id);
        let slot = Slot::Typed(ty);
        if let Some(code) = self.find(t)? {
            if self.st.at_slot(t, code.code, id) == slot {
                // The production has the name.
                let n = Name::local("");
                return self.write_attr_as(t, code, slot, v, None, n);
            }
        }
        let schema = self.st.schema.expect("checked against it");
        let n = self.name_of(id).to_owned();
        self.write_attr(n.as_name(), &v.into_value(schema, ty).as_value())
    }

    fn write_attr_as(
        &mut self,
        t: Terminal,
        code: WriteCode<'g>,
        slot: Slot,
        prepared: Prepared,
        ty: Option<TypeId>,
        n: Name<'_>,
    ) -> Result<()> {
        match (t, code.code.len()) {
            (Terminal::AT(_), 3) => {
                self.deviated(DeviationKind::UntypedValue, code.code, Some(n))
            }
            (Terminal::AtAny | Terminal::AtUri(_), _) if n.uri() != XSI_NS => {
                self.deviated(DeviationKind::Attribute, code.code, Some(n))
            }
            _ => {}
        }
        self.write_code(code)?;
        let (id, _) = self.write_name(t, n)?;
        let prefixes = self.st.prefixes();
        if slot.in_value_channel(id) {
            self.value(id, prepared, prefixes)?;
            return self.st.on_at(t, code.code, id);
        }
        if slot == Slot::Nil {
            let Prepared::Bool(b) = prepared else {
                return Err(err(ErrorKind::Internal, "Boolean expected"));
            };
            crate::coding::datatypes::write_bool(
                &mut self.enc,
                crate::coding::Channel::Structure,
                b,
            )?;
            return self.st.on_xsi_nil(b);
        }
        let mut emit = || {
            engine::emit_value(
                &mut self.enc,
                &mut self.tables,
                id,
                &prepared,
                prefixes,
            )
        };
        match slot {
            Slot::NilText => {
                let Prepared::Str(s, _) = &prepared else {
                    return Err(err(ErrorKind::Internal, "text expected"));
                };
                let (b, _) =
                    crate::lexical::parse_bool(s).ok_or_else(|| {
                        err(ErrorKind::Internal, "Boolean text expected")
                    })?;
                emit()?;
                self.st.on_xsi_nil(b)
            }
            Slot::TypeName | Slot::QName | Slot::TypeText => {
                emit()?;
                self.st.on_xsi_type(t, code.code, ty)
            }
            // A lexical xsi:type is a string, but still part of the
            // structure.
            _ => {
                emit()?;
                self.st.on_at(t, code.code, id)
            }
        }
    }

    /// Writes an NS event now.
    pub(super) fn write_ns(
        &mut self,
        prefix: &str,
        uri: &str,
        local_element_ns: bool,
    ) -> Result<()> {
        let code = self
            .find(Terminal::NS)?
            .ok_or_else(|| state("namespace declaration after content"))?;
        self.write_code(code)?;
        names::write_ns(
            &mut self.enc,
            &mut self.tables,
            NsDecl { prefix, uri, local_element_ns },
        )?;
        self.st.on_misc(Terminal::NS, code.code)
    }

    /// Checks an attribute of the open start tag against the type of
    /// its element. Returns the value when it is ready to write, with
    /// the name and type it is declared with.
    #[allow(clippy::type_complexity)]
    pub(super) fn check_attr<'a>(
        &self,
        n: Name<'_>,
        v: &Value<'a>,
    ) -> Result<Option<(NameId, SimpleTypeId, Prepared<'a>)>> {
        if !self.cfg.options.strict() {
            return Ok(None); // every attribute can be encoded
        }
        let (Some(schema), Some(FrameKind::Informed { ty, nillable, .. })) =
            (self.st.schema, self.st.stack.last().map(|f| f.kind))
        else {
            return Ok(None);
        };
        let mut td = schema.ty(ty);
        if n.uri() == XSI_NS && n.local_name() == "type" && td.castable {
            return self.qname_value(v).map(|_| None);
        }
        // An xsi:type already given changes the type the other
        // attributes belong to. When it may still come, the check waits
        // for the start tag to be written.
        let text = &self.tag.text;
        let cast = self.tag.attrs.iter().find(|a| a.rank.0 == 0);
        match cast {
            Some(a) => {
                let name = match &a.value {
                    HeldValue::Given(v) => self.qname_value(&v.as_value()),
                    HeldValue::Text(s) => {
                        self.qname_value(&Value::Str(&text[s.clone()]))
                    }
                    HeldValue::Ready(_) => unreachable!("only when declared"),
                };
                if let Ok(OwnedValue::QName(q)) = name {
                    if let Some(t) = schema.type_named(
                        q.as_name().uri(),
                        q.as_name().local_name(),
                    ) {
                        td = schema.ty(t);
                    }
                }
            }
            None if td.castable => return Ok(None),
            _ => {}
        }
        if nillable && n.uri() == XSI_NS && n.local_name() == "nil" {
            return engine::prepare(None, Slot::Nil, v).map(|_| None);
        }
        let states = || td.states().take(td.content as usize);
        let first = states().next().unwrap_or(&[]);
        let declared =
            match self.declared_name(first, n.uri(), n.local_name(), false) {
                Some(i) => &first[i],
                None => {
                    let id =
                        self.schema_name(n.uri(), n.local_name()).or_else(
                            || self.tables.find_name(n.uri(), n.local_name()),
                        );
                    let uri = id
                        .map(|id| id.uri)
                        .or_else(|| self.tables.find_uri_str(n.uri()));
                    states()
                        .flatten()
                        .find(|p| match p.term {
                            Terminal::AT(x) => Some(x) == id,
                            Terminal::AtUri(u) => Some(u) == uri,
                            Terminal::AtAny => true,
                            _ => false,
                        })
                        .ok_or_else(|| {
                            unencodable(
                                "attribute not declared for this element",
                            )
                        })?
                }
            };
        let Some(ty) = declared.ty.filter(|_| !self.st.lexical()) else {
            return Ok(None);
        };
        let v = engine::prepare(Some(schema), Slot::Typed(ty), v)?;
        Ok(match declared.term {
            Terminal::AT(id)
                if n.uri() != XSI_NS
                    && !self.cfg.canonical
                    && !matches!(v, Prepared::QName(..)) =>
            {
                Some((id, ty, v))
            }
            _ => None,
        })
    }

    /// Writes SE and enters the element.
    pub(super) fn open_element(
        &mut self,
        term: Terminal,
        code: WriteCode<'g>,
        name: Name<'_>,
    ) -> Result<()> {
        self.write_code(code)?;
        if matches!(term, Terminal::SeAny | Terminal::SeUri(_)) {
            self.deviated(DeviationKind::Element, code.code, Some(name));
        }
        let (id, prefix) = self.write_name(term, name)?;
        self.st.on_se(term, code.code, id, prefix)?;
        self.in_start = true;
        Ok(())
    }

    /// Ends a start tag: writes what waited, NS events and then
    /// attributes in EXI's order.
    ///
    /// An attribute of an element whose type has sub-types is checked
    /// here, once no `xsi:type` can follow. A failure comes after SE is
    /// written and cannot be undone, so it poisons the writer even when
    /// it is `Unencodable`.
    #[inline]
    pub(super) fn commit(&mut self) -> Result<()> {
        if !self.tag.waiting {
            return Ok(());
        }
        let mut tag = core::mem::take(&mut self.tag);
        let r = self.write_waiting(&mut tag);
        tag.clear();
        self.tag = tag;
        self.poisoned |= r.is_err();
        r
    }

    fn write_waiting(&mut self, tag: &mut Tag) -> Result<()> {
        if self.st.prefixes() {
            if self.cfg.canonical {
                self.bindings[tag.ns..].sort_by(|a, b| a.0.cmp(&b.0));
            }
            let name = tag.name.as_ref().expect("prefixes keep the name");
            let el_prefix = name.prefix.as_deref().unwrap_or("");
            let mut marked = false;
            let bindings = core::mem::take(&mut self.bindings);
            for (pre, uri, _) in &bindings[tag.ns..] {
                let local = !marked && pre == el_prefix && *uri == *name.uri;
                marked |= local;
                self.write_ns(pre, uri, local)?;
            }
            self.bindings = bindings;
            self.unmarked =
                (!marked).then(|| (el_prefix.into(), (*name.uri).into()));
        }
        #[cfg(feature = "profile")]
        if self.st.needs_any_type() && !tag.attrs.iter().any(|a| a.rank.0 == 0)
        {
            self.write_attr(
                Name::new(XSI_NS, "type"),
                &Value::QName(Name::new(crate::name::XSD_NS, "anyType")),
            )?;
        }
        let sort_names = self.sort_names();
        let name = |a: &'_ Held| match &a.name {
            HeldName::Declared(id, _) => self.name_of(*id),
            name => name.given(&tag.text),
        };
        sort_attrs(&mut tag.order, tag.attrs.len(), |a, b| {
            let (a, b) = (&tag.attrs[a], &tag.attrs[b]);
            a.rank.cmp(&b.rank).then_with(|| match sort_names {
                true => by_name(name(a), name(b)),
                false => Ordering::Equal,
            })
        });
        for &i in &tag.order {
            self.write_held(&tag.text, &mut tag.attrs[i])?;
        }
        Ok(())
    }
}
