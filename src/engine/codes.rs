// src/engine/codes.rs
//
// EXI event code tables, production lookup and caching
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use alloc::vec::Vec;
#[cfg(not(feature = "std"))]
use core::cell::OnceCell;
#[cfg(feature = "std")]
use std::sync::OnceLock as OnceCell;

use rustc_hash::FxBuildHasher;

use super::{FrameKind, Map, State, Top, XSI_NIL, XSI_TYPE};
use crate::grammar::builtin::{CodeTable, Keep, TopLevel};
use crate::grammar::informed::{ElementId, IProd, Schema};
use crate::grammar::{EventCode, Terminal};
use crate::{Options, Result};

/// TypeEmpty keeps the attribute productions. Only a state that
/// could start content can end the element instead.
fn empty_type(prods: &[IProd], tag: bool) -> impl Iterator<Item = Terminal> {
    let n = prods.partition_point(|p| {
        tag && matches!(p.term, Terminal::AT(_) | Terminal::AtUri(_) | Terminal::AtAny)
    });
    prods[..n]
        .iter()
        .map(|p| p.term)
        .chain((n < prods.len() || !tag).then_some(Terminal::EE))
}

/// A code table from full codes, keeping the productions the options
/// keep.
fn pruned(full: &[(Terminal, EventCode)], keep: Keep) -> CodeTable {
    CodeTable::pruned(full, crate::grammar::builtin::keeps(keep))
}

/// SE(\*) or SE(uri:\*).
#[cfg(feature = "exi2")]
fn is_wildcard(p: &IProd) -> bool {
    matches!(p.term, Terminal::SeAny | Terminal::SeUri(_))
}

fn embedded(_keep: Keep) -> u16 {
    #[cfg(feature = "exi2")]
    return _keep.fr as u16;
    #[cfg(not(feature = "exi2"))]
    0
}

/// Code and part widths from the same grammar lookup. A pending SE
/// keeps both until its attributes arrive.
#[derive(Clone, Copy)]
pub(crate) struct WriteCode<'g> {
    pub code: Code<'g>,
    pub widths: [u8; 3],
}

/// An event code, with the schema production it stands for when the
/// search for the code met it: the state then need not find it again.
#[derive(Clone, Copy)]
pub(crate) struct Code<'g> {
    code: EventCode,
    pub(super) prod: Option<&'g IProd>,
}

impl From<EventCode> for Code<'_> {
    fn from(code: EventCode) -> Self {
        Self { code, prod: None }
    }
}

impl core::ops::Deref for Code<'_> {
    type Target = EventCode;
    fn deref(&self) -> &EventCode {
        &self.code
    }
}

impl WriteCode<'_> {
    fn new(code: EventCode, count: impl Fn(&[u32]) -> u32) -> Self {
        let parts = code.parts();
        let mut widths = [0; 3];
        for (i, w) in widths[..parts.len()].iter_mut().enumerate() {
            *w = crate::coding::width(count(&parts[..i]));
        }
        Self { code: code.into(), widths }
    }
}

/// What [`State::declared`] returns.
#[derive(Clone, Copy)]
pub(crate) struct Declared<'g> {
    pub prods: &'g [IProd],
    count: u32,
}

impl<'g> Declared<'g> {
    #[inline]
    pub fn code(&self, i: usize) -> WriteCode<'g> {
        let code = EventCode::new(&[i as u32]);
        WriteCode {
            code: Code { code, prod: Some(&self.prods[i]) },
            widths: [crate::coding::width(self.count), 0, 0],
        }
    }

    #[inline]
    pub fn matched(&self, term: Terminal) -> Option<WriteCode<'g>> {
        let i = self.prods.iter().position(|p| p.term == term)?;
        Some(self.code(i))
    }
}

/// Wide informed states index their first production for each terminal.
/// Additional productions can offer the same terminal with a longer
/// code.
pub(crate) struct CachedTable {
    table: CodeTable,
    first: OnceCell<Map<Terminal, WriteCode<'static>>>,
}

impl CachedTable {
    fn new(table: CodeTable) -> Self {
        Self { table, first: OnceCell::new() }
    }

    fn matched(&self, term: Terminal) -> Option<WriteCode<'static>> {
        if self.table.entries().len() < 32 {
            return self.table.code(term)
                .map(|code| WriteCode::new(code, |p| self.table.count(p)));
        }
        // Readers only need the forward table.
        let first = self.first.get_or_init(|| {
            let mut first = Map::with_hasher(FxBuildHasher);
            for &(term, code) in self.table.entries() {
                first.entry(term).or_insert_with(|| {
                    WriteCode::new(code, |p| self.table.count(p))
                });
            }
            first
        });
        first.get(&term).copied()
    }
}

/// The event codes of the current state. Ordinary strict states use
/// production indexes directly as their one-part codes.
pub(crate) enum Table<'a> {
    Flat(&'a [IProd]),
    Borrowed(&'a CodeTable),
    Ref(core::cell::Ref<'a, CachedTable>),
}

impl Table<'_> {
    pub(super) fn explicit(&self) -> Option<&CodeTable> {
        match self {
            Table::Flat(_) => None,
            Table::Borrowed(t) => Some(t),
            Table::Ref(t) => Some(&t.table),
        }
    }

    /// Whether a built-in grammar has learned a name: an element's with
    /// `se`, else an attribute's. Learned productions come first.
    pub fn learned_name(&self, se: bool) -> bool {
        self.explicit().is_some_and(|t| {
            let learned = t.entries().iter().take_while(|(_, c)| c.len() == 1);
            learned.into_iter().any(|(t, _)| match t {
                Terminal::SE(_) => se,
                Terminal::AT(_) => !se,
                _ => false,
            })
        })
    }

    pub fn matched(&self, term: Terminal) -> Option<WriteCode<'static>> {
        match self {
            Table::Flat(prods) => {
                let i = prods.iter().position(|p| p.term == term)?;
                Some(WriteCode {
                    code: EventCode::new(&[i as u32]).into(),
                    widths: [crate::coding::width(prods.len() as u32), 0, 0],
                })
            }
            Table::Borrowed(t) => {
                Some(WriteCode::new(t.code(term)?, |p| t.count(p)))
            }
            Table::Ref(t) => t.matched(term),
        }
    }

    #[cfg(all(test, feature = "std"))]
    pub(super) fn code(&self, term: Terminal) -> Option<EventCode> {
        self.matched(term).map(|m| *m.code)
    }

    pub fn matched_with_len(
        &self,
        term: Terminal,
        len: u8,
    ) -> Option<WriteCode<'static>> {
        match self.explicit() {
            Some(t) => t.entries().iter()
                .find(|(t, c)| *t == term && c.len() == len)
                .map(|(_, c)| WriteCode::new(*c, |p| t.count(p))),
            None if len == 1 => self.matched(term),
            None => None,
        }
    }

    #[inline]
    pub fn count(&self, prefix: &[u32]) -> u32 {
        match self {
            Table::Flat(prods) if prefix.is_empty() => prods.len() as u32,
            Table::Flat(_) => 0,
            Table::Borrowed(t) => t.count(prefix),
            Table::Ref(t) => t.table.count(prefix),
        }
    }
}

/// Content event codes, their corresponding element declarations,
/// and the document-end event codes.
pub(super) type InformedTop = (CodeTable, Vec<Option<ElementId>>, CodeTable);

/// Immutable document or fragment tables shared by a grammar set. A
/// built-in fragment becomes private when it learns.
pub(crate) struct TopTables {
    pub(super) builtin: TopLevel,
    pub(super) informed: Option<InformedTop>,
    /// The schema-informed fragment grammar inside a self-contained
    /// element of a document (EXI §8.5.4.4.1, SC).
    pub(super) informed_sc: Option<InformedTop>,
}

impl TopTables {
    pub(crate) fn new(
        schema: Option<&Schema>,
        opts: &Options,
        keep: Keep,
    ) -> Self {
        let builtin_top = if opts.fragment() {
            TopLevel::fragment(keep)
        } else {
            TopLevel::document(keep)
        };
        let fragment = opts.fragment();
        let informed = schema.map(|s| informed_top(s, fragment, opts, keep));
        let informed_sc = schema
            .filter(|_| keep.sc && !fragment)
            .map(|s| informed_top(s, true, opts, keep));
        Self { builtin: builtin_top, informed, informed_sc }
    }
}

/// The schema-informed document or fragment grammar (EXI §8.5.1,
/// §8.5.2): its content table, the element of each production, and its
/// end table.
fn informed_top(
    s: &Schema,
    fragment: bool,
    opts: &Options,
    keep: Keep,
) -> InformedTop {
    let list = if fragment { &s.fragment } else { &s.globals };
    let mut terms: Vec<Terminal> =
        list.iter().map(|e| Terminal::SE(s.elem(*e).id)).collect();
    let mut elems: Vec<Option<ElementId>> =
        list.iter().copied().map(Some).collect();
    terms.push(Terminal::SeAny);
    elems.push(None);
    if fragment {
        terms.push(Terminal::ED);
        elems.push(None);
    }
    if opts.strict() {
        return (
            CodeTable::flat(terms),
            elems,
            CodeTable::flat([Terminal::ED]),
        );
    }
    // Not strict: DT, CM and PI after the first level, as in the
    // built-in document and fragment grammars, pruned by the options.
    let n = terms.len() as u32;
    let mut full: Vec<(Terminal, EventCode)> = terms
        .into_iter()
        .enumerate()
        .map(|(i, t)| (t, EventCode::new(&[i as u32])))
        .collect();
    let mut end: Vec<(Terminal, EventCode)> =
        alloc::vec![(Terminal::ED, EventCode::new(&[0]))];
    if fragment {
        full.push((Terminal::CM, EventCode::new(&[n, 0])));
        full.push((Terminal::PI, EventCode::new(&[n, 1])));
    } else {
        full.push((Terminal::DT, EventCode::new(&[n, 0])));
        full.push((Terminal::CM, EventCode::new(&[n, 1, 0])));
        full.push((Terminal::PI, EventCode::new(&[n, 1, 1])));
        end.push((Terminal::CM, EventCode::new(&[1, 0])));
        end.push((Terminal::PI, EventCode::new(&[1, 1])));
    }
    (pruned(&full, keep), elems, pruned(&end, keep))
}

impl<'g> State<'g> {
    /// The schema-informed top-level grammar in effect: inside a
    /// self-contained element, the fragment grammar.
    pub(super) fn informed_top(&self) -> Option<&InformedTop> {
        #[cfg(feature = "std")]
        let (tables, sc) =
            (&self.top_tables.informed, &self.top_tables.informed_sc);
        #[cfg(not(feature = "std"))]
        let (tables, sc) = (&self.informed_top, &self.informed_sc);
        match sc {
            Some(sc) if self.in_sc() => Some(sc),
            _ => tables.as_ref(),
        }
    }

    fn builtin_top(&self) -> &TopLevel {
        #[cfg(feature = "std")]
        return self.builtin_top.as_ref().unwrap_or(&self.top_tables.builtin);
        #[cfg(not(feature = "std"))]
        self.builtin_top.as_ref().expect("owned tables")
    }

    /// In a strict informed state, the productions its type declares,
    /// whose codes are their places, and how many values the first part
    /// of a code has. The codes strict adds for `xsi:type` and
    /// `xsi:nil` come after them, in [`table`](Self::table).
    #[inline]
    pub fn declared(&self) -> Option<Declared<'g>> {
        if !self.opts.strict() || embedded(self.keep) != 0 {
            return None;
        }
        let FrameKind::Informed {
            ty,
            state,
            fresh,
            empty: false,
            nillable,
            ..
        } = self.stack.last()?.kind
        else {
            return None;
        };
        let td = self.schema?.ty(ty);
        let prods = td.state(state);
        let more = state == 0 && fresh && (td.castable || nillable);
        Some(Declared { prods, count: prods.len() as u32 + more as u32 })
    }

    /// The code table of the current state.
    // Forcing this into every caller costs several KiB on the ESP32-C6.
    #[cfg_attr(feature = "std", inline(always))]
    pub fn table(&self) -> Result<Table<'_>> {
        let Some(f) = self.stack.last() else {
            return Ok(match (self.top, self.informed_top()) {
                (Top::Done, _) => Table::Flat(&[]),
                (Top::Content, Some((t, _, _))) => Table::Borrowed(t),
                (Top::End, Some((_, _, end))) => Table::Borrowed(end),
                (Top::Content, None) => {
                    Table::Borrowed(self.builtin_top().content())
                }
                (Top::End, None) => Table::Borrowed(self.builtin_top().end()),
            });
        };
        match f.kind {
            FrameKind::Builtin { grammar, content } => {
                let g = &self.elems.grammars[grammar];
                Ok(Table::Borrowed(if content {
                    g.content()
                } else {
                    g.start_tag()
                }))
            }
            #[cfg(feature = "profile")]
            FrameKind::CappedBuiltin { learned_xsi } => {
                let (t0, t1) = self
                    .capped_tables
                    .as_ref()
                    .expect("capped tables initialized when capped");
                Ok(Table::Borrowed(if learned_xsi { t1 } else { t0 }))
            }
            FrameKind::Informed { ty, state, tag, fresh, empty, nillable } => {
                let td = self.schema()?.ty(ty);
                let key = crate::grammar::TableKey {
                    ty: ty.0,
                    state,
                    flags: (tag as u16)
                        | (fresh as u16) << 1
                        | (empty as u16) << 2
                        | (nillable as u16) << 3
                        | self.table_flags,
                };
                if !self.opts.strict() {
                    return Ok(self.cached(key, || {
                        self.non_strict_table(td, state, tag, fresh, empty)
                    }));
                }
                if empty {
                    return Ok(self.cached(key, || {
                        CodeTable::flat(empty_type(td.state(state), tag))
                    }));
                }
                let prods = td.state(state);
                #[cfg(feature = "exi2")]
                let fr = self.keep.fr && prods.iter().any(is_wildcard);
                #[cfg(not(feature = "exi2"))]
                let fr = false;
                if fr || state == 0 && fresh && (td.castable || nillable) {
                    return Ok(self.cached(key, || {
                        let mut t =
                            CodeTable::flat(prods.iter().map(|p| p.term));
                        let n = prods.len() as u32;
                        let mut k = 0;
                        let fresh = state == 0 && fresh;
                        if fresh && td.castable {
                            t.push(Terminal::AT(XSI_TYPE), &[n, k]);
                            k += 1;
                        }
                        if fresh && nillable {
                            t.push(Terminal::AT(XSI_NIL), &[n, k]);
                            k += 1;
                        }
                        #[cfg(feature = "exi2")]
                        if fr {
                            t.push(Terminal::FR, &[n + (k > 0) as u32]);
                        }
                        let _ = k;
                        t
                    }));
                }
                Ok(Table::Flat(prods))
            }
        }
    }

    /// The options bits of a [`TableKey`](crate::grammar::TableKey): strictness and what
    /// is kept.
    pub(super) fn keep_bits(strict: bool, k: Keep) -> u16 {
        (strict as u16)
            | (k.ns as u16) << 1
            | (k.sc as u16) << 2
            | (k.dtd as u16) << 3
            | (k.comments as u16) << 4
            | (k.pis as u16) << 5
            | embedded(k) << 6
    }

    /// The table for `key`, cached per stream and shared across streams
    /// via `grammars` when `std` is enabled.
    fn cached(
        &self,
        key: crate::grammar::TableKey,
        make: impl FnOnce() -> CodeTable,
    ) -> Table<'_> {
        if let Ok(t) = core::cell::Ref::filter_map(self.tables.borrow(), |m| {
            m.get(&key).map(|t| &**t)
        }) {
            return Table::Ref(t);
        }
        #[cfg(feature = "std")]
        let t = {
            let cache = self.grammars.table_cache();
            let mut map = cache.lock().unwrap_or_else(|e| e.into_inner());
            map.entry(key)
                .or_insert_with(|| alloc::sync::Arc::new(CachedTable::new(make())))
                .clone()
        };
        #[cfg(not(feature = "std"))]
        let t = alloc::boxed::Box::new(CachedTable::new(make()));
        self.tables.borrow_mut().insert(key, t);
        Table::Ref(core::cell::Ref::map(self.tables.borrow(), |m| &*m[&key]))
    }

    /// The code table of an informed state without strict: its
    /// productions, then those EXI adds so that any content can be
    /// encoded (EXI 8.5.4.4.1), in EXIficient's order:
    ///
    /// | State | Second level, in order |
    /// |---|---|
    /// | First start tag | EE (when no first-level EE), AT(xsi:type), AT(xsi:nil), AT(\*), AT [untyped value] (third level: each declared AT(qname), then AT(\*)), NS, SC, SE(\*), CH [untyped value], ER, CM and PI (third level) |
    /// | Other start tag | EE, AT(\*), AT [untyped value], SE(\*), CH, ER, CM and PI |
    /// | Element content | EE, SE(\*), CH, ER, CM and PI |
    ///
    /// NS, SC, ER, CM and PI are kept only when the options keep them.
    fn non_strict_table(
        &self,
        td: &crate::grammar::informed::TypeDef,
        state: u32,
        tag: bool,
        fresh: bool,
        empty: bool,
    ) -> CodeTable {
        let prods = td.state(state);
        let start = tag;
        let first_level: Vec<Terminal> = if empty {
            empty_type(prods, start).collect()
        } else {
            prods.iter().map(|p| p.term).collect()
        };
        let n = first_level.len() as u32;
        let has_ee = first_level.contains(&Terminal::EE);
        let declared_count = first_level
            .iter()
            .filter(|t| matches!(t, Terminal::AT(_)))
            .count() as u32;
        let mut full: Vec<(Terminal, EventCode)> = first_level
            .iter()
            .enumerate()
            .map(|(i, t)| (*t, EventCode::new(&[i as u32])))
            .collect();
        let mut k = 0u32;
        let second = |full: &mut Vec<(Terminal, EventCode)>,
                      k: &mut u32,
                      t: Terminal| {
            full.push((t, EventCode::new(&[n, *k])));
            *k += 1;
        };
        if !has_ee {
            second(&mut full, &mut k, Terminal::EE);
        }
        let first = fresh;
        if first {
            second(&mut full, &mut k, Terminal::AT(XSI_TYPE));
            second(&mut full, &mut k, Terminal::AT(XSI_NIL));
        }
        if first || start {
            second(&mut full, &mut k, Terminal::AtAny);
            let mut j = 0u32;
            for t in &first_level {
                if matches!(t, Terminal::AT(_)) {
                    full.push((*t, EventCode::new(&[n, k, j])));
                    j += 1;
                }
            }
            full.push((Terminal::AtAny, EventCode::new(&[n, k, declared_count])));
            k += 1;
        }
        if first {
            second(&mut full, &mut k, Terminal::NS);
            second(&mut full, &mut k, Terminal::SC);
        }
        second(&mut full, &mut k, Terminal::SeAny);
        second(&mut full, &mut k, Terminal::CH);
        second(&mut full, &mut k, Terminal::ER);
        full.push((Terminal::CM, EventCode::new(&[n, k, 0])));
        full.push((Terminal::PI, EventCode::new(&[n, k, 1])));
        // After the last code as long as that of the state's own
        // wildcard, or of the SE(*) added above.
        #[cfg(feature = "exi2")]
        full.push((
            Terminal::FR,
            if !empty && prods.iter().any(is_wildcard) {
                EventCode::new(&[n + 1])
            } else {
                EventCode::new(&[n, k + 1])
            },
        ));
        pruned(&full, self.keep)
    }
}
