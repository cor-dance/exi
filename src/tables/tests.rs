// src/tables/tests.rs
//
// Tests of the stream tables
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
use alloc::vec::Vec;

use super::*;
use crate::name::{XML_NS, XSD_NS, XSI_NS};
use crate::strings::{
    GlobalConfig, GlobalStrings, LocalId, PrefixId, ValueId,
};
use crate::{ErrorKind, Limits, NameId, Result};

impl SessionTables<'_> {
    fn prefix(&self, uri: u32, n: u32) -> Option<PrefixId> {
        let g = self.global_ref().prefixes();
        g.get(self.prefix_str(uri, n)?)
    }

    fn local(&self, uri: u32, n: u32) -> Option<LocalId> {
        self.local_at(false, uri, n)
    }

    fn find_value_str(&self, name: NameId, s: &str) -> ValueHit {
        match self.initial.global.values().get(s) {
            Some(id) => self.find_value(name, id),
            None => ValueHit::Miss,
        }
    }

    /// `None` for a number never assigned or permanently unassigned.
    fn local_value(&self, name: NameId, n: u32) -> Option<ValueId> {
        self.local_values(name)?.get(n)
    }

    /// The numbers of a name, adding its URI and local name when
    /// absent: what a writer does.
    fn add_name(&mut self, uri: &str, local: &str) -> Result<NameId> {
        let u = match self.find_uri_str(uri) {
            Some(u) => u,
            None => self.add_uri(uri)?,
        };
        match self.find_name(uri, local) {
            Some(id) => Ok(id),
            None => Ok(NameId { uri: u, local: self.add_local(u, local)? }),
        }
    }
}

#[test]
fn cached_names_survive_collisions() -> Result<()> {
    let global = GlobalStrings::new(GlobalConfig::device())?;
    let entries = InitialEntries::schemaless();
    let initial = entries.attach(&global)?;
    let mut tables = SessionTables::new(
        &initial,
        ValueRules::unbounded(),
        &Limits::device(),
    );
    let mut cache = NameCache::<2>::new();
    let names = ["a", "abcdefgh", "abcdefghi", "abcdefghj", "界", "qty"];
    for local in names {
        tables.add_local(0, local)?;
    }
    for _ in 0..2 {
        for (i, local) in names.iter().enumerate() {
            let id = NameId { uri: 0, local: i as u32 };
            for _ in 0..2 {
                let (got, g) = cache.find(&tables, None, 0, local).unwrap();
                assert_eq!(got, id);
                assert_eq!(global.locals().resolve(g.local), *local);
            }
            assert_eq!(cache.find(&tables, None, 1, local), None);
        }
    }
    Ok(())
}

#[test]
fn uri_partitions_are_created_only_when_extended() -> Result<()> {
    let global = GlobalStrings::new(GlobalConfig::device())?;
    let entries = InitialEntries::schemaless();
    let initial = entries.attach(&global)?;
    let mut tables = SessionTables::new(
        &initial,
        ValueRules::unbounded(),
        &Limits::device(),
    );
    let xml = tables.prefix(1, 0).unwrap();
    let lang = tables.local(1, 2).unwrap();
    assert_eq!(tables.find_prefix(1, xml), Some(0));
    assert_eq!(tables.find_local(1, lang), Some(2));

    let uri = tables.add_uri(XML_NS)?;
    assert!(tables.cur.per_uri.is_empty());
    assert_eq!(tables.prefix_count(uri), 0);
    assert_eq!(tables.local_count(uri), 0);
    assert_eq!(tables.find_local(uri, lang), None);
    assert_eq!(tables.add_local(uri, "lang")?, 0);
    assert_eq!(tables.add_local(1, "lang")?, 4);
    assert_eq!(tables.add_prefix(1, "xml")?, 1);
    assert_eq!(tables.find_local(1, lang), Some(4));
    assert_eq!(tables.find_prefix(1, xml), Some(1));
    assert_eq!(tables.local(1, 2), Some(lang));
    assert_eq!(tables.prefix(1, 0), Some(xml));

    tables.begin_self_contained();
    assert!(tables.cur.per_uri.is_empty());
    assert_eq!(tables.find_local(1, lang), Some(2));
    assert_eq!(tables.find_prefix(1, xml), Some(0));
    assert_eq!(tables.add_local(1, "inner")?, 4);
    tables.end_self_contained()?;
    assert_eq!(global.locals().get("inner"), None);
    assert_eq!(tables.find_local(1, lang), Some(4));
    assert_eq!(tables.find_local(uri, lang), Some(0));
    assert_eq!(tables.find_prefix(1, xml), Some(1));
    Ok(())
}

#[test]
fn max_length_counts_characters() -> Result<()> {
    let g = GlobalStrings::new(GlobalConfig::new())?;
    let init = InitialEntries::schemaless().attach(&g)?;
    let rules = ValueRules::unbounded().max_length(Some(3));
    let mut t = SessionTables::new(&init, rules, &Limits::new());
    let n = t.add_name("", "n")?;
    assert!(t.add_value(n, "ééé")?.is_some()); // 3 characters, 6 bytes
    assert!(t.add_value(n, "😀😀😀")?.is_some()); // 3 characters, 12 bytes
    assert!(t.add_value(n, "abcd")?.is_none()); // 4 characters
    Ok(())
}

#[test]
fn value_admission_limits() {
    let r = ValueRules::unbounded();
    assert!(!r.keeps("")); // the empty value: never
    assert!(r.keeps("a"));
    let r = r.max_length(Some(8));
    assert!(r.keeps("12345678")); // exactly the maximum
    assert!(!r.keeps("123456789"));
    let r = ValueRules::unbounded();
    assert!(!r.max_length(Some(0)).keeps("a")); // nothing kept
    assert!(!r.capacity(Some(0)).keeps("value")); // nothing kept
    assert!(r.capacity(Some(1)).keeps("value"));
}

#[test]
fn eviction_wraparound() -> Result<()> {
    let g = GlobalStrings::new(GlobalConfig::new())?;
    let init = InitialEntries::schemaless().attach(&g)?;
    let mut t = SessionTables::new(
        &init,
        ValueRules::unbounded().capacity(Some(3)),
        &Limits::new(),
    );
    let n = t.add_name("", "n")?;
    for i in 0..10 {
        t.add_value(n, &alloc::format!("v{i}"))?;
    }
    assert_eq!(t.global_value_count(), 3);
    let slots: Vec<_> = (0..3)
        .map(|i| g.values().resolve(t.global_value(i).unwrap()))
        .collect();
    assert_eq!(slots, ["v9", "v7", "v8"]);
    assert_eq!(t.local_value_count(n), 10);
    assert_eq!(t.local_value(n, 6).map(|id| g.values().resolve(id)), None); // removed
    assert_eq!(
        t.local_value(n, 7).map(|id| g.values().resolve(id)),
        Some("v7")
    );
    assert_eq!(
        t.local_value(n, 9).map(|id| g.values().resolve(id)),
        Some("v9")
    );
    assert_eq!(t.local_value(n, 10).map(|id| g.values().resolve(id)), None); // not yet assigned
    assert_eq!(t.find_value_str(n, "v8"), ValueHit::Local(8));
    Ok(())
}

#[test]
fn saved_partitions_count_toward_limits() -> Result<()> {
    let g = GlobalStrings::new(GlobalConfig::new())?;
    let init = InitialEntries::schemaless().attach(&g)?;
    let mut t = SessionTables::new(
        &init,
        ValueRules::unbounded(),
        &Limits::new().max_names(1),
    );
    t.add_uri("urn:a")?;
    t.begin_self_contained();
    assert_eq!(t.add_uri("urn:b").unwrap_err().kind(), ErrorKind::Limit);
    Ok(())
}

#[test]
fn self_contained_values_are_released() -> Result<()> {
    let g = GlobalStrings::new(GlobalConfig::new())?;
    let init = InitialEntries::schemaless().attach(&g)?;
    let mut t =
        SessionTables::new(&init, ValueRules::unbounded(), &Limits::new());
    assert_eq!(t.end_self_contained().unwrap_err().kind(), ErrorKind::State);
    t.begin_self_contained();
    let n = t.add_name("", "inner")?;
    t.add_value(n, "inner value")?;
    t.end_self_contained()?;
    assert_eq!(g.values().get("inner value"), None); // released
    assert_eq!((t.names_total, t.bytes_total), (0, 0));
    Ok(())
}

include!("../../tests/support/cases.rs");

fn value_window(
    capacity: Option<u32>,
    length: Option<u32>,
    text: &str,
    admitted: bool,
) {
    let global = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let init = InitialEntries::schemaless().attach(&global).unwrap();
    let rules = ValueRules::unbounded().capacity(capacity).max_length(length);
    let mut tables = SessionTables::new(&init, rules, &Limits::new());
    let name = tables.add_name("", "reading").unwrap();
    let other = tables.add_name("", "other").unwrap();
    let result = tables.add_value(name, text).unwrap();
    assert_eq!(result.is_some(), admitted);
    if let Some(id) = result {
        assert_eq!(tables.local_value(name, 0), Some(id));
        assert_eq!(tables.global_value(0), Some(id));
        assert_eq!(tables.find_value_str(name, text), ValueHit::Local(0));
        assert_eq!(tables.find_value_str(other, text), ValueHit::Global(0));
    } else {
        assert_eq!(tables.local_value_count(name), 0);
        assert_eq!(tables.global_value_count(), 0);
        assert!(global.values().get(text).is_none());
    }
    drop(tables);
    assert!(global.values().get(text).is_none());
}

macro_rules! admission {
    ($module:ident, $capacity:expr, $enabled:expr) => {
        mod $module {
            use super::*;
            cases!(value_window;
                empty($capacity, None, "", false),
                zero_max($capacity, Some(0), "a", false),
                scalar($capacity, Some(1), "😀", $enabled),
                two_scalars($capacity, Some(1), "é界", false),
                ascii_limit($capacity, Some(16), "0123456789abcdef", $enabled),
                unicode_limit($capacity, Some(16), "0123456789abcde😀", $enabled),
                above_limit($capacity, Some(16), "0123456789abcdef😀", false),
                no_length_cap($capacity, None, "0123456789abcdef😀", $enabled),
            );
        }
    };
}
admission!(disabled, Some(0), false);
admission!(single_slot, Some(1), true);
admission!(small_window, Some(4), true);
admission!(word_window, Some(64), true);
admission!(unbounded, None, true);

fn eviction(capacity: u32) {
    let global = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let init = InitialEntries::schemaless().attach(&global).unwrap();
    let rules = ValueRules::unbounded().capacity(Some(capacity));
    let mut tables = SessionTables::new(&init, rules, &Limits::new());
    let names = [
        tables.add_name("", "first").unwrap(),
        tables.add_name("", "second").unwrap(),
    ];
    let total = capacity * 3;
    for i in 0..total {
        tables
            .add_value(names[i as usize % 2], &alloc::format!("value{i}"))
            .unwrap();
    }
    assert_eq!(tables.global_value_count(), capacity);
    for i in 0..total {
        let value = alloc::format!("value{i}");
        let local = tables.local_value(names[i as usize % 2], i / 2);
        if i < total - capacity {
            assert!(local.is_none());
            assert!(global.values().get(&value).is_none());
        } else {
            let id = local.unwrap();
            assert_eq!(tables.global_value(i % capacity), Some(id));
            assert_eq!(global.values().resolve(id), value);
        }
    }
}
cases!(eviction; evict_one(1), evict_four(4), evict_word(64), evict_word_plus_one(65));

#[test]
fn predefined_wire_indexes() {
    let global = GlobalStrings::new(GlobalConfig::new()).unwrap();
    let init = InitialEntries::builtin_types().attach(&global).unwrap();
    let tables =
        SessionTables::new(&init, ValueRules::unbounded(), &Limits::new());
    for (i, uri) in ["", XML_NS, XSI_NS, XSD_NS].into_iter().enumerate() {
        assert_eq!(tables.uri_str(i as u32), Some(uri));
        assert_eq!(tables.find_uri_str(uri), Some(i as u32));
    }
    assert_eq!(tables.prefix_str(0, 0), Some(""));
    assert_eq!(tables.prefix_str(1, 0), Some("xml"));
    assert_eq!(tables.prefix_str(2, 0), Some("xsi"));
    for (i, name) in ["base", "id", "lang", "space"].into_iter().enumerate() {
        assert_eq!(tables.local_str(1, i as u32), Some(name));
    }
    assert_eq!(tables.local_str(2, 0), Some("nil"));
    assert_eq!(tables.local_str(2, 1), Some("type"));
    assert_eq!(tables.local_count(3), 46);
}

/// Tables that use an earlier stream's memory start as new ones do, and
/// hold no strings.
#[test]
fn spare_memory_starts_empty() -> Result<()> {
    let g = GlobalStrings::new(GlobalConfig::new())?;
    let init = InitialEntries::schemaless().attach(&g)?;
    let before = (g.values().stats(), g.locals().stats());
    let rules = ValueRules::unbounded().capacity(Some(3));
    // Few enough to keep the memory, and too many.
    for values in [5, 1000] {
        let limits = Limits::default();
        let mut t = SessionTables::new(&init, rules, &limits);
        let mut first = Vec::new();
        for round in 0..3 {
            let a = t.add_name("urn:a", "a")?;
            let b = t.add_name("urn:b", "b")?;
            assert_eq!(t.local_value_count(a), 0);
            assert_eq!(t.find_value_str(a, "0"), ValueHit::Miss);
            for i in 0..values {
                let name = if i % 2 == 0 { a } else { b };
                t.add_value(name, &alloc::format!("{i}"))?;
            }
            let last = alloc::format!("{}", values - 1);
            let seen = (a, b, t.find_value_str(a, &last), t.bytes_total);
            if round == 0 {
                first.push(seen);
            }
            assert_eq!(seen, first[0]);
            let spare = t.take_spare();
            assert_eq!(g.values().stats().strings, before.0.strings);
            assert_eq!(g.locals().stats().strings, before.1.strings);
            t = SessionTables::new(&init, rules, &limits);
            t.use_spare(spare);
        }
    }
    Ok(())
}

/// Finding or adding in one call does what the two calls do, and an
/// error changes nothing.
#[test]
fn find_or_add_is_find_then_add() -> Result<()> {
    let g = GlobalStrings::new(GlobalConfig::new())?;
    let init = InitialEntries::schemaless().attach(&g)?;
    let strings = g.values().stats().strings;
    let rules = ValueRules::unbounded().capacity(Some(3)).max_length(Some(4));
    let limits = Limits::default().max_string_table_bytes(20);
    let mut one = SessionTables::new(&init, rules, &limits);
    let mut two = SessionTables::new(&init, rules, &limits);
    let (a, b) = (one.add_name("", "a")?, one.add_name("", "b")?);
    two.add_name("", "a")?;
    two.add_name("", "b")?;
    let texts = ["x", "x", "", "long one", "y", "z", "w", "x", "y", "w"];
    for (i, s) in texts.iter().cycle().take(40).enumerate() {
        let name = if i % 3 == 0 { b } else { a };
        let hit = two.find_value_str(name, s);
        if hit == ValueHit::Miss {
            two.add_value(name, s)?;
        }
        assert_eq!(one.find_or_add_value(name, s)?, hit, "{i} {s:?}");
        assert_eq!(one.bytes_total, two.bytes_total);
    }
    drop(two);
    let bad = NameId { uri: 9, local: 0 };
    assert_eq!(
        one.find_or_add_value(bad, "x").unwrap_err().kind(),
        ErrorKind::Arg
    );
    drop(one);
    assert_eq!(g.values().stats().strings, strings);

    let limits = Limits::default().max_string_table_bytes(4);
    let mut t = SessionTables::new(&init, ValueRules::unbounded(), &limits);
    let a = t.add_name("", "a")?;
    assert_eq!(t.find_or_add_value(a, "abc")?, ValueHit::Miss);
    let full = t.find_or_add_value(a, "d").unwrap_err();
    assert_eq!(full.kind(), ErrorKind::Limit);
    assert_eq!(t.find_or_add_value(a, "abc")?, ValueHit::Local(0));
    assert_eq!(g.values().stats().strings, strings + 1);
    Ok(())
}

/// A local name is found or added with one call, and the URI found last
/// is still the right one when another partition set takes over.
#[test]
fn names_are_found_or_added() -> Result<()> {
    let g = GlobalStrings::new(GlobalConfig::new())?;
    let init = InitialEntries::schemaless().attach(&g)?;
    let limits = Limits::default();
    let mut t = SessionTables::new(&init, ValueRules::unbounded(), &limits);
    let a = t.add_uri("urn:a")?;
    let b = t.add_uri("urn:b")?;
    for uri in [a, b, a] {
        assert_eq!(t.find_or_add_local(uri, "x")?, 0);
        assert_eq!(t.local_count(uri), 1);
    }
    assert_eq!(t.find_uri_str("urn:b"), Some(b));
    assert_eq!(t.find_uri_str("urn:a"), Some(a));
    t.begin_self_contained();
    assert_eq!(t.find_uri_str("urn:a"), None);
    assert_eq!(t.add_uri("urn:b")?, a);
    assert_eq!(t.find_uri_str("urn:b"), Some(a));
    t.end_self_contained()?;
    assert_eq!(t.find_uri_str("urn:b"), Some(b));
    assert_eq!(t.find_uri_str("urn:a"), Some(a));
    assert_eq!(t.add_uri("urn:a")?, b + 1);
    assert_eq!(t.find_uri_str("urn:a"), Some(b + 1));
    Ok(())
}
