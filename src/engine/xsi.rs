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

use super::{FrameKind, Slot, State, XSI_NIL, XSI_TYPE, internal};
use crate::Result;
use crate::grammar::informed::TypeId;
use crate::grammar::{EventCode, Terminal};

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

    /// The type xsi:type names, if the schema has one. Its grammar
    /// replaces the element's; any other name leaves the grammar as it
    /// is, in strict streams too (EXI §8.5.4.4.1, §8.5.4.4.2). The type
    /// need not derive from the element's: a member of a union, say.
    pub fn xsi_type(&self, uri: &str, local: &str) -> Option<TypeId> {
        self.schema.and_then(|s| s.type_named(uri, local))
    }

    /// A built-in grammar learns the attribute even when its value
    /// selects a schema type for the rest of this element.
    pub fn on_xsi_type(
        &mut self,
        term: Terminal,
        code: EventCode,
        ty: Option<TypeId>,
    ) -> Result<()> {
        #[cfg(feature = "profile")]
        if let Some(f) = self.stack.last() {
            if matches!(f.kind, FrameKind::CappedBuiltin { .. }) {
                let name = f.name;
                self.capped_seen.insert(name, ());
            } else if matches!(f.kind, FrameKind::Builtin { .. }) {
                self.on_at(term, code, XSI_TYPE)?;
            }
        }
        #[cfg(not(feature = "profile"))]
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
