// src/strings/global.rs
//
// The four global tables
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

#[cfg(doc)]
use super::TableStats;
use super::{GlobalConfig, GlobalTable, Local, Prefix, Uri, Value};
use crate::Result;

/// The four global tables. Sessions borrow one; sessions that
/// should not share memory or timing with each other, such as different
/// tenants, use separate ones.
///
/// `Send`, not `Sync`: one thread at a time.
///
/// ```compile_fail
/// # use exi::strings::{GlobalStrings, GlobalConfig};
/// let g = GlobalStrings::new(GlobalConfig::new()).unwrap();
/// std::thread::scope(|s| { s.spawn(|| g.values().get("x")); });
/// ```
pub struct GlobalStrings {
    pub(super) uris: GlobalTable<Uri>,
    pub(super) prefixes: GlobalTable<Prefix>,
    pub(super) locals: GlobalTable<Local>,
    pub(super) values: GlobalTable<Value>,
}

impl core::fmt::Debug for GlobalStrings {
    /// Shows the four tables' [`TableStats`].
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("GlobalStrings")
            .field("uris", &self.uris.stats())
            .field("prefixes", &self.prefixes.stats())
            .field("locals", &self.locals.stats())
            .field("values", &self.values.stats())
            .finish()
    }
}

impl GlobalStrings {
    /// Four empty tables, each with `cfg`.
    ///
    /// # Errors
    ///
    /// `ErrorKind::Arg` when `hash_bits` is not 16 or 32, or
    /// `chunk_bytes` is not a power of two from 64 to 2^30.
    ///
    /// ```
    /// use exi::strings::{GlobalStrings, GlobalConfig};
    /// use exi::ErrorKind;
    /// assert!(GlobalStrings::new(GlobalConfig::new().chunk_bytes(64)).is_ok());
    /// assert!(GlobalStrings::new(GlobalConfig::new().chunk_bytes(1 << 30)).is_ok());
    /// assert!(GlobalStrings::new(GlobalConfig::new().hash_bits(32)).is_ok());
    /// let bad = |c| GlobalStrings::new(c).err().map(|e: exi::Error| e.kind());
    /// assert_eq!(bad(GlobalConfig::new().chunk_bytes(32)), Some(ErrorKind::Arg));
    /// assert_eq!(bad(GlobalConfig::new().chunk_bytes(100)), Some(ErrorKind::Arg));
    /// assert_eq!(bad(GlobalConfig::new().chunk_bytes(1 << 31)), Some(ErrorKind::Arg));
    /// assert_eq!(bad(GlobalConfig::new().hash_bits(8)), Some(ErrorKind::Arg));
    /// ```
    pub fn new(cfg: GlobalConfig) -> Result<Self> {
        cfg.check()?;
        Ok(GlobalStrings {
            uris: GlobalTable::with_config(cfg),
            prefixes: GlobalTable::with_config(cfg),
            locals: GlobalTable::with_config(cfg),
            values: GlobalTable::with_config(cfg),
        })
    }
    /// Returns the table for namespace URIs.
    ///
    /// ```
    /// # use exi::strings::{GlobalConfig, GlobalStrings};
    /// let pool = GlobalStrings::new(GlobalConfig::new())?;
    /// let entry = pool.uris().intern("urn:example")?;
    /// assert_eq!(entry.as_str(), "urn:example");
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn uris(&self) -> &GlobalTable<Uri> {
        &self.uris
    }
    /// Returns the table for prefixes.
    ///
    /// ```
    /// # use exi::strings::{GlobalConfig, GlobalStrings};
    /// let pool = GlobalStrings::new(GlobalConfig::new())?;
    /// let entry = pool.prefixes().intern("n")?;
    /// assert_eq!(entry.as_str(), "n");
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn prefixes(&self) -> &GlobalTable<Prefix> {
        &self.prefixes
    }
    /// Returns the table for local names.
    ///
    /// ```
    /// # use exi::strings::{GlobalConfig, GlobalStrings};
    /// let pool = GlobalStrings::new(GlobalConfig::new())?;
    /// let entry = pool.locals().intern("note")?;
    /// assert_eq!(entry.as_str(), "note");
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn locals(&self) -> &GlobalTable<Local> {
        &self.locals
    }
    /// Returns the table for string values.
    ///
    /// ```
    /// # use exi::strings::{GlobalConfig, GlobalStrings};
    /// let pool = GlobalStrings::new(GlobalConfig::new())?;
    /// let entry = pool.values().intern("hello")?;
    /// assert_eq!(entry.as_str(), "hello");
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn values(&self) -> &GlobalTable<Value> {
        &self.values
    }
}
