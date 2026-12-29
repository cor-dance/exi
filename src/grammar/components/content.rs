// src/grammar/components/content.rs
//
// Content models to states
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Content models as states: Glushkov's construction, then subsets
//! (EXI §8.5.4.1).

use super::*;

/// The content states of a particle: a deterministic automaton over
/// its positions. `between` is the wildcard of interleaved open
/// content: an element it matches leaves the state as it is.
pub(super) fn content_states(
    m: &Particle,
    between: Option<&Wild>,
    mixed: bool,
    string: SimpleTypeId,
    max_states: usize,
) -> Result<Vec<Vec<Prod>>> {
    let ch = |s: &mut Vec<Prod>, me: u32| {
        if mixed {
            s.push(Prod::Ch { ty: string, next: me });
        }
    };
    // xs:all: one state that loops over its elements (EXI
    // §8.5.4.1.6).
    if let Term::All(items) = &m.term {
        let mut s = Vec::new();
        for it in items {
            collect_all_prods(&it.term, &mut s);
        }
        s.push(Prod::EE);
        ch(&mut s, 0);
        return Ok(alloc::vec![s]);
    }
    let mut g = Glushkov {
        max_states,
        budget: max_states.saturating_mul(WORK_PER_STATE),
        ..Glushkov::default()
    };
    let f = g.particle(m)?;
    let between = between.map(TermKey::of).unwrap_or_default();
    for k in &between {
        g.name(k);
    }
    // Each position's group keys: rank, then the terminal.
    let ranks: Vec<Vec<(u8, usize)>> = g
        .keys
        .iter()
        .map(|ks| ks.iter().map(|k| (k.rank(), g.order(k))).collect())
        .collect();
    // Subset construction from the start position.
    const START: usize = usize::MAX;
    let mut sets: Vec<Vec<usize>> = alloc::vec![alloc::vec![START]];
    let mut state_index: BTreeMap<Vec<usize>, usize> = BTreeMap::new();
    state_index.insert(alloc::vec![START], 0);
    let mut out: Vec<Vec<Prod>> = Vec::new();
    // The state that last saw each position, to skip repeats.
    let mut seen = alloc::vec![usize::MAX; g.keys.len()];
    let mut i = 0;
    while i < sets.len() {
        let set = sets[i].clone();
        let mut follows: Vec<usize> = Vec::new();
        for &p in &set {
            let n = if p == START { f.first.len() } else { g.follow[p].len() };
            g.spend(n)?;
            let from = if p == START { &f.first } else { &g.follow[p] };
            for &q in from {
                if seen[q] != i {
                    seen[q] = i;
                    follows.push(q);
                }
            }
        }
        let more = |n: usize| n.saturating_sub(1);
        let keys: usize = follows.iter().map(|&q| more(g.keys[q].len())).sum();
        g.spend(keys + more(between.len()) * set.len())?;
        // Group by what each position matches. Groups are ordered by
        // rank, then by the first leaf particle in schema order that
        // gives this state the terminal (EXI §8.5.4.3).
        let mut groups: BTreeMap<(u8, usize), Group> = BTreeMap::new();
        for &q in &follows {
            for (j, (k, gk)) in g.keys[q].iter().zip(&ranks[q]).enumerate() {
                let at = (gk.0, g.leaf[q], j);
                let e = groups.entry(*gk).or_insert_with(|| Group {
                    at,
                    key: k.clone(),
                    target: Vec::new(),
                });
                e.at = e.at.min(at);
                e.target.push(q);
            }
        }
        for (j, k) in between.iter().enumerate() {
            let at = (k.rank(), usize::MAX, j);
            groups
                .entry((at.0, g.order(k)))
                .or_insert_with(|| Group {
                    at,
                    key: k.clone(),
                    target: Vec::new(),
                })
                .target
                .extend(&set);
        }
        // SE(uri:*) comes before SE(*), so it leads where both do.
        if !between.is_empty() {
            let any: Vec<usize> = groups
                .range((2, 0)..)
                .flat_map(|(_, any)| any.target.iter().copied())
                .collect();
            let uris = groups.range((1, 0)..(2, 0)).count();
            g.spend(uris.saturating_mul(any.len()))?;
            for (_, uri) in groups.range_mut((1, 0)..(2, 0)) {
                uri.target.extend(&any);
            }
        }
        let mut groups: Vec<Group> = groups.into_values().collect();
        groups.sort_by_key(|grp| grp.at);
        let mut s = Vec::new();
        for Group { key: k, mut target, .. } in groups {
            target.sort();
            target.dedup();
            let next = match state_index.get(&target) {
                Some(&j) => j,
                None => {
                    if sets.len() >= max_states {
                        return Err(too_many_states());
                    }
                    let j = sets.len();
                    state_index.insert(target.clone(), j);
                    sets.push(target);
                    j
                }
            } as u32;
            s.push(match k {
                TermKey::Elem(e, _) => Prod::Se { element: e, next },
                TermKey::Uri(u) => Prod::SeUri { uri: u.into(), next },
                TermKey::Any => Prod::SeAny { next },
            });
        }
        let accepts = set.iter().any(|p| {
            if *p == START { f.nullable } else { f.last.contains(p) }
        });
        if accepts {
            s.push(Prod::EE);
        }
        ch(&mut s, i as u32);
        out.push(s);
        i += 1;
    }
    Ok(out)
}

/// The positions one terminal leads to from a state.
struct Group {
    /// Rank, then the first leaf particle and key that give it.
    at: (u8, usize, usize),
    key: TermKey,
    target: Vec<usize>,
}

fn collect_all_prods(term: &Term, out: &mut Vec<Prod>) {
    match term {
        Term::Elem(es) => {
            for (e, _) in es {
                out.push(Prod::Se { element: *e, next: 0 });
            }
        }
        Term::Any(Wild::Any) => out.push(Prod::SeAny { next: 0 }),
        Term::Any(Wild::List(us)) => {
            for u in us {
                out.push(Prod::SeUri { uri: u.as_str().into(), next: 0 });
            }
        }
        Term::Seq(items) | Term::Choice(items) | Term::All(items) => {
            for it in items {
                collect_all_prods(&it.term, out);
            }
        }
    }
}
