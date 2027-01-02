// src/strings/table.rs
//
// One global table
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! One table: the public face of [`Inner`].

use core::cell::{Cell, UnsafeCell};
use core::marker::PhantomData;

use super::inner::Inner;
use super::{GlobalConfig, Held, Kind, PendingStr, StrId, TableStats};
use crate::Result;

/// One global table of strings of kind `K` (see the module
/// documentation).
///
/// `Debug` shows [`TableStats`], not the strings.
///
/// ```
/// use exi::strings::{GlobalConfig, GlobalStrings};
/// let pool = GlobalStrings::new(GlobalConfig::new())?;
/// let a = pool.values().intern("hello")?;
/// let b = pool.values().intern("hello")?;
/// assert_eq!(a.id(), b.id());
/// assert_eq!(pool.values().refs(a.id()), 2);
/// # Ok::<(), exi::Error>(())
/// ```
pub struct GlobalTable<K: Kind> {
    inner: UnsafeCell<Inner>,
    _kind: PhantomData<K>,
    _not_sync: PhantomData<Cell<()>>,
}

// SAFETY: every byte and pointer the table holds is owned by it;
// nothing is shared with another table or thread. `Sync` stays off (the
// Cell marker): one thread at a time.
unsafe impl<K: Kind> Send for GlobalTable<K> {}

impl<K: Kind> core::fmt::Debug for GlobalTable<K> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("GlobalTable").field("stats", &self.stats()).finish()
    }
}

impl<K: Kind> GlobalTable<K> {
    /// The id of `s`, if the table holds it. Adds no reference (see
    /// "References").
    ///
    /// ```
    /// # use exi::strings::{GlobalStrings, GlobalConfig};
    /// let g = GlobalStrings::new(GlobalConfig::new())?;
    /// assert_eq!(g.values().get("absent"), None);
    /// let h = g.values().intern("present")?;
    /// assert_eq!(g.values().get("present"), Some(h.id()));
    /// assert_eq!(g.values().refs(h.id()), 1);  // get added nothing
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn get(&self, s: &str) -> Option<StrId<K>> {
        self.find_id(s).ok()
    }

    /// The string `s`, added if absent, with one more reference held by
    /// the returned handle. The empty string is a string like any
    /// other: it is stored as a single NUL.
    ///
    /// # Errors
    ///
    /// `ErrorKind::Limit` when adding `s` would exceed `max_strings` or
    /// `max_bytes`, or no id is left. A string already present never
    /// fails: it only gains a reference.
    ///
    /// ```
    /// # use exi::strings::{GlobalStrings, GlobalConfig};
    /// let g = GlobalStrings::new(GlobalConfig::new())?;
    /// let a = g.values().intern("juliet@example.com")?;
    /// let b = g.values().intern("juliet@example.com")?;
    /// assert_eq!(a.id(), b.id());                // stored once
    /// assert_eq!(g.values().refs(a.id()), 2);
    /// assert_eq!(a.as_str(), "juliet@example.com");
    /// let empty = g.uris().intern("")?;          // "no namespace" is a real entry
    /// assert_eq!(empty.as_str(), "");
    /// assert_eq!(g.uris().stats().bytes, 1);     // the NUL only
    /// # Ok::<(), exi::Error>(())
    /// ```
    ///
    /// Each kind is its own table:
    ///
    /// ```
    /// # use exi::strings::{GlobalStrings, GlobalConfig};
    /// let g = GlobalStrings::new(GlobalConfig::new())?;
    /// let _id = g.locals().intern("id")?;
    /// assert_eq!(g.values().get("id"), None);
    /// # Ok::<(), exi::Error>(())
    /// ```
    ///
    /// A value id cannot be used with the URI table:
    ///
    /// ```compile_fail
    /// # use exi::strings::{GlobalStrings, GlobalConfig};
    /// let g = GlobalStrings::new(GlobalConfig::new()).unwrap();
    /// let v = g.values().intern("x").unwrap();
    /// g.uris().refs(v.id());
    /// ```
    ///
    /// The limit on live strings: at the limit a new string fails and
    /// an existing one succeeds; freeing one makes room again.
    ///
    /// ```
    /// # use exi::strings::{GlobalStrings, GlobalConfig};
    /// # use exi::ErrorKind;
    /// let g = GlobalStrings::new(GlobalConfig::new().max_strings(2))?;
    /// let a = g.values().intern("a")?;
    /// let _b = g.values().intern("b")?;
    /// assert_eq!(g.values().intern("c").unwrap_err().kind(), ErrorKind::Limit);
    /// assert_eq!(g.values().stats().strings, 2);  // nothing changed
    /// let _a2 = g.values().intern("a")?;          // already present: succeeds
    /// drop(a);
    /// drop(_a2);                                  // "a" freed
    /// let _c = g.values().intern("c")?;
    /// # Ok::<(), exi::Error>(())
    /// ```
    ///
    /// The limit on live bytes counts `len + 1` per string and allows
    /// exactly the limit:
    ///
    /// ```
    /// # use exi::strings::{GlobalStrings, GlobalConfig};
    /// # use exi::ErrorKind;
    /// let g = GlobalStrings::new(GlobalConfig::new().max_bytes(10))?;
    /// let _a = g.values().intern("abcd")?;        // 5 bytes
    /// let _b = g.values().intern("efgh")?;        // 10 bytes: exactly the limit
    /// assert_eq!(g.values().intern("").unwrap_err().kind(), ErrorKind::Limit); // 11
    /// assert_eq!(g.values().stats().bytes, 10);
    /// # Ok::<(), exi::Error>(())
    /// ```
    ///
    /// A string that fills a chunk exactly (with its NUL), and one
    /// larger than a chunk, which gets a chunk of its own:
    ///
    /// ```
    /// # use exi::strings::{GlobalStrings, GlobalConfig};
    /// let g = GlobalStrings::new(GlobalConfig::new().chunk_bytes(64))?;
    /// let exact = "x".repeat(63);
    /// let big = "y".repeat(1000);
    /// let a = g.values().intern(&exact)?;
    /// let b = g.values().intern(&big)?;
    /// let c = g.values().intern("after")?;
    /// assert_eq!((a.as_str(), b.as_str(), c.as_str()), (exact.as_str(), big.as_str(), "after"));
    /// assert_eq!(g.values().stats().chunks, 3);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn intern(&self, s: &str) -> Result<Held<'_, K>> {
        self.intern_id(s).map(|id| Held { table: self, id })
    }

    /// Starts a string whose bytes arrive in pieces, such as a literal
    /// decoded across input refills. Reserves `max_len + 1` contiguous
    /// bytes at once, so several pending strings, from different
    /// sessions on one thread, can be built at the same time.
    ///
    /// `max_len` is an upper bound in bytes. A decoder that knows a
    /// literal has `n` characters passes `4 × n`, the most UTF-8 bytes
    /// `n` characters can take.
    ///
    /// # Errors
    ///
    /// `ErrorKind::Limit` when `max_len + 1` more live bytes would
    /// exceed `max_bytes`, or `max_len` exceeds `u32::MAX − 1`. The
    /// reservation is counted as live bytes until
    /// [`PendingStr::finish`] or drop.
    ///
    /// ```
    /// # use exi::strings::{GlobalStrings, GlobalConfig};
    /// let g = GlobalStrings::new(GlobalConfig::new())?;
    /// let mut p = g.values().begin(32)?;
    /// let mut q = g.values().begin(32)?;            // two at once
    /// p.push_str("juliet@")?;
    /// q.push_str("romeo@")?;
    /// p.push_str("example.com")?;
    /// q.push_char('x')?;
    /// assert_eq!(p.finish()?.as_str(), "juliet@example.com");
    /// assert_eq!(q.finish()?.as_str(), "romeo@x");
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn begin(&self, max_len: u32) -> Result<PendingStr<'_, K>> {
        let slot = self.inner().reserve(max_len)?;
        Ok(PendingStr { table: self, slot, len: 0 })
    }

    /// The number of references `id` has: 0 for a freed id or one never
    /// made.
    ///
    /// ```
    /// # use exi::strings::{GlobalConfig, GlobalStrings};
    /// let pool = GlobalStrings::new(GlobalConfig::new())?;
    /// let entry = pool.values().intern("hello")?;
    /// let id = entry.id();
    /// let other = pool.values().intern("hello")?;
    /// assert_eq!(pool.values().refs(id), 2);
    /// drop(other);
    /// assert_eq!(pool.values().refs(id), 1);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn refs(&self, id: StrId<K>) -> u32 {
        self.inner_ref().refs(id.0)
    }

    /// Counts describing this table.
    ///
    /// When the last string in a chunk is freed, the chunk is released:
    ///
    /// ```
    /// # use exi::strings::{GlobalStrings, GlobalConfig};
    /// let g = GlobalStrings::new(GlobalConfig::new().chunk_bytes(64))?;
    /// let first = g.values().intern(&"a".repeat(63))?;      // fills chunk 1
    /// let second = g.values().intern("b")?;                 // chunk 2
    /// assert_eq!(g.values().stats().chunks, 2);
    /// drop(first);
    /// assert_eq!(g.values().stats().chunks, 1);             // chunk 1 released
    /// assert_eq!(g.values().stats().free_bytes, 62);        // chunk 2's unused tail
    /// drop(second);
    /// let s = g.values().stats();                           // the current chunk is kept, reset
    /// assert_eq!((s.strings, s.bytes, s.free_bytes, s.chunks), (0, 0, 64, 1));
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn stats(&self) -> TableStats {
        self.inner_ref().stats()
    }

    pub(super) fn with_config(cfg: GlobalConfig) -> Self {
        GlobalTable {
            inner: UnsafeCell::new(Inner::new(cfg)),
            _kind: PhantomData,
            _not_sync: PhantomData,
        }
    }

    /// For methods that change the table.
    #[allow(clippy::mut_from_ref)]
    pub(super) fn inner(&self) -> &mut Inner {
        // SAFETY: the table is not Sync, and no method keeps this
        // reference across a call that obtains it again; `&str`s point
        // into chunk memory, not into `Inner`.
        unsafe { &mut *self.inner.get() }
    }

    /// For methods that only read: no `&mut Inner` is made, so none can
    /// overlap a shared one.
    fn inner_ref(&self) -> &Inner {
        // SAFETY: as for `inner`; this reference also ends before any
        // call that obtains `inner` again.
        unsafe { &*self.inner.get() }
    }

    /// Adds a reference to a live id. Crate-internal: sessions and
    /// `Initial` hold ids.
    pub(crate) fn retain(&self, id: StrId<K>) {
        self.inner().retain(id.0)
    }

    /// Drops a reference; at zero the string is freed.
    pub(crate) fn release(&self, id: StrId<K>) {
        self.inner().release(id.0)
    }

    /// Drops references for a batch of ids in one pass.
    pub(crate) fn release_all(&self, ids: impl IntoIterator<Item = StrId<K>>) {
        self.inner().release_all(ids.into_iter().map(|id| id.0));
    }

    /// The string of a live id. The caller must hold a reference for as
    /// long as it uses the result.
    pub(crate) fn resolve(&self, id: StrId<K>) -> &str {
        // SAFETY: interned bytes always come from a &str or from
        // push_str/push_char.
        unsafe { core::str::from_utf8_unchecked(self.inner_ref().bytes(id.0)) }
    }

    /// The string of a live id as a C string: its bytes followed by the
    /// NUL every entry has. A pointer taken from [`resolve`](Self::resolve)
    /// covers the bytes only, so reading its NUL is outside it. The
    /// caller must hold a reference for as long as it uses the result.
    #[cfg(feature = "dom")]
    pub(crate) fn resolve_cstr(&self, id: StrId<K>) -> *const u8 {
        self.inner_ref().cptr(id.0)
    }

    /// The id of `s`, or its hash for
    /// [`intern_found`](Self::intern_found).
    pub(crate) fn find_id(
        &self,
        s: &str,
    ) -> core::result::Result<StrId<K>, u32> {
        let inner = self.inner_ref();
        let hash = inner.hash.of(s.as_bytes());
        let id = inner.find(s.as_bytes(), hash).ok_or(hash)?;
        Ok(StrId(id, PhantomData))
    }

    /// [`intern_id`](Self::intern_id) after [`find_id`](Self::find_id)
    /// returned `found` for `s`, without searching again.
    pub(crate) fn intern_found(
        &self,
        s: &str,
        found: core::result::Result<StrId<K>, u32>,
    ) -> Result<StrId<K>> {
        match found {
            Ok(id) => {
                self.retain(id);
                Ok(id)
            }
            Err(hash) => {
                let id = self.inner().add_new(s, hash)?;
                Ok(StrId(id, PhantomData))
            }
        }
    }

    /// Interns `s` and returns the id with one reference that the
    /// caller owns (no handle).
    pub(crate) fn intern_id(&self, s: &str) -> Result<StrId<K>> {
        self.inner().intern(s).map(|id| StrId(id, PhantomData))
    }
}
