// src/engine/xsi.rs
//
// xsi:type and xsi:nil
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! `xsi:type` and `xsi:nil` choose the grammar of the rest of their
//! element (EXI §8.5.4.4.1), so their values travel with the
//! structure.

use super::{FrameKind, Slot, State, XSI_NIL, XSI_TYPE, err, internal};
use crate::grammar::informed::TypeId;
use crate::grammar::{EventCode, Terminal};
use crate::{ErrorKind, Result};

impl<'g> State<'g> {
    /// True when the current state is an informed state 0 offering
    /// xsi:type or xsi:nil through the extra productions strict adds.
    pub fn xsi_slot(&self, t: Terminal) -> Option<Slot> {
        let f = self.stack.last()?;
        let FrameKind::Informed {
            ty,
            fresh: true,
            empty: false,
            nillable,
            ..
        } = f.kind
        else {
            return None;
        };
        let td = self.schema?.ty(ty);
        match t {
            Terminal::AT(XSI_TYPE) if td.castable => Some(if self.lexical() {
                Slot::TypeText
            } else {
                Slot::TypeName
            }),
            Terminal::AT(XSI_NIL) if nillable => {
                Some(if self.lexical() { Slot::NilText } else { Slot::Nil })
            }
            _ => None,
        }
    }

    /// Resolves xsi:type and checks strict casts. Readers report a
    /// grammar error and writers report an event they cannot encode.
    pub fn xsi_type(
        &self,
        slot: Slot,
        uri: &str,
        local: &str,
        kind: ErrorKind,
    ) -> Result<Option<TypeId>> {
        // Outside strict streams any name may follow: one that names
        // no type of the schema leaves the grammar as it is.
        if slot == Slot::QName
            || (slot == Slot::TypeText && !self.opts.strict())
        {
            return Ok(self.schema.and_then(|s| s.type_named(uri, local)));
        }
        let schema = self.schema.ok_or_else(|| internal("no schema"))?;
        let ty = schema.type_named(uri, local).ok_or_else(|| {
            err(kind, "xsi:type names no type of the schema")
        })?;
        let Some(FrameKind::Informed { ty: current, .. }) =
            self.stack.last().map(|f| f.kind)
        else {
            return Err(internal("xsi:type outside an informed element"));
        };
        if !schema.ty(current).casts.contains(&ty) {
            return Err(err(
                kind,
                "xsi:type names a type that does not derive from the element's type",
            ));
        }
        Ok(Some(ty))
    }

    /// A built-in grammar learns the attribute even when its value
    /// selects a schema type for the rest of this element.
    pub fn on_xsi_type(
        &mut self,
        term: Terminal,
        code: EventCode,
        ty: Option<TypeId>,
    ) -> Result<()> {
        if matches!(
            self.stack.last().map(|f| f.kind),
            Some(FrameKind::Builtin { .. })
        ) {
            self.on_at(term, code, XSI_TYPE)?;
        }
        let Some(ty) = ty else { return Ok(()) };
        let f = self
            .stack
            .last_mut()
            .ok_or_else(|| internal("xsi:type outside an element"))?;
        let nillable =
            matches!(f.kind, FrameKind::Informed { nillable: true, .. });
        f.kind = FrameKind::Informed {
            ty,
            state: 0,
            tag: true,
            // A strict cast consumes the start tag's xsi:type choice.
            fresh: !self.opts.strict(),
            empty: false,
            nillable,
        };
        Ok(())
    }

    /// Strict xsi:nil.
    pub fn on_xsi_nil(&mut self, nil: bool) -> Result<()> {
        match self.stack.last_mut().map(|f| &mut f.kind) {
            Some(FrameKind::Informed { empty, .. }) => {
                // TypeEmpty is a first start tag too (EXIficient), so
                // `fresh` stays.
                *empty |= nil;
                Ok(())
            }
            _ => Err(internal("xsi:nil outside an informed element")),
        }
    }
}
