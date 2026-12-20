// src/strings/pending.rs
//
// A string built in pieces
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Strings whose bytes arrive in pieces.

use core::marker::PhantomData;
use core::mem::ManuallyDrop;

#[cfg(doc)]
use super::TableStats;
use super::arena::Slot;
use super::{GlobalTable, Held, Kind, StrId};
use crate::{Error, ErrorKind, Result};

/// A string being built in pieces (see [`GlobalTable::begin`]). Dropped
/// without [`finish`](PendingStr::finish), it leaves the table as it was: the reservation is given
/// back if it is the last allocation in its chunk, and is otherwise
/// counted in [`TableStats::free_bytes`].
///
/// ```
/// # use exi::strings::{GlobalStrings, GlobalConfig};
/// let g = GlobalStrings::new(GlobalConfig::new())?;
/// let before = g.values().stats();
/// let mut p = g.values().begin(16)?;
/// p.push_str("abandoned")?;
/// # let _ = &p;
/// drop(p);
/// let after = g.values().stats();
/// assert_eq!((after.strings, after.bytes), (before.strings, before.bytes));
/// assert_eq!(g.values().get("abandoned"), None);
/// # Ok::<(), exi::Error>(())
/// ```
pub struct PendingStr<'t, K: Kind> {
    pub(super) table: &'t GlobalTable<K>,
    pub(super) slot: Slot,
    pub(super) len: u32,
}

impl<'t, K: Kind> PendingStr<'t, K> {
    /// Appends `s`.
    ///
    /// # Errors
    ///
    /// `ErrorKind::Arg` when the string would exceed the `max_len`
    /// given to `begin`. Nothing is appended.
    ///
    /// ```
    /// # use exi::strings::{GlobalStrings, GlobalConfig};
    /// # use exi::ErrorKind;
    /// let g = GlobalStrings::new(GlobalConfig::new())?;
    /// let mut p = g.values().begin(4)?;
    /// p.push_str("abcd")?;                                   // exactly max_len
    /// assert_eq!(p.push_str("e").unwrap_err().kind(), ErrorKind::Arg);
    /// assert_eq!(p.len(), 4);
    /// let mut q = g.values().begin(3)?;
    /// assert_eq!(q.push_char('😀').unwrap_err().kind(), ErrorKind::Arg); // 4 bytes > 3
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn push_str(&mut self, s: &str) -> Result<()> {
        if self.len as u64 + s.len() as u64 > self.slot.cap as u64 - 1 {
            return Err(Error::new(
                ErrorKind::Arg,
                "pending string longer than its reservation",
            ));
        }
        self.table.inner().arena.write(self.slot, self.len, s.as_bytes());
        self.len += s.len() as u32;
        Ok(())
    }
    /// Appends one character.
    ///
    /// ```
    /// # use exi::strings::{GlobalConfig, GlobalStrings};
    /// let pool = GlobalStrings::new(GlobalConfig::new())?;
    /// let mut pending = pool.values().begin(4)?;
    /// pending.push_char('é')?;
    /// assert_eq!(pending.finish()?.as_str(), "é");
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn push_char(&mut self, c: char) -> Result<()> {
        let mut buf = [0u8; 4];
        self.push_str(c.encode_utf8(&mut buf))
    }
    /// Bytes appended so far.
    ///
    /// ```
    /// # use exi::strings::{GlobalConfig, GlobalStrings};
    /// let pool = GlobalStrings::new(GlobalConfig::new())?;
    /// let mut pending = pool.values().begin(4)?;
    /// pending.push_char('é')?;
    /// assert_eq!(pending.len(), 2);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn len(&self) -> u32 {
        self.len
    }
    /// Tests whether any bytes have been appended.
    ///
    /// ```
    /// # use exi::strings::{GlobalConfig, GlobalStrings};
    /// let pool = GlobalStrings::new(GlobalConfig::new())?;
    /// let mut pending = pool.values().begin(4)?;
    /// assert!(pending.is_empty());
    /// pending.push_str("hi")?;
    /// assert!(!pending.is_empty());
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    /// Ends the string. If the table already holds an equal string,
    /// that string gains a reference and this copy is abandoned;
    /// otherwise this copy is kept. Either way the unused part of the
    /// reservation is given back as in the type's documentation.
    ///
    /// # Errors
    ///
    /// `ErrorKind::Limit` when keeping the string would exceed
    /// `max_strings`, or no id is left. The copy is abandoned.
    ///
    /// ```
    /// # use exi::strings::{GlobalStrings, GlobalConfig};
    /// let g = GlobalStrings::new(GlobalConfig::new())?;
    /// let a = g.values().intern("same")?;
    /// let mut p = g.values().begin(16)?;
    /// p.push_str("same")?;
    /// let b = p.finish()?;
    /// assert_eq!(a.id(), b.id());
    /// assert_eq!(g.values().refs(a.id()), 2);
    /// assert_eq!(g.values().stats().bytes, 5);   // one copy kept
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn finish(self) -> Result<Held<'t, K>> {
        // The reservation ends here, not in `drop`.
        let PendingStr { table, slot, len, .. } = *ManuallyDrop::new(self);
        let id = table.inner().finish(slot, len)?;
        Ok(Held { table, id: StrId(id, PhantomData) })
    }
}

impl<K: Kind> core::fmt::Debug for PendingStr<'_, K> {
    /// Shows the bytes appended so far and the reservation.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PendingStr")
            .field("len", &self.len)
            .field("reserved", &self.slot.cap)
            .finish()
    }
}

impl<K: Kind> Drop for PendingStr<'_, K> {
    fn drop(&mut self) {
        self.table.inner().give_back(self.slot);
    }
}
