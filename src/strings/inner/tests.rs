// src/strings/inner/tests.rs
//
// Tests of the entries and index
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use super::*;
use crate::strings::GlobalStrings;

#[test]
fn identical_hashes_survive_batch_removal() -> crate::Result<()> {
    let mut table = Inner::new(GlobalConfig::new().hash_bits(32));
    // Force the same full hash and length for three different
    // strings.
    for byte in b"abc" {
        table.add(&[*byte], 42)?;
    }
    let find = |s| table.find(s, 42).unwrap();
    let (a, b, c) = (find(b"a"), find(b"b"), find(b"c"));
    table.release_all([b, a]);
    assert_eq!(table.find(b"b", 42), None);
    assert_eq!(table.find(b"c", 42), Some(c));
    assert_eq!(table.stats().longest_list, 1);
    Ok(())
}

#[test]
fn colliding_strings_stay_distinct() -> crate::Result<()> {
    let g = GlobalStrings::new(GlobalConfig::new())?; // 16-bit keys
    let mut seen = alloc::collections::BTreeMap::new();
    let (x, y) = (0..)
        .map(|i| alloc::format!("s{i}"))
        .find_map(|s| {
            let key = key16(g.values().inner().hash.of(s.as_bytes()));
            seen.insert(key, s.clone()).map(|o| (o, s))
        })
        .unwrap();
    let (hx, hy) = (g.values().intern(&x)?, g.values().intern(&y)?);
    assert_ne!(hx.id(), hy.id());
    assert_eq!(
        (g.values().get(&x), g.values().get(&y)),
        (Some(hx.id()), Some(hy.id()))
    );
    assert_eq!(g.values().stats().longest_list, 2);
    drop(hx);
    assert_eq!(g.values().get(&x), None);
    assert_eq!(g.values().get(&y), Some(hy.id()));
    let hx = g.values().intern(&x)?;
    drop(hx);
    assert_eq!(g.values().get(&y), Some(hy.id()));
    assert_eq!(g.values().stats().longest_list, 1);
    drop(hy);
    assert_eq!(g.values().stats().longest_list, 0);
    Ok(())
}

/// Strings chosen to share a key of the unkeyed hash, or of one table,
/// are ordinary strings to any other table.
#[cfg(feature = "std")]
#[cfg_attr(miri, ignore = "searches a million strings")]
#[test]
fn chosen_strings_do_not_collide() -> crate::Result<()> {
    use crate::strings::hash::hash32;
    let other = Inner::new(GlobalConfig::new());
    let unkeyed = |s: &str| key16(hash32(s.as_bytes()));
    let theirs = |s: &str| key16(other.hash.of(s.as_bytes()));
    for key in [&unkeyed as &dyn Fn(&str) -> u16, &theirs] {
        let g = GlobalStrings::new(GlobalConfig::new())?;
        // Few of the 65,536 keys: enough strings without a long search.
        let chosen = (0..)
            .map(|i| alloc::format!("s{i}"))
            .filter(|s| key(s) < 64)
            .take(1000);
        let _held = chosen
            .map(|s| g.locals().intern(&s))
            .collect::<crate::Result<alloc::vec::Vec<_>>>()?;
        // About 16 under the hash they were chosen for.
        assert!(g.locals().stats().longest_list < 6);
    }
    Ok(())
}
