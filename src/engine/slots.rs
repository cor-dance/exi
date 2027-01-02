// src/engine/slots.rs
//
// How values are coded, and which declaration an element enters
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! The slot of an AT or CH value: a string, a typed value, a name, or
//! the Boolean of `xsi:nil`. Also the schema production of the current
//! informed state, which slots and transitions both look up.

use super::{Code, Frame, FrameKind, State, XSI_NIL, XSI_TYPE};
use crate::NameId;
#[cfg(feature = "exi2")]
use crate::grammar::informed::Representation;
use crate::grammar::informed::{ElementId, IProd, SimpleTypeId};
use crate::grammar::{EventCode, Terminal};

/// How a value is coded.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Slot {
    /// A string with the value tables.
    Str,
    /// A name: `xsi:type` in built-in grammars.
    QName,
    /// `xsi:nil` under strict: a Boolean.
    Nil,
    /// `xsi:type` under strict: a type's name. A string
    /// ([`Slot::TypeText`]) under `Preserve.lexicalValues` instead (EXI
    /// §7, Table 7-1).
    TypeName,
    Typed(SimpleTypeId),
    /// A typed value under `Preserve.lexicalValues`: a string, with the
    /// restricted character set of the type's representation (EXI Table
    /// 7-2).
    Lexical(SimpleTypeId),
    /// `xsi:nil` under `Preserve.lexicalValues`: a string with the
    /// Boolean character set, which still decides the grammar.
    NilText,
    /// `xsi:type` under `Preserve.lexicalValues`: a string
    /// that still decides the grammar. Its prefix is resolved with the
    /// namespace declarations in the stream (EXI §8.5.4.4.1).
    TypeText,
}

impl Slot {
    /// A typed xsi:nil and every xsi:type travel with the structure
    /// because they choose the grammar (EXI §9.2.1).
    pub(crate) fn in_value_channel(self, name: NameId) -> bool {
        matches!(self, Self::Str | Self::Typed(_) | Self::Lexical(_))
            && name != XSI_TYPE
    }
}

impl<'g> State<'g> {
    /// Whether `code` is one of the productions a non-strict informed
    /// state adds, rather than one of its own.
    pub fn deviates(&self, code: EventCode) -> bool {
        code.len() > 1
            && matches!(
                self.stack.last().map(|f| f.kind),
                Some(FrameKind::Informed { .. })
            )
    }

    /// The schema production of the current informed state with
    /// terminal `t`.
    pub(super) fn iprod(
        &self,
        t: Terminal,
        code: Code<'g>,
    ) -> Option<&'g IProd> {
        if code.prod.is_some() {
            return code.prod;
        }
        let f = self.stack.last()?;
        let FrameKind::Informed { ty, state, .. } = f.kind else {
            return None;
        };
        let td = self.schema?.ty(ty);
        let prods = td.state(state);
        if let [i] = code.parts() {
            if let Some(prod) = prods.get(*i as usize) {
                if prod.term == t {
                    return Some(prod);
                }
            }
        }
        prods.iter().find(|p| p.term == t)
    }

    /// How the value of an AT event with terminal `t`, code `code` and
    /// name `id` is coded.
    #[inline]
    pub fn at_slot(&self, t: Terminal, code: Code<'g>, id: NameId) -> Slot {
        let is_builtin = self.is_capped_builtin()
            || matches!(
                self.stack.last().map(|f| f.kind),
                Some(FrameKind::Builtin { .. })
            );
        if is_builtin {
            return match (id == XSI_TYPE, self.lexical()) {
                (true, false) => Slot::QName,
                (true, true) => Slot::TypeText,
                _ => Slot::Str,
            };
        }
        if self.opts.strict() {
            if let Some(s) = self.xsi_slot(t) {
                return s;
            }
        } else if self.deviates(*code) {
            // Added productions: xsi:type and xsi:nil typed as EXI
            // says; the rest untyped.
            return match (t, code.len()) {
                (Terminal::AT(XSI_TYPE), 2) if !self.lexical() => Slot::QName,
                (Terminal::AT(XSI_TYPE), 2) => Slot::TypeText,
                (Terminal::AT(XSI_NIL), 2) if !self.lexical() => Slot::Nil,
                (Terminal::AT(XSI_NIL), 2) => Slot::NilText,
                (Terminal::AtAny, 2) => self.global_slot(id),
                _ => Slot::Str,
            };
        }
        if matches!(t, Terminal::AtAny | Terminal::AtUri(_)) {
            return self.global_slot(id);
        }
        self.iprod(t, code)
            .and_then(|p| p.ty)
            .map_or(Slot::Str, |ty| self.typed_slot(ty))
    }

    /// An attribute AT(\*) matches takes the type of the global
    /// attribute declaration of its name, if any (EXI §8.5.4.4.1). A
    /// value that type cannot hold goes through AT(\*) [untyped
    /// value] instead, which streams without `strict` have.
    fn global_slot(&self, id: NameId) -> Slot {
        self.schema
            .and_then(|s| s.global_attribute(id))
            .map_or(Slot::Str, |ty| self.typed_slot(ty))
    }

    /// How the value of a CH event with code `code` is coded.
    pub fn ch_slot(&self, code: Code<'g>) -> Slot {
        if self.deviates(*code) {
            return Slot::Str;
        }
        self.iprod(Terminal::CH, code)
            .and_then(|p| p.ty)
            .map_or(Slot::Str, |ty| self.typed_slot(ty))
    }

    pub(super) fn typed_slot(&self, ty: SimpleTypeId) -> Slot {
        // A sensitive value is never a string of the tables.
        #[cfg(feature = "exi2")]
        if self.is_sensitive(Slot::Typed(ty)) {
            return Slot::Typed(ty);
        }
        if self.lexical() { Slot::Lexical(ty) } else { Slot::Typed(ty) }
    }

    #[cfg(feature = "exi2")]
    pub fn is_sensitive(&self, slot: Slot) -> bool {
        let (Slot::Typed(ty), Some(s)) = (slot, self.schema) else {
            return false;
        };
        matches!(s.rep(ty), Representation::Sensitive(_))
    }

    /// Whether a declared CH leads to a state with an EE production.
    pub fn can_end_after_characters(&self, code: Code<'g>) -> bool {
        let (Some(schema), Some(prod), Some(FrameKind::Informed { ty, .. })) = (
            self.schema,
            self.iprod(Terminal::CH, code),
            self.stack.last().map(|f| f.kind),
        ) else {
            return false;
        };
        schema.ty(ty).state(prod.next).iter().any(|p| p.term == Terminal::EE)
    }

    /// The declaration an SE with terminal `t`, code `code` and name
    /// `id` enters, or `None` for a built-in element grammar.
    pub fn child_for(
        &self,
        t: Terminal,
        code: Code<'g>,
        id: NameId,
    ) -> Option<ElementId> {
        if self.deviates(*code) {
            return self.schema?.global_named(id);
        }
        let schema = self.schema?;
        match self.stack.last() {
            None => {
                let (table, elems, _) = self.informed_top()?;
                let i = table.entries().iter().position(|(x, _)| *x == t)?;
                elems[i].or_else(|| schema.global_named(id))
            }
            Some(Frame { kind: FrameKind::Informed { .. }, .. }) => {
                match self.iprod(t, code) {
                    Some(IProd { elem: Some(e), .. }) => Some(*e),
                    _ => schema.global_named(id),
                }
            }
            // In a built-in grammar of a schema-informed stream, an
            // element with a global declaration uses it (XHTML inside
            // SVG's foreignObject, say).
            Some(_) => schema.global_named(id),
        }
    }
}
