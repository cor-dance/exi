// src/grammar/informed/fragment.rs
//
// Schema-informed fragment grammars
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! The elements of a schema-informed fragment (EXI §8.5.2) and the
//! element fragment grammar (EXI §8.5.3).
//!
//! FragmentContent lists every declared element name once, sorted by
//! local name then URI. When all declarations of a name have the same
//! type and nillability, the name uses that declaration's grammar.
//! Otherwise it uses the element fragment grammar, built here as one
//! more type with these states:
//!
//! | State | Productions, in code order |
//! |---|---|
//! | 0 | AT(A₀) … AT(Aₙ₋₁) → 0, AT(\*) → 0, SE(F₀) … SE(Fₘ₋₁) → 2, SE(\*) → 2, EE, CH → 2 |
//! | 1, 2 | SE(F₀) … SE(Fₘ₋₁) → 2, SE(\*) → 2, EE, CH → 2 |
//!
//! A are the declared attribute names, global and local, sorted the
//! same way. An attribute whose declarations differ in type has a
//! String value, as does CH. F is the FragmentContent list.
//!
//! EXI treats the grammar as the type of a nillable element whose type
//! has named sub-types: `xsi:type` may name any named type, and its
//! TypeEmpty keeps state 0's attributes. Without `strict` it gains the
//! same undeclared productions as other types (EXI §8.5.4.4).

use super::*;

/// Adds the element fragment grammar to the element declarations and
/// types when one name needs it. Returns the FragmentContent list and
/// the grammar's type, if added.
pub(super) fn fragment(
    elements: &mut Vec<ElemDef>,
    types: &mut Vec<TypeDef>,
    attributes: Vec<(OwnedName, NameId, SimpleTypeId)>,
) -> (Vec<ElementId>, Option<TypeId>) {
    let frag = TypeId(types.len() as u32);
    let mut all: Vec<ElementId> =
        (0..elements.len() as u32).map(ElementId).collect();
    all.sort_by(|x, y| {
        let (x, y) = (&elements[x.0 as usize], &elements[y.0 as usize]);
        local_first(&x.name).cmp(&local_first(&y.name))
    });
    let mut list: Vec<ElementId> = Vec::new();
    let mut relaxed = false;
    for e in all {
        let d = &elements[e.0 as usize];
        let Some(last) = list.last_mut() else {
            list.push(e);
            continue;
        };
        let p = &elements[last.0 as usize];
        if p.name != d.name {
            list.push(e);
        } else if p.ty != frag && (p.ty, p.nillable) != (d.ty, d.nillable) {
            let d = ElemDef { ty: frag, nillable: true, ..d.clone() };
            *last = ElementId(elements.len() as u32);
            elements.push(d);
            relaxed = true;
        }
    }
    if relaxed {
        let casts = (0..types.len() as u32)
            .map(TypeId)
            .filter(|t| types[t.0 as usize].name.is_some())
            .collect();
        types.push(element_fragment(elements, &list, attributes, casts));
    }
    (list, relaxed.then_some(frag))
}

/// The element fragment grammar's type.
fn element_fragment(
    elements: &[ElemDef],
    list: &[ElementId],
    mut attributes: Vec<(OwnedName, NameId, SimpleTypeId)>,
    casts: Vec<TypeId>,
) -> TypeDef {
    let prod = |term, next, ty, elem| IProd { term, next, ty, elem };
    attributes.sort_by(|x, y| {
        (local_first(&x.0), x.2.0).cmp(&(local_first(&y.0), y.2.0))
    });
    attributes.dedup_by(|x, y| x.0 == y.0 && x.2 == y.2);
    let mut start: Vec<IProd> = Vec::new();
    for (i, (name, id, ty)) in attributes.iter().enumerate() {
        if i > 0 && attributes[i - 1].0 == *name {
            // Declarations that differ: the value is a String.
            if let Some(p) = start.last_mut() {
                p.ty = None;
            }
            continue;
        }
        start.push(prod(Terminal::AT(*id), 0, Some(*ty), None));
    }
    start.push(prod(Terminal::AtAny, 0, None, None));
    let mut content: Vec<IProd> = list
        .iter()
        .map(|e| {
            let id = elements[e.0 as usize].id;
            prod(Terminal::SE(id), 2, None, Some(*e))
        })
        .collect();
    content.push(prod(Terminal::SeAny, 2, None, None));
    content.push(prod(Terminal::EE, 0, None, None));
    content.push(prod(Terminal::CH, 2, None, None));
    start.extend(content.iter().cloned());
    let (prods, ends) =
        TypeDef::flat(alloc::vec![start, content.clone(), content]);
    TypeDef {
        name: None,
        prods,
        ends,
        content: 1,
        castable: true,
        casts: casts.into(),
        base: None,
    }
}
