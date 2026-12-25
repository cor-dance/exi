// src/engine/moves.rs
//
// Moving the grammar state along an event
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! The `on_*` methods: one per kind of event, each learning, moving to
//! the next state, and pushing or popping an element. Each checks what
//! can fail before it changes anything.

use super::{Frame, FrameKind, State, Top, XSI_TYPE, err, internal};
use crate::grammar::builtin::{ElementGrammar, Learn};
use crate::grammar::{EventCode, Terminal};
use crate::{ErrorKind, NameId, Result};

impl<'g> State<'g> {
    /// The state after an added production (`deviates`) that leaves the
    /// start tag (SE, CH, ER, CM, PI): from the start tag, the first
    /// content state; in content, the same.
    fn after_deviation(
        state: &mut u32,
        tag: &mut bool,
        fresh: &mut bool,
        content: u32,
    ) {
        if *tag {
            *state = content;
        }
        *tag = false;
        *fresh = false;
    }

    /// A move along a production of the state. An attribute keeps the
    /// start tag, and the first start tag while it loops to state 0;
    /// anything else ends the start tag.
    fn follow(
        state: &mut u32,
        tag: &mut bool,
        fresh: &mut bool,
        next: u32,
        attribute: bool,
    ) {
        *fresh = *fresh && attribute && *state == 0 && next == 0;
        *tag = *tag && attribute;
        *state = next;
    }

    pub fn follow_value(&mut self, next: u32, attribute: bool) -> Result<()> {
        let Some(FrameKind::Informed { state, tag, fresh, .. }) =
            self.stack.last_mut().map(|f| &mut f.kind)
        else {
            return Err(internal("typed value outside an informed element"));
        };
        Self::follow(state, tag, fresh, next, attribute);
        Ok(())
    }

    /// SE with terminal `t`, code `code` and name `id`: learns, moves
    /// the parent, pushes the child.
    pub fn on_se(
        &mut self,
        t: Terminal,
        code: EventCode,
        id: NameId,
        prefix: Option<u32>,
    ) -> Result<()> {
        self.check_depth()?;
        let dev = self.deviates(code);
        let child = self.child_for(t, code, id);
        // Everything that can fail is checked before anything changes:
        // a new element grammar and a learned production may each need
        // one unit of budget.
        let existing = match child {
            None => self.elems.index.get(&id).copied(),
            Some(_) => None,
        };
        #[cfg(feature = "profile")]
        let cap_new = child.is_none()
            && existing.is_none()
            && self.should_cap_new_builtin();
        #[cfg(not(feature = "profile"))]
        let cap_new = false;
        let new_grammar = child.is_none() && existing.is_none() && !cap_new;
        let learns =
            t == Terminal::SeAny
                && (self.stack.last().is_some_and(|f| {
                    matches!(f.kind, FrameKind::Builtin { .. })
                }) || (self.stack.is_empty()
                    && self.fragment()
                    && self.informed_top().is_none()));
        if (new_grammar as u64 + learns as u64) > self.budget {
            return Err(err(
                ErrorKind::Limit,
                "max_learned_productions reached",
            ));
        }
        let next =
            if dev { None } else { self.iprod(t, code).map(|p| p.next) };
        let content = match self.stack.last().map(|f| f.kind) {
            Some(FrameKind::Informed { ty, .. }) => self.content_of(ty)?,
            _ => 0,
        };
        match self.stack.last_mut() {
            None => {
                if self.top != Top::Content {
                    return Err(internal("SE after the document element"));
                }
                if learns {
                    #[cfg(feature = "std")]
                    let table = self.builtin_top.get_or_insert_with(|| {
                        self.top_tables.builtin.clone()
                    });
                    #[cfg(not(feature = "std"))]
                    let table =
                        self.builtin_top.as_mut().expect("owned tables");
                    table.learn_fragment_se(id, &mut self.budget)?;
                }
                if !self.fragment() {
                    self.top = Top::End;
                }
            }
            Some(f) => match &mut f.kind {
                FrameKind::Builtin { grammar, content } => {
                    if t == Terminal::SeAny {
                        let g = &mut self.elems.grammars[*grammar];
                        #[cfg(feature = "profile")]
                        let before = self.budget;
                        if *content {
                            g.learn_content(Learn::SE(id), &mut self.budget)?;
                        } else {
                            g.learn_start_tag(
                                Learn::SE(id),
                                &mut self.budget,
                            )?;
                        }
                        #[cfg(feature = "profile")]
                        {
                            self.builtin_productions = self
                                .builtin_productions
                                .saturating_add((before - self.budget) as u32);
                        }
                    }
                    *content = true;
                }
                #[cfg(feature = "profile")]
                FrameKind::CappedBuiltin { .. } => {
                    return Err(internal(
                        "SE before xsi:type in capped built-in element",
                    ));
                }
                FrameKind::Informed { state, tag, fresh, .. } => {
                    if dev {
                        Self::after_deviation(state, tag, fresh, content);
                    } else {
                        Self::follow(
                            state,
                            tag,
                            fresh,
                            next.ok_or_else(|| {
                                internal("SE without a production")
                            })?,
                            false,
                        );
                    }
                }
            },
        }
        let kind = match child {
            Some(e) => {
                let ed = self.schema()?.elem(e);
                FrameKind::Informed {
                    ty: ed.ty,
                    state: 0,
                    tag: true,
                    fresh: true,
                    empty: false,
                    nillable: ed.nillable,
                }
            }
            None => {
                #[cfg(feature = "profile")]
                if cap_new {
                    let learned_xsi = self.capped_seen.contains_key(&id);
                    self.stack.push(Frame {
                        name: id,
                        prefix,
                        kind: FrameKind::CappedBuiltin { learned_xsi },
                    });
                    return Ok(());
                }
                let grammar = existing.unwrap_or_else(|| {
                    self.budget -= 1;
                    let i = self.elems.grammars.len();
                    self.elems.grammars.push(ElementGrammar::new(self.keep));
                    self.elems.index.insert(id, i);
                    i
                });
                FrameKind::Builtin { grammar, content: false }
            }
        };
        self.stack.push(Frame { name: id, prefix, kind });
        Ok(())
    }

    /// AT with terminal `t`, code `code` and name `id` (not xsi:type
    /// nor xsi:nil in an informed state).
    #[inline]
    pub fn on_at(
        &mut self,
        t: Terminal,
        code: EventCode,
        id: NameId,
    ) -> Result<()> {
        let f = self
            .stack
            .last()
            .ok_or_else(|| internal("AT outside an element"))?;
        if let FrameKind::Builtin { grammar, content } = f.kind {
            if content {
                return Err(internal("AT in element content"));
            }
            if t == Terminal::AtAny {
                let g = &mut self.elems.grammars[grammar];
                #[cfg(feature = "profile")]
                let before = self.budget;
                let l = if id == XSI_TYPE {
                    Learn::XsiType(id)
                } else {
                    Learn::AT(id)
                };
                g.learn_start_tag(l, &mut self.budget)?;
                #[cfg(feature = "profile")]
                {
                    self.builtin_productions = self
                        .builtin_productions
                        .saturating_add((before - self.budget) as u32);
                }
            }
            return Ok(());
        }
        // An untyped value of a declared attribute follows its declared
        // production. Other added attributes leave the state alone.
        if code.len() > 1 && !(code.len() == 3 && matches!(t, Terminal::AT(_)))
        {
            return Ok(());
        }
        let prod = self
            .iprod(t, code)
            .ok_or_else(|| internal("AT without a production"))?;
        self.follow_value(prod.next, true)
    }

    /// CH with code `code`.
    pub fn on_ch(&mut self, code: EventCode) -> Result<()> {
        let dev = self.deviates(code);
        let next = if dev {
            None
        } else {
            self.iprod(Terminal::CH, code).map(|p| p.next)
        };
        let content = match self.stack.last().map(|f| f.kind) {
            Some(FrameKind::Informed { ty, .. }) => self.content_of(ty)?,
            _ => 0,
        };
        let f = self
            .stack
            .last_mut()
            .ok_or_else(|| internal("CH outside an element"))?;
        match &mut f.kind {
            FrameKind::Builtin { grammar, content } => {
                // A one-part CH already names a learned production.
                if code.len() > 1 {
                    let g = &mut self.elems.grammars[*grammar];
                    #[cfg(feature = "profile")]
                    let before = self.budget;
                    if *content {
                        g.learn_content(Learn::CH, &mut self.budget)?;
                    } else {
                        g.learn_start_tag(Learn::CH, &mut self.budget)?;
                    }
                    #[cfg(feature = "profile")]
                    {
                        self.builtin_productions = self
                            .builtin_productions
                            .saturating_add((before - self.budget) as u32);
                    }
                }
                *content = true;
            }
            #[cfg(feature = "profile")]
            FrameKind::CappedBuiltin { .. } => {
                return Err(internal(
                    "CH before xsi:type in capped built-in element",
                ));
            }
            FrameKind::Informed { state, tag, fresh, .. } => {
                if dev {
                    Self::after_deviation(state, tag, fresh, content);
                } else {
                    Self::follow(
                        state,
                        tag,
                        fresh,
                        next.ok_or_else(|| {
                            internal("CH without a production")
                        })?,
                        false,
                    );
                }
            }
        }
        Ok(())
    }

    /// EE: learns, pops, and returns the element that ended.
    pub fn on_ee(&mut self, code: EventCode) -> Result<Frame> {
        let f = *self
            .stack
            .last()
            .ok_or_else(|| internal("EE outside an element"))?;
        if let FrameKind::Builtin { grammar, content: false } = f.kind {
            if code.len() > 1 {
                #[cfg(feature = "profile")]
                let before = self.budget;
                self.elems.grammars[grammar]
                    .learn_start_tag(Learn::EE, &mut self.budget)?;
                #[cfg(feature = "profile")]
                {
                    self.builtin_productions = self
                        .builtin_productions
                        .saturating_add((before - self.budget) as u32);
                }
            }
        }
        self.stack.pop();
        Ok(f)
    }

    /// NS, CM, PI, DT, ER, with code `code`.
    pub fn on_misc(&mut self, t: Terminal, code: EventCode) -> Result<()> {
        let dev = self.deviates(code);
        let content = match self.stack.last().map(|f| f.kind) {
            Some(FrameKind::Informed { ty, .. }) => self.content_of(ty)?,
            _ => 0,
        };
        match self.stack.last_mut().map(|f| &mut f.kind) {
            Some(FrameKind::Builtin { content, .. }) => {
                if !*content && t != Terminal::NS {
                    *content = true;
                }
            }
            // NS stays in the start tag; ER, CM and PI leave it.
            Some(FrameKind::Informed { state, tag, fresh, .. })
                if dev && t != Terminal::NS =>
            {
                Self::after_deviation(state, tag, fresh, content)
            }
            _ => {}
        }
        Ok(())
    }
}
