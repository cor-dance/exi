// src/strings/held.rs
//
// A counted reference to one string
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! The handle that keeps one string alive.

use super::{GlobalTable, Kind, StrId};

/// A reference to one string, released when dropped. Cloning adds
/// a reference.
///
/// The string's bytes cannot change while a `Held` exists, so
/// [`Held::as_str`] is valid for as long as the handle.
///
/// ```
/// # use exi::strings::{GlobalStrings, GlobalConfig};
/// let g = GlobalStrings::new(GlobalConfig::new())?;
/// let a = g.values().intern("temporary")?;
/// let a2 = a.clone();
/// assert_eq!(g.values().refs(a.id()), 2);
/// let id = a.id();
/// drop(a);
/// drop(a2);
/// assert_eq!(g.values().refs(id), 0);
/// assert_eq!(g.values().get("temporary"), None);  // freed
/// let b = g.values().intern("another")?;          // freed ids are reused first
/// assert_eq!(b.id().index(), id.index());
/// # Ok::<(), exi::Error>(())
/// ```
///
/// A `&str` cannot outlive its handle:
///
/// ```compile_fail
/// # use exi::strings::{GlobalStrings, GlobalConfig};
/// let g = GlobalStrings::new(GlobalConfig::new()).unwrap();
/// let h = g.values().intern("x").unwrap();
/// let s: &str = h.as_str();
/// drop(h);
/// println!("{s}");
/// ```
pub struct Held<'g, K: Kind> {
    pub(super) table: &'g GlobalTable<K>,
    pub(super) id: StrId<K>,
}

impl<'g, K: Kind> Held<'g, K> {
    /// Returns the ID held by this handle.
    ///
    /// ```
    /// # use exi::strings::{GlobalConfig, GlobalStrings};
    /// let pool = GlobalStrings::new(GlobalConfig::new())?;
    /// let entry = pool.values().intern("hello")?;
    /// let same = pool.values().intern("hello")?;
    /// assert_eq!(entry.id(), same.id());
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn id(&self) -> StrId<K> {
        self.id
    }
    /// Borrows the string for the lifetime of the handle borrow.
    ///
    /// ```
    /// # use exi::strings::{GlobalConfig, GlobalStrings};
    /// let pool = GlobalStrings::new(GlobalConfig::new())?;
    /// let entry = pool.values().intern("hello")?;
    /// assert_eq!(entry.as_str(), "hello");
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn as_str(&self) -> &str {
        self.table.resolve(self.id)
    }
    /// The string as a C string, NUL included (see
    /// `GlobalTable::resolve_cstr`).
    #[cfg(feature = "dom")]
    pub(crate) fn as_cptr(&self) -> *const u8 {
        self.table.resolve_cstr(self.id)
    }
    /// The table this handle belongs to, so a session can check that a
    /// handle comes from its own global tables.
    ///
    /// ```
    /// # use exi::strings::{GlobalConfig, GlobalStrings};
    /// let pool = GlobalStrings::new(GlobalConfig::new())?;
    /// let entry = pool.values().intern("hello")?;
    /// assert!(core::ptr::eq(entry.table(), pool.values()));
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn table(&self) -> &'g GlobalTable<K> {
        self.table
    }
    /// The id with this handle's reference, which the caller owns.
    #[cfg(feature = "exi2")]
    pub(crate) fn into_id(self) -> StrId<K> {
        let id = self.id;
        core::mem::forget(self);
        id
    }
}

impl<K: Kind> core::fmt::Debug for Held<'_, K> {
    /// Shows the id and the string.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Held")
            .field("id", &self.id.0)
            .field("str", &self.as_str())
            .finish()
    }
}

impl<K: Kind> Clone for Held<'_, K> {
    fn clone(&self) -> Self {
        self.table.retain(self.id);
        Held { table: self.table, id: self.id }
    }
}

impl<K: Kind> Drop for Held<'_, K> {
    fn drop(&mut self) {
        self.table.release(self.id);
    }
}
