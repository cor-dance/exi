// src/engine/embed.rs
//
// Embedded fragments (EXI 2)
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! An element coded with another grammar than the one around it.
//!
//! The production FR stands where a wildcard does, inside an element:
//! the last in its state with a code of as many parts as that
//! wildcard's, or as the shortest of them. A grammar number follows,
//! then one element coded with that grammar's FragmentContent, without
//! ED. The state outside moves on as if the wildcard had matched the
//! element, and learns nothing.
//!
//! The options stay those of the document. Names and what is learned
//! belong to the fragment. Values belong to the document
//! ([`SessionTables::begin_embedded`](crate::tables::SessionTables::begin_embedded)).

use alloc::boxed::Box;

use super::{FrameKind, State, internal};
use crate::Result;
use crate::grammar::{EventCode, Grammars, Terminal};

impl<'g> State<'g> {
    /// The option `embed`: gives states with a wildcard FR.
    pub fn allow_embedded(&mut self) {
        self.keep.fr = true;
        self.table_flags = Self::keep_bits(self.opts.strict(), self.keep) << 4;
    }

    /// The first wildcard here for an element in a namespace. `is` says
    /// whether a URI number is that namespace.
    pub fn wildcard(
        &self,
        is: impl Fn(u32) -> bool,
    ) -> Result<Option<(Terminal, EventCode)>> {
        let table = self.table()?;
        let entries = table.explicit().map_or(&[][..], |t| t.entries());
        Ok(entries.iter().copied().find(|(t, _)| match t {
            Terminal::SeAny => true,
            Terminal::SeUri(u) => is(*u),
            _ => false,
        }))
    }

    /// Moves along a wildcard whose element is embedded.
    pub fn pass_embedded(
        &mut self,
        t: Terminal,
        code: EventCode,
    ) -> Result<()> {
        let dev = self.deviates(code);
        let next = self.iprod(t, code.into()).map(|p| p.next);
        let start = match self.stack.last().map(|f| f.kind) {
            Some(FrameKind::Informed { ty, .. }) => self.content_of(ty)?,
            _ => 0,
        };
        match self.stack.last_mut().map(|f| &mut f.kind) {
            Some(FrameKind::Builtin { content, .. }) => *content = true,
            Some(FrameKind::Informed { state, tag, fresh, .. }) => {
                *state = match next {
                    Some(next) if !dev => next,
                    _ if *tag => start,
                    _ => *state,
                };
                (*tag, *fresh) = (false, false);
            }
            _ => return Err(internal("an embedded fragment without a place")),
        }
        Ok(())
    }

    /// Starts an embedded fragment coded with `g`.
    pub fn begin_embedded(&mut self, g: &'g Grammars<'g>) -> Result<()> {
        let opts = self.opts.to_builder().fragment(true).build()?;
        let mut inner = State::new(opts, g, self.limits);
        inner.budget = self.budget;
        inner.allow_embedded();
        let outer = core::mem::replace(self, inner);
        self.outer = Some(Box::new(outer));
        Ok(())
    }

    /// At the start of an embedded fragment, before its element.
    pub fn embedded_start(&mut self) -> Option<&mut State<'g>> {
        self.stack.is_empty().then_some(self.outer.as_deref_mut()).flatten()
    }

    /// Whether the element of an embedded fragment has just ended.
    pub fn embedded_done(&self) -> bool {
        self.stack.is_empty() && self.outer.is_some()
    }

    /// After that element: the state outside again.
    pub fn end_embedded(&mut self) -> Result<()> {
        let mut outer = self
            .outer
            .take()
            .ok_or_else(|| internal("no embedded fragment is open"))?;
        outer.budget = self.budget;
        *self = *outer;
        Ok(())
    }
}
