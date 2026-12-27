// src/grammar/exig/walk.rs
//
// Canonical order
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! The order of types, states and elements in an `.exig` file.

use super::*;

/// Things renumbered in the order they are added.
pub(super) struct Numbered {
    /// The new number of each old one, once added.
    pub(super) new: Vec<Option<u32>>,
    /// The old numbers, in the new order.
    pub(super) order: Vec<usize>,
}

impl Numbered {
    pub(super) fn new(n: usize) -> Self {
        Numbered { new: alloc::vec![None; n], order: Vec::new() }
    }

    /// Gives `old` the next number; `false` when it has one.
    pub(super) fn add(&mut self, old: usize) -> bool {
        if self.new[old].is_some() {
            return false;
        }
        self.new[old] = Some(self.order.len() as u32);
        self.order.push(old);
        true
    }

    /// The new number of `old`, which has been added.
    pub(super) fn get(&self, old: u32) -> u32 {
        self.new[old as usize].expect("added")
    }
}

/// States in breadth-first order from state 0, following productions in
/// order.
pub(super) fn state_order(states: &[Vec<IProd>]) -> Numbered {
    let mut out = Numbered::new(states.len());
    out.add(0);
    let mut i = 0;
    while i < out.order.len() {
        for p in &states[out.order[i]] {
            if p.term != Terminal::EE {
                out.add(p.next as usize);
            }
        }
        i += 1;
    }
    out
}

/// The canonical walk: first-reach numbers of types, elements and
/// simple types.
pub(super) struct Walk {
    pub(super) types: Numbered,
    pub(super) elements: Numbered,
    pub(super) simple: Numbered,
    pub(super) walked: Vec<bool>,
    /// The global attributes, by local name then URI.
    pub(super) attributes: Vec<(crate::NameId, SimpleTypeId)>,
}

impl Walk {
    /// Everything in the set in canonical order, and its global
    /// elements in theirs.
    pub(super) fn of(
        s: &Schema,
        entries: &InitialEntries,
    ) -> (Walk, Vec<ElementId>) {
        let mut w = Walk {
            types: Numbered::new(s.types.len()),
            elements: Numbered::new(s.elements.len()),
            simple: Numbered::new(s.simple.len()),
            walked: alloc::vec![false; s.types.len()],
            attributes: s.attributes.clone(),
        };
        // Named types first: the built-in types `builtinTypes` stands
        // for by local name, then the others by URI then local name.
        let builtin = |n: &OwnedName| {
            &*n.uri == XS && crate::tables::XSD_TYPES.contains(&&*n.local)
        };
        let mut named: Vec<(&OwnedName, usize)> = s
            .types
            .iter()
            .enumerate()
            .filter_map(|(i, t)| Some((t.name.as_ref()?, i)))
            .collect();
        named.sort_by_key(|(n, _)| (!builtin(n), &*n.uri, &*n.local));
        for &(_, t) in &named {
            w.types.add(t);
        }
        // Then a depth-first walk from the built-in types (so their
        // simple types come first too), the globals, then the other
        // named types.
        for &(_, t) in named.iter().filter(|(n, _)| builtin(n)) {
            w.ty(s, t);
        }
        let mut globals: Vec<ElementId> = s.globals.clone();
        globals.sort_by_key(|g| local_first(&s.elem(*g).name));
        for g in &globals {
            w.element(s, g.0 as usize);
        }
        for &(_, t) in &named {
            w.ty(s, t);
        }
        // Elements no walk reaches still name FragmentContent entries.
        // Types already numbered tell those of one name apart.
        let mut rest: Vec<usize> = (0..s.elements.len())
            .filter(|&e| {
                w.elements.new[e].is_none()
                    && Some(s.elements[e].ty) != s.relaxed
            })
            .collect();
        rest.sort_by_key(|&e| {
            let d = &s.elements[e];
            let ty = w.types.new[d.ty.0 as usize].unwrap_or(u32::MAX);
            (local_first(&d.name), ty, d.nillable)
        });
        for e in rest {
            w.element(s, e);
        }
        let locals: Vec<Vec<&str>> = (0..entries.uris().len() as u32)
            .map(|u| entries.locals(u))
            .collect();
        // URIs beyond the fixed ones are numbered in sorted order, but
        // the fixed ones are not, so compare the strings.
        let uris = entries.uris();
        w.attributes.sort_by_key(|(id, _)| {
            (locals[id.uri as usize][id.local as usize], uris[id.uri as usize])
        });
        for i in 0..w.attributes.len() {
            w.simple(s, w.attributes[i].1);
        }
        (w, globals)
    }

    pub(super) fn element(&mut self, s: &Schema, e: usize) {
        if self.elements.add(e) {
            self.ty(s, s.elements[e].ty.0 as usize);
        }
    }

    pub(super) fn ty(&mut self, s: &Schema, t: usize) {
        // The types being walked, each with its productions still to
        // come: types can nest as deep as a schema is long.
        let mut open = Vec::new();
        let mut next = Some(t);
        loop {
            if let Some(t) = next.take() {
                if !core::mem::replace(&mut self.walked[t], true) {
                    self.types.add(t);
                    let states = &s.types[t].states;
                    let order = state_order(states).order.into_iter();
                    open.push(order.flat_map(move |st| &states[st]));
                }
            }
            let Some(productions) = open.last_mut() else { return };
            let Some(p) = productions.next() else {
                open.pop();
                continue;
            };
            if let Some(ty) = p.ty {
                self.simple(s, ty);
            }
            if let Some(e) = p.elem.filter(|e| self.elements.add(e.0 as usize))
            {
                next = Some(s.elem(e).ty.0 as usize);
            }
        }
    }

    pub(super) fn simple(&mut self, s: &Schema, mut t: SimpleTypeId) {
        while self.simple.add(t.0 as usize) {
            match s.rep(t) {
                Representation::List(dep)
                | Representation::Enumeration { base: dep, .. } => t = *dep,
                _ => return,
            }
        }
    }

    pub(super) fn simple_id(&self, t: SimpleTypeId) -> SimpleTypeId {
        SimpleTypeId(self.simple.get(t.0))
    }
}
