// src/engine/state.rs
//
// Open elements and what a stream has learned
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! [`State`]: the top-level state, the stack of open elements, the
//! built-in element grammars learned so far, and self-contained
//! elements, which set all of that aside.

use alloc::vec::Vec;

use super::TopTables;
use super::{Map, err, internal};
use crate::grammar::Grammars;
#[cfg(feature = "profile")]
use crate::grammar::builtin::CodeTable;
use crate::grammar::builtin::{ElementGrammar, Keep, Learn, TopLevel};
use crate::grammar::informed::{Schema, TypeId};
use crate::{ErrorKind, Limits, NameId, Options, Preserve, Result};

/// Where an element is in its grammar.
#[derive(Copy, Clone, Debug)]
pub(crate) enum FrameKind {
    /// `content` false: StartTagContent; true: ElementContent.
    Builtin { grammar: usize, content: bool },
    /// EXI Profile §3.1: capped element before `AT(xsi:type)` switches
    /// it to a schema-informed grammar (usually `xsd:anyType`).
    #[cfg(feature = "profile")]
    CappedBuiltin { learned_xsi: bool },
    /// State `state` of type `ty`. `tag`: in the start tag, which ends
    /// at the first event that is not an attribute. `fresh`: in the
    /// first start tag (state 0, entered by SE or non-strict xsi:type
    /// and kept by its own attribute loops), where xsi:type
    /// and xsi:nil are allowed. `empty`: xsi:nil was true, the grammar
    /// is TypeEmpty.
    ///
    /// The start tag matters because EXI gives start-tag states more
    /// added productions than content states when strict is off (EXI
    /// 8.5.4.4.1): the last attribute state and the first content
    /// state have the same productions but are two states.
    Informed {
        ty: TypeId,
        state: u32,
        tag: bool,
        fresh: bool,
        empty: bool,
        nillable: bool,
    },
}

#[derive(Copy, Clone, Debug)]
pub(crate) struct Frame {
    pub name: NameId,
    pub prefix: Option<u32>,
    pub kind: FrameKind,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Top {
    /// DocContent or FragmentContent.
    Content,
    /// DocEnd.
    End,
    /// After ED.
    Done,
}

/// Open elements keep their index as the name table grows. Recursive
/// occurrences of a name share the same learned productions.
#[derive(Default)]
pub(super) struct Builtins {
    pub(super) index: Map<NameId, usize>,
    pub(super) grammars: Vec<ElementGrammar>,
    /// Productions learned in `grammars`.
    #[cfg(feature = "profile")]
    productions: u64,
}

impl Builtins {
    /// Learns in one of the grammars, in ElementContent when `content`.
    /// `full` is [`State::productions_full`].
    #[inline]
    pub(super) fn learn(
        &mut self,
        grammar: usize,
        l: Learn,
        content: bool,
        budget: &mut u64,
        full: bool,
    ) -> Result<()> {
        let g = &mut self.grammars[grammar];
        #[cfg(feature = "profile")]
        if full {
            return g.skip(l, content);
        }
        #[cfg(not(feature = "profile"))]
        let _ = full; // always false
        #[cfg(feature = "profile")]
        let before = *budget;
        if content {
            g.learn_content(l, budget)?;
        } else {
            g.learn_start_tag(l, budget)?;
        }
        #[cfg(feature = "profile")]
        {
            self.productions += before - *budget;
        }
        Ok(())
    }
}

pub(crate) struct State<'g> {
    pub schema: Option<&'g Schema>,
    #[cfg(feature = "std")]
    pub(crate) grammars: &'g Grammars<'g>,
    /// Per-stream cache of built code tables; populated from `grammars`
    /// on first miss under `std`, so hot-path lookups avoid the mutex
    /// and `Arc` refcount churn.
    pub(super) tables: core::cell::RefCell<crate::grammar::TableCache>,
    pub opts: Options,
    pub keep: Keep,
    pub(super) table_flags: u16,
    pub limits: Limits,
    pub budget: u64,
    #[cfg(feature = "std")]
    pub(super) top_tables: alloc::sync::Arc<TopTables>,
    #[cfg(not(feature = "std"))]
    pub(super) informed_top: Option<super::codes::InformedTop>,
    #[cfg(not(feature = "std"))]
    pub(super) informed_sc: Option<super::codes::InformedTop>,
    /// Built-in tables owned by this stream. With std, these are needed
    /// only inside SC or after a fragment learns.
    pub(super) builtin_top: Option<TopLevel>,
    pub top: Top,
    pub(super) elems: Builtins,
    pub stack: Vec<Frame>,
    /// The grammar state outside each open self-contained element,
    /// innermost last.
    pub(super) saved: Vec<Saved>,
    /// The state outside the embedded fragment this one is for.
    #[cfg(feature = "exi2")]
    pub(super) outer: Option<alloc::boxed::Box<State<'g>>>,
    /// Names of capped elements seen: their grammars would have learned
    /// AT(xsi:type).
    #[cfg(feature = "profile")]
    pub(super) capped_seen: Map<NameId, ()>,
    /// Start tags of capped elements, the first of a name and later
    /// ones.
    #[cfg(feature = "profile")]
    pub(super) capped_tables: Option<(CodeTable, CodeTable)>,
}

/// What a self-contained element moves aside: everything learned, and
/// the open elements.
pub(super) struct Saved {
    builtin_top: Option<TopLevel>,
    top: Top,
    elems: Builtins,
    stack: Vec<Frame>,
}

impl<'g> State<'g> {
    pub fn new(
        opts: Options,
        g: &'g Grammars<'g>,
        limits: Limits,
    ) -> State<'g> {
        let keep = Keep::from_options(&opts);
        let schema = g.set().schema.as_ref();
        #[cfg(feature = "std")]
        let top_tables = g.top_tables(&opts, keep);
        #[cfg(not(feature = "std"))]
        let top_tables = TopTables::new(schema, &opts, keep);
        State {
            schema,
            #[cfg(feature = "std")]
            grammars: g,
            tables: Default::default(),
            keep,
            table_flags: Self::keep_bits(opts.strict(), keep) << 4,
            budget: limits.get_max_learned_productions(),
            limits,
            #[cfg(feature = "std")]
            top_tables,
            #[cfg(not(feature = "std"))]
            informed_top: top_tables.informed,
            #[cfg(not(feature = "std"))]
            informed_sc: top_tables.informed_sc,
            #[cfg(feature = "std")]
            builtin_top: None,
            #[cfg(not(feature = "std"))]
            builtin_top: Some(top_tables.builtin),
            top: Top::Content,
            elems: Builtins::default(),
            stack: Vec::new(),
            saved: Vec::new(),
            #[cfg(feature = "exi2")]
            outer: None,
            #[cfg(feature = "profile")]
            capped_seen: Map::default(),
            #[cfg(feature = "profile")]
            capped_tables: opts.profile().filter(|p| p.caps_grammars()).map(
                |_| {
                    let mut g = ElementGrammar::new(keep);
                    let first = g.start_tag().clone();
                    let xsi_type = Learn::XsiType(super::XSI_TYPE);
                    // Cannot fail: the budget covers one production.
                    let _ = g.learn_start_tag(xsi_type, &mut 1);
                    (first, g.start_tag().clone())
                },
            ),
            opts,
        }
    }

    /// Open elements, counting those outside self-contained elements
    /// once.
    pub fn depth(&self) -> u32 {
        #[cfg(feature = "exi2")]
        if let Some(outer) = &self.outer {
            // Without self-contained elements.
            return outer.depth() + self.stack.len() as u32;
        }
        (self.saved.iter().map(|s| s.stack.len()).sum::<usize>()
            + self.stack.len()
            - self.saved.len()) as u32
    }

    /// Inside a self-contained element.
    pub fn in_sc(&self) -> bool {
        !self.saved.is_empty()
    }

    /// The top level uses the fragment grammar: option `fragment`, or
    /// inside a self-contained element.
    pub(super) fn fragment(&self) -> bool {
        self.opts.fragment() || self.in_sc()
    }

    /// After SC: moves the learned grammars and open elements aside and
    /// starts again from the fragment grammar (built-in grammars
    /// module, "Self-contained elements").
    pub fn begin_sc(&mut self) {
        let fresh_top = Some(TopLevel::fragment(self.keep));
        self.saved.push(Saved {
            builtin_top: core::mem::replace(&mut self.builtin_top, fresh_top),
            top: core::mem::replace(&mut self.top, Top::Content),
            elems: core::mem::take(&mut self.elems),
            stack: core::mem::take(&mut self.stack),
        });
    }

    /// The name of the element that is self-contained, in the outer
    /// tables.
    pub fn sc_name(&self) -> Option<NameId> {
        Some(self.saved.last()?.stack.last()?.name)
    }

    /// After the self-contained element's ED: puts the outer state back
    /// and ends the element there as if it were an ordinary child.
    pub fn end_sc(&mut self) -> Result<()> {
        let s = self
            .saved
            .pop()
            .ok_or_else(|| internal("no self-contained element is open"))?;
        self.builtin_top = s.builtin_top;
        self.top = s.top;
        self.elems = s.elems;
        self.stack = s.stack;
        self.stack.pop().ok_or_else(|| {
            internal("a self-contained element without its frame")
        })?;
        Ok(())
    }

    pub fn lexical(&self) -> bool {
        self.opts.preserve().contains(Preserve::LEXICAL_VALUES)
    }

    pub fn prefixes(&self) -> bool {
        self.opts.preserve().contains(Preserve::PREFIXES)
    }

    pub(super) fn schema(&self) -> Result<&'g Schema> {
        self.schema
            .ok_or_else(|| internal("schema-informed frame without a schema"))
    }

    /// Checks the depth limit for one more element.
    pub fn check_depth(&self) -> Result<()> {
        if self.depth() >= self.limits.get_max_depth() {
            return Err(err(ErrorKind::Limit, "max_depth reached"));
        }
        Ok(())
    }

    pub(super) fn content_of(&self, ty: TypeId) -> Result<u32> {
        Ok(self.schema()?.ty(ty).content)
    }

    pub fn on_ed(&mut self) {
        self.top = Top::Done;
    }

    /// In the start tag of an element EXI Profile §3.1 caps.
    #[inline]
    pub(crate) fn is_capped_builtin(&self) -> bool {
        #[cfg(feature = "profile")]
        if let Some(Frame { kind: FrameKind::CappedBuiltin { .. }, .. }) =
            self.stack.last()
        {
            return true;
        }
        false
    }

    /// EXI Profile §3.2: no more built-in element grammars.
    #[inline]
    pub(super) fn caps_new_builtin(&self) -> bool {
        #[cfg(feature = "profile")]
        if let Some(p) = self.opts.profile() {
            let grammars = self.elems.grammars.len() as u64;
            return p
                .max_builtin_grammars
                .is_some_and(|n| grammars >= n as u64);
        }
        false
    }

    /// EXI Profile §3.2: no more productions in built-in element
    /// grammars. Events still move the event codes (§3.1).
    #[inline]
    pub(super) fn productions_full(&self) -> bool {
        #[cfg(feature = "profile")]
        if let Some(p) = self.opts.profile() {
            return p
                .max_builtin_productions
                .is_some_and(|n| self.elems.productions >= n as u64);
        }
        false
    }

    /// Whether a writer adds `xsi:type="xsd:anyType"` to this start
    /// tag. A capped element needs it. Once no production can be
    /// learned, an element whose grammar has none should have it too
    /// (EXI Profile §3.1), though a reader must not count on that.
    #[cfg(feature = "profile")]
    pub(crate) fn needs_any_type(&self) -> bool {
        match self.stack.last().map(|f| f.kind) {
            Some(FrameKind::CappedBuiltin { .. }) => true,
            Some(FrameKind::Builtin { grammar, content: false }) => {
                let tag = self.elems.grammars[grammar].start_tag();
                self.productions_full()
                    && tag.entries().iter().all(|(_, c)| c.len() > 1)
            }
            _ => false,
        }
    }
}
