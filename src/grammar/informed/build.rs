// src/grammar/informed/build.rs
//
// Building a grammar set
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Checks what the builder was given and builds the grammar set.

use super::*;

impl GrammarBuilder {
    /// Checks everything (module documentation and the methods above)
    /// and builds the grammar set, with its initial string-table
    /// entries computed from every name used (element, attribute and
    /// type names, by URI, sorted).
    ///
    /// # Errors
    ///
    /// `ErrorKind::Schema` for anything the checks reject;
    /// `ErrorKind::Limit` when a count exceeds `u32::MAX − 1`.
    ///
    /// ```
    /// use exi::{OwnedName, grammar::GrammarSet};
    /// let mut b = GrammarSet::builder();
    /// b.reserve_type(None);
    /// assert_eq!(b.build().unwrap_err().kind(), exi::ErrorKind::Schema);
    /// ```
    pub fn build(self) -> Result<GrammarSet> {
        let b = self;
        let count_ok = |n: usize| n < u32::MAX as usize - 1;
        if !count_ok(b.simple.len())
            || !count_ok(b.types.len())
            || !count_ok(b.elements.len())
        {
            return Err(Error::new(
                ErrorKind::Limit,
                "more than u32::MAX - 1 definitions",
            ));
        }
        for (_, rep) in &b.simple {
            check_rep(rep, &b.simple)?;
        }
        check_nesting(&b.simple)?;
        for ((_, rep), facet) in b.simple.iter().zip(&b.white_space) {
            if *facet != WhiteSpace::Preserve
                && !is_text(rep, |t| &b.simple[t.0 as usize].1)
            {
                return Err(schema_err("whiteSpace on a type of no strings"));
            }
        }
        for (_, states) in &b.types {
            if states.is_empty() {
                return Err(schema_err("a type grammar with no state 0"));
            }
            for st in states {
                check_state(st, states.len(), &b)?;
            }
        }
        let type_ok = |t: &TypeId| (t.0 as usize) < b.types.len();
        if !b.elements.iter().all(|(_, t, _)| type_ok(t))
            || !b.castable.iter().all(type_ok)
            || !b.derives.iter().all(|(s, t)| type_ok(s) && type_ok(t))
            || !b.globals.iter().all(|e| (e.0 as usize) < b.elements.len())
            || !b
                .attributes
                .iter()
                .all(|(_, t)| (t.0 as usize) < b.simple.len())
        {
            return Err(schema_err("unknown type or element declaration"));
        }

        let entries = b.entries()?;
        let ids = NameIds::new(&entries);
        let mut elements: Vec<ElemDef> = b
            .elements
            .iter()
            .map(|(n, ty, nil)| ElemDef {
                name: n.clone(),
                id: ids.name(n),
                ty: *ty,
                nillable: *nil,
            })
            .collect();
        let mut castable = alloc::vec![false; b.types.len()];
        for t in &b.castable {
            castable[t.0 as usize] = true;
        }
        let casts = b.casts();
        let mut bases = alloc::vec![None; b.types.len()];
        for (sub, base) in &b.bases {
            bases[sub.0 as usize] = Some(*base);
        }
        let mut types: Vec<TypeDef> = (b.types.iter().enumerate())
            .zip(casts)
            .map(|((i, (name, states)), casts)| {
                let states: Vec<Vec<IProd>> = minimize(states)
                    .iter()
                    .map(|st| {
                        st.iter().map(|p| ids.prod(p, &elements)).collect()
                    })
                    .collect();
                let has_at = |st: &Vec<IProd>| {
                    st.iter().any(|p| {
                        matches!(
                            p.term,
                            Terminal::AT(_)
                                | Terminal::AtUri(_)
                                | Terminal::AtAny
                        )
                    })
                };
                let content = states.iter().position(|st| !has_at(st));
                let content = content.unwrap_or(states.len()) as u32;
                let (prods, ends) = TypeDef::flat(states);
                TypeDef {
                    name: name.clone(),
                    content,
                    prods,
                    ends,
                    castable: castable[i],
                    casts: casts.into(),
                    base: bases[i],
                }
            })
            .collect();
        let closed = !types.iter().flat_map(|t| &*t.prods).any(|p| {
            matches!(
                p.term,
                Terminal::AtUri(_)
                    | Terminal::AtAny
                    | Terminal::SeUri(_)
                    | Terminal::SeAny
            )
        });

        let key = |e: &ElementId| local_first(&elements[e.0 as usize].name);
        let mut globals = b.globals.clone();
        globals.sort_by(|x, y| key(x).cmp(&key(y)));
        globals.dedup_by(|x, y| key(x) == key(y));
        let mut globals_at: Vec<(NameId, SimpleTypeId)> =
            b.attributes.iter().map(|(n, t)| (ids.name(n), *t)).collect();
        globals_at.sort_by_key(|a| a.0);
        globals_at.dedup_by_key(|a| a.0);
        let attributes = (b.types.iter().flat_map(|(_, st)| st).flatten())
            .filter_map(|p| match p {
                Prod::At { name, ty, .. } => Some((name, *ty)),
                _ => None,
            })
            .chain(b.attributes.iter().map(|(n, t)| (n, *t)))
            .map(|(n, t)| (n.clone(), ids.name(n), t))
            .collect();
        let (fragment, relaxed) =
            fragment(&mut elements, &mut types, attributes);
        let (simple_names, simple): (Vec<_>, Vec<_>) =
            b.simple.into_iter().unzip();
        let schema = Schema {
            simple: simple.into(),
            white_space: b.white_space.into(),
            simple_names: simple_names.into(),
            simple_meta: b.simple_meta.into(),
            types: types.into(),
            elements: elements.into(),
            globals: globals.into(),
            fragment: fragment.into(),
            relaxed,
            closed,
            builtin_only: entries == InitialEntries::builtin_types(),
            attributes: globals_at.into(),
            substitutions: b.substitutions.into(),
        };
        drop(ids);
        Ok(GrammarSet::new(entries, Some(schema)))
    }

    /// The initial string-table entries: every name used.
    fn entries(&self) -> Result<InitialEntries> {
        let mut ib = InitialEntries::schema();
        let names = (self.elements.iter().map(|(n, _, _)| n))
            .chain(self.simple.iter().filter_map(|(n, _)| n.as_ref()))
            .chain(self.types.iter().filter_map(|(n, _)| n.as_ref()))
            .chain(self.attributes.iter().map(|(n, _)| n))
            .chain(&self.extra_names);
        for n in names {
            ib = ib.local(&n.uri, &n.local);
        }
        for u in &self.extra_uris {
            ib = ib.uri(u);
        }
        for p in self.types.iter().flat_map(|(_, st)| st).flatten() {
            match p {
                Prod::At { name, .. } => ib = ib.local(&name.uri, &name.local),
                Prod::AtUri { uri, .. } | Prod::SeUri { uri, .. } => {
                    ib = ib.uri(uri)
                }
                _ => {}
            }
        }
        ib.build()
    }

    /// The named types each type may be cast to: those reachable
    /// through `derives`, starting from the type itself.
    fn casts(&self) -> Vec<Vec<TypeId>> {
        let n = self.types.len();
        let mut derived = alloc::vec![Vec::new(); n];
        for (sub, base) in &self.derives {
            derived[base.0 as usize].push(*sub);
        }
        // The last type whose casts took each type in.
        let mut seen = alloc::vec![u32::MAX; n];
        (0..n as u32)
            .map(|t| {
                let mut casts = Vec::new();
                let mut todo = alloc::vec![TypeId(t)];
                while let Some(x) = todo.pop() {
                    let i = x.0 as usize;
                    if core::mem::replace(&mut seen[i], t) == t {
                        continue;
                    }
                    if self.types[i].0.is_some() {
                        casts.push(x);
                    }
                    todo.extend_from_slice(&derived[i]);
                }
                casts
            })
            .collect()
    }
}

type Ids<'a> = hashbrown::HashMap<&'a str, u32, rustc_hash::FxBuildHasher>;

/// The string-table numbers of the names used.
struct NameIds<'a> {
    pub(super) uris: Ids<'a>,
    pub(super) locals: Vec<Ids<'a>>,
}

impl<'a> NameIds<'a> {
    pub(super) fn new(entries: &'a InitialEntries) -> Self {
        let number = |names: Vec<&'a str>| -> Ids<'a> {
            (0..).zip(names).map(|(id, name)| (name, id)).collect()
        };
        let uris = entries.uris();
        let locals = (0..uris.len() as u32)
            .map(|u| number(entries.locals(u)))
            .collect();
        NameIds { uris: number(uris), locals }
    }

    pub(super) fn uri(&self, uri: &str) -> u32 {
        self.uris[uri]
    }

    pub(super) fn name(&self, n: &OwnedName) -> NameId {
        let uri = self.uri(&n.uri);
        NameId { uri, local: self.locals[uri as usize][&*n.local] }
    }

    /// The built form of a production.
    fn prod(&self, p: &Prod, elements: &[ElemDef]) -> IProd {
        let (term, ty, elem) = match p {
            Prod::At { name, ty, .. } => {
                (Terminal::AT(self.name(name)), Some(*ty), None)
            }
            Prod::AtUri { uri, .. } => {
                (Terminal::AtUri(self.uri(uri)), None, None)
            }
            Prod::AtAny { .. } => (Terminal::AtAny, None, None),
            Prod::Se { element, .. } => {
                let id = elements[element.0 as usize].id;
                (Terminal::SE(id), None, Some(*element))
            }
            Prod::SeUri { uri, .. } => {
                (Terminal::SeUri(self.uri(uri)), None, None)
            }
            Prod::SeAny { .. } => (Terminal::SeAny, None, None),
            Prod::EE => (Terminal::EE, None, None),
            Prod::Ch { ty, .. } => (Terminal::CH, Some(*ty), None),
        };
        IProd { term, next: p.next().unwrap_or(0), ty, elem }
    }
}
