// src/grammar/informed/check.rs
//
// Checks on grammars
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Rules for simple types and states.

use super::*;
use hashbrown::HashSet;
use rustc_hash::FxBuildHasher;

pub(super) fn check_rep(
    rep: &Representation,
    all: &[(Option<OwnedName>, Representation)],
) -> Result<()> {
    let valid = |t: &SimpleTypeId| (t.0 as usize) < all.len();
    #[cfg(feature = "exi2")]
    if rep.refs().iter().any(|t| {
        let inner = all.get(t.0 as usize).map(|(_, r)| r);
        matches!(inner, Some(Representation::Sensitive(_)))
    }) {
        return Err(schema_err("a sensitive value is a whole value"));
    }
    match rep {
        #[cfg(feature = "exi2")]
        Representation::Sensitive(t)
            if !matches!(
                all.get(t.0 as usize),
                Some((
                    _,
                    Representation::String { charset: None }
                        | Representation::Binary(_)
                ))
            ) =>
        {
            Err(schema_err("sensitive: a string or binary type"))
        }
        Representation::String { charset: Some(cs) }
            if cs.is_empty()
                || cs.len() > 255
                || !cs.windows(2).all(|w| w[0] < w[1]) =>
        {
            Err(schema_err(
                "restricted character set: 1 to 255 characters, sorted, no duplicates",
            ))
        }
        Representation::Integer(IntegerRep::Bounded { min, max })
            if min > max || (*max as i128 - *min as i128) >= 4096 =>
        {
            Err(schema_err(
                "bounded integer: min ≤ max and at most 4096 values",
            ))
        }
        Representation::List(item)
            if !valid(item)
                || matches!(
                    all[item.0 as usize].1,
                    Representation::List(_)
                ) =>
        {
            Err(schema_err("list item type: a simple type that is not a list"))
        }
        Representation::Enumeration { values, base }
            if values.is_empty() || !valid(base) =>
        {
            Err(schema_err(
                "enumeration: at least one value and a valid base type",
            ))
        }
        #[cfg(feature = "exi2")]
        Representation::Number { places: u32::MAX, .. } => {
            Err(schema_err("a number with too many decimal places"))
        }
        #[cfg(feature = "exi2")]
        Representation::Union(members)
            if members.is_empty() || !members.iter().all(valid) =>
        {
            Err(schema_err("union: at least one member, and valid types"))
        }
        #[cfg(feature = "exi2")]
        Representation::Pieces(p) => {
            let n = p.states.len();
            if n == 0 || p.states.iter().any(Vec::is_empty) {
                return Err(schema_err("pieces without a state or a piece"));
            }
            if !all_end(&p.states) {
                return Err(schema_err("pieces with a state without an end"));
            }
            for state in &p.states {
                if p.tokens && !delimited(state, &p.states) {
                    return Err(schema_err(
                        "tokens: a value needs a text or an end after it",
                    ));
                }
                let mut texts = HashSet::with_hasher(FxBuildHasher);
                let mut others = [false; 3];
                for piece in state {
                    let (new, next) = match piece {
                        Piece::Text { text, next } => {
                            (texts.insert(text), *next)
                        }
                        Piece::Value { ty, next } => {
                            if !valid(ty) {
                                return Err(schema_err("unknown simple type"));
                            }
                            let number = matches!(
                                all[ty.0 as usize].1,
                                Representation::Number { .. }
                            );
                            let kind = &mut others[usize::from(number)];
                            (!core::mem::replace(kind, true), *next)
                        }
                        Piece::End => {
                            (!core::mem::replace(&mut others[2], true), 0)
                        }
                    };
                    if !new {
                        return Err(schema_err(
                            "a state with two ways to take one text",
                        ));
                    }
                    if next as usize >= n {
                        return Err(schema_err(
                            "a piece names a state that does not exist",
                        ));
                    }
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// The state after a piece, if it names one that exists.
#[cfg(feature = "exi2")]
fn after<'a>(p: &Piece, all: &'a [Vec<Piece>]) -> Option<&'a Vec<Piece>> {
    match p {
        Piece::Text { next, .. } | Piece::Value { next, .. } => {
            all.get(*next as usize)
        }
        Piece::End => None,
    }
}

/// Whether each state has a way to an end. Pieces can take no bits, so
/// a reader would go on forever in one that has none.
#[cfg(feature = "exi2")]
fn all_end(states: &[Vec<Piece>]) -> bool {
    let mut from = alloc::vec![Vec::new(); states.len()];
    let mut ends = Vec::new();
    for (i, state) in states.iter().enumerate() {
        for piece in state {
            match piece {
                Piece::End => ends.push(i),
                Piece::Text { next, .. } | Piece::Value { next, .. } => {
                    if let Some(f) = from.get_mut(*next as usize) {
                        f.push(i);
                    }
                }
            }
        }
    }
    let mut seen = alloc::vec![false; states.len()];
    while let Some(i) = ends.pop() {
        if !core::mem::replace(&mut seen[i], true) {
            ends.append(&mut from[i]);
        }
    }
    seen.iter().all(|&s| s)
}

/// Whether the texts around the values of `tokens` tell where they end.
#[cfg(feature = "exi2")]
fn delimited(state: &[Piece], all: &[Vec<Piece>]) -> bool {
    let value = |p: &Piece| matches!(p, Piece::Value { .. });
    state.iter().all(|p| match p {
        Piece::Text { text, .. } => !text.is_empty(),
        Piece::Value { .. } => {
            state.len() == 1
                && after(p, all).is_none_or(|s| !s.iter().any(value))
        }
        Piece::End => true,
    })
}

/// How deep simple types may refer to each other: 64, and two for the
/// built-in ones, which can be a list.
const MAX_NESTING: usize = 66;
/// Most members a union may come to, with those of the types in it.
const MAX_MEMBERS: usize = 4096;

/// Coding a value follows the types it refers to, so they may not go in
/// a circle, nest too deep or come to too many.
pub(super) fn check_nesting(
    all: &[(Option<OwnedName>, Representation)],
) -> Result<()> {
    // The depth and members of each type once known.
    let mut known = alloc::vec![None; all.len()];
    for i in 0..all.len() {
        nesting(all, &mut known, i, 1)?;
    }
    Ok(())
}

fn nesting(
    all: &[(Option<OwnedName>, Representation)],
    known: &mut [Option<(usize, usize)>],
    i: usize,
    level: usize,
) -> Result<(usize, usize)> {
    if let Some(cost) = known[i] {
        return Ok(cost);
    }
    let deep = || schema_err("simple types that nest too deep or in a circle");
    if level > MAX_NESTING {
        return Err(deep());
    }
    let rep = &all[i].1;
    let refs = rep.refs();
    #[cfg(feature = "exi2")]
    let union = matches!(rep, Representation::Union(_));
    #[cfg(not(feature = "exi2"))]
    let union = false;
    let (mut depth, mut members) = (1, if union { refs.len() } else { 0 });
    for t in refs {
        let (d, m) = nesting(all, known, t.0 as usize, level + 1)?;
        depth = depth.max(d + 1);
        members += m;
        if depth > MAX_NESTING {
            return Err(deep());
        }
        if members > MAX_MEMBERS {
            return Err(schema_err("a union with too many members"));
        }
    }
    known[i] = Some((depth, members));
    Ok((depth, members))
}

pub(super) fn check_state(
    state: &[Prod],
    n_states: usize,
    b: &GrammarBuilder,
) -> Result<()> {
    if state.is_empty() {
        return Err(schema_err("a state with no productions"));
    }
    for (i, p) in state.iter().enumerate() {
        if p.next().is_some_and(|n| n as usize >= n_states) {
            return Err(schema_err(
                "a production names a state that does not exist",
            ));
        }
        match p {
            Prod::At { ty, .. } | Prod::Ch { ty, .. }
                if ty.0 as usize >= b.simple.len() =>
            {
                return Err(schema_err("unknown simple type"));
            }
            Prod::Se { element, .. }
                if element.0 as usize >= b.elements.len() =>
            {
                return Err(schema_err("unknown element declaration"));
            }
            _ => {}
        }
        if i == 0 {
            continue;
        }
        let ordered = match state[i - 1].code_order(p) {
            Ordering::Less => true,
            // Schema order; duplicates below.
            Ordering::Equal => {
                matches!(p, Prod::Se { .. } | Prod::SeUri { .. })
            }
            Ordering::Greater => false,
        };
        if !ordered {
            return Err(schema_err(
                "productions out of order, or a terminal given twice",
            ));
        }
    }
    let mut names = HashSet::with_hasher(FxBuildHasher);
    let mut uris = HashSet::with_hasher(FxBuildHasher);
    for p in state {
        let new = match p {
            Prod::Se { element, .. } => {
                names.insert(&b.elements[element.0 as usize].0)
            }
            Prod::SeUri { uri, .. } => uris.insert(uri),
            _ => true,
        };
        if !new {
            return Err(schema_err("a terminal given twice"));
        }
    }
    Ok(())
}
