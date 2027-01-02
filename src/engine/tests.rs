// src/engine/tests.rs
//
// Tests of the grammar state
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use super::State;
use crate::grammar::GrammarSet;
use crate::grammar::{EventCode, Terminal};
use crate::strings::{GlobalConfig, GlobalStrings};
use crate::{Limits, NameId, Options, Preserve, Result};

#[test]
fn shared_fragment_tables_keep_learning_local() -> Result<()> {
    let set = GrammarSet::schemaless();
    let strings = GlobalStrings::new(GlobalConfig::new())?;
    let grammars = set.attach(&strings)?;
    let opts = Options::builder().fragment(true).build()?;
    let mut first = State::new(opts.clone(), &grammars, Limits::new());
    let second = State::new(opts, &grammars, Limits::new());
    assert!(alloc::sync::Arc::ptr_eq(&first.top_tables, &second.top_tables));

    let name = NameId { uri: 0, local: 0 };
    let code = first.table()?.code(Terminal::SeAny).unwrap();
    first.on_se(Terminal::SeAny, code.into(), name, None)?;
    let ee = first.table()?.code(Terminal::EE).unwrap();
    first.on_ee(ee.into())?;
    assert_eq!(
        first.table()?.code(Terminal::SE(name)),
        Some(EventCode::new(&[0]))
    );
    assert_eq!(second.table()?.code(Terminal::SE(name)), None);
    assert_eq!(second.table()?.code(Terminal::SeAny), Some(code));

    let opts = Options::builder()
        .fragment(true)
        .preserve(Preserve::COMMENTS)
        .build()?;
    let with_comments = State::new(opts, &grammars, Limits::new());
    assert!(with_comments.table()?.code(Terminal::CM).is_some());
    assert!(second.table()?.code(Terminal::CM).is_none());
    Ok(())
}
