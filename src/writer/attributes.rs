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

use super::{
    DeviationKind, Held, Pending, WriteCode, Writer, state, unencodable,
};
use crate::coding::{Sink, names};
use crate::engine::{self, Code, Prepared, Slot, err};
use crate::event::NsDecl;
use crate::grammar::Terminal;
use crate::grammar::informed::TypeId;
use crate::name::{Name, XSI_NS};
use crate::value::{OwnedValue, Value};
use crate::{ErrorKind, NameId, OwnedName, Result};

pub(super) fn attr_order(name: Name<'_>, sort_names: bool) -> (u8, &str, &str) {
    let priority = match (name.uri(), name.local_name()) {
        (XSI_NS, "type") => 0,
        (XSI_NS, "nil") => 1,
        _ if !sort_names => return (2, "", ""),
        _ => 2,
    };
    (priority, name.local_name(), name.uri())
}

impl<'g, S: Sink> Writer<'g, S> {
    fn resolve_qname(&self, text: &str) -> Option<OwnedName> {
        let pending = self.pending.iter().flat_map(|tag| {
            tag.ns.iter().rev().map(|(p, u)| (p.as_str(), u.as_str()))
        });
        let outer = self
            .bindings
            .iter()
            .rev()
            .map(|(p, u, _)| (p.as_str(), u.as_str()));
        engine::parse_qname(text, pending.chain(outer)).map(|n| n.to_owned())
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

    /// Writes an attribute of a buffered start tag.
    fn write_held(&mut self, n: Name<'_>, v: Held) -> Result<()> {
        let v = match v {
            Held::Value(v) => v,
            Held::Checked(id, ty, v) => {
                let t = Terminal::AT(id);
                let slot = Slot::Typed(ty);
                if let Some(code) = self.find(t)? {
                    if self.st.at_slot(t, code.code, id) == slot {
                        return self.write_attr_as(t, code, slot, v, None, n);
                    }
                }
                let schema = self.st.schema.expect("checked against it");
                v.into_value(schema, ty)
            }
        };
        self.write_attr(n, &v.as_value())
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

    /// Checks an attribute of a pending start tag against the
    /// declaration it enters. Returns the value when it is ready to
    /// write.
    pub(super) fn check_pending_attr(
        &self,
        p: &Pending<'g>,
        n: Name<'_>,
        v: &Value<'_>,
    ) -> Result<Option<Held>> {
        let (Some(schema), Some(decl)) = (self.st.schema, p.decl) else {
            return Ok(None);
        };
        if !self.cfg.options.strict() {
            return Ok(None); // every attribute can be encoded
        }
        let ed = schema.elem(decl);
        let mut td = schema.ty(ed.ty);
        if n.uri() == XSI_NS && n.local_name() == "type" && td.castable {
            return self.qname_value(v).map(|_| None);
        }
        // An xsi:type already given changes the type the other
        // attributes belong to. When it may still come, the check waits
        // for the start tag to be written.
        let cast =
            p.attrs.iter().find(|(an, _)| an.as_name().is(XSI_NS, "type"));
        match cast {
            Some((_, Held::Value(tv))) => {
                if let Ok(OwnedValue::QName(q)) =
                    self.qname_value(&tv.as_value())
                {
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
        if ed.nillable && n.uri() == XSI_NS && n.local_name() == "nil" {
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
                Some(Held::Checked(id, ty, v.into_owned()))
            }
            _ => None,
        })
    }

    pub(super) fn open_element(
        &mut self,
        term: Terminal,
        code: WriteCode<'g>,
        name: Option<Name<'_>>,
    ) -> Result<()> {
        self.write_code(code)?;
        let (id, prefix) = match (term, name) {
            (Terminal::SE(id), None) => (id, None),
            (_, Some(name)) => {
                if matches!(term, Terminal::SeAny | Terminal::SeUri(_)) {
                    self.deviated(
                        DeviationKind::Element,
                        code.code,
                        Some(name),
                    );
                }
                self.write_name(term, name)?
            }
            _ => unreachable!("a wildcard SE keeps its name"),
        };
        self.st.on_se(term, code.code, id, prefix)?;
        self.in_start = true;
        Ok(())
    }

    /// Writes a buffered start tag: SE, NS events, then attributes in
    /// EXI's order.
    ///
    /// An attribute of an element whose type has sub-types is checked
    /// here, once no `xsi:type` can follow. A failure comes after SE is
    /// written and cannot be undone, so it poisons the writer even when
    /// it is `Unencodable`.
    pub(super) fn commit(&mut self) -> Result<()> {
        let Some(p) = self.pending.take() else { return Ok(()) };
        let r = self.write_start_tag(p);
        if r.is_err() {
            self.poisoned = true;
        }
        r
    }

    fn write_start_tag(&mut self, mut p: Pending<'g>) -> Result<()> {
        self.open_element(
            p.term,
            p.code,
            p.name.as_ref().map(OwnedName::as_name),
        )?;
        let depth = self.st.depth();
        for (pre, uri) in &p.ns {
            self.bindings.push((pre.clone(), uri.clone(), depth));
        }
        if self.cfg.canonical {
            p.ns.sort_by(|a, b| a.0.cmp(&b.0));
        }
        if self.st.prefixes() {
            let name = p.name.as_ref().expect("prefixes keep the element name");
            let el_prefix = name.prefix.as_deref().unwrap_or("");
            let mut marked = false;
            for (pre, uri) in core::mem::take(&mut p.ns) {
                let local = !marked && pre == el_prefix && *uri == *name.uri;
                marked |= local;
                self.write_ns(&pre, &uri, local)?;
            }
            self.unmarked =
                (!marked).then(|| (el_prefix.into(), (*name.uri).into()));
        }
        let sort_names = self.st.schema.is_some() || self.cfg.canonical;
        p.attrs.sort_by(|(a, _), (b, _)| {
            attr_order(a.as_name(), sort_names).cmp(&attr_order(b.as_name(), sort_names))
        });
        #[cfg(feature = "profile")]
        if self.st.needs_any_type()
            && !p.attrs.iter().any(|(an, _)| an.as_name().is(XSI_NS, "type"))
        {
            self.write_attr(
                Name::new(XSI_NS, "type"),
                &Value::QName(Name::new(crate::name::XSD_NS, "anyType")),
            )?;
        }
        for (n, v) in p.attrs.drain(..) {
            self.write_held(n.as_name(), v)?;
        }
        self.spare_attrs = p.attrs;
        Ok(())
    }
}
