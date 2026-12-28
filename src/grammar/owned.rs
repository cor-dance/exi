// src/grammar/owned.rs
//
// Grammars that own what they borrow
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! A grammar set, a string pool and the attachment of one to the other,
//! as one value.

use alloc::boxed::Box;
use alloc::sync::Arc;
use core::ptr::NonNull;

use super::{GrammarSet, Grammars};
use crate::Result;
use crate::strings::GlobalStrings;

/// [`Grammars`] together with the grammar set and string pool they
/// borrow, to keep in a struct or return from a function.
///
/// The set can be shared: threads that each have their own pool attach
/// the same compiled grammars.
///
/// ```
/// use exi::{Coding, EventSink, Options, Writer, WriterConfig};
/// use exi::grammar::{GrammarSet, OwnedGrammars};
/// use exi::strings::{GlobalConfig, GlobalStrings};
/// use std::sync::Arc;
///
/// struct Encoder {
///     grammars: OwnedGrammars,
/// }
///
/// impl Encoder {
///     fn new(set: Arc<GrammarSet>) -> exi::Result<Encoder> {
///         let pool = GlobalStrings::new(GlobalConfig::new())?;
///         Ok(Encoder { grammars: OwnedGrammars::new(set, pool)? })
///     }
///     fn encode(&self, text: &str) -> exi::Result<Vec<u8>> {
///         let opts = Options::builder().coding(Coding::ByteAligned).build()?;
///         let cfg = WriterConfig::new(opts, self.grammars.get());
///         let mut w = Writer::new(Vec::new(), cfg)?;
///         w.start_element("a")?;
///         w.text(text)?;
///         w.end_element()?;
///         w.end_document()?;
///         Ok(w.into_sink())
///     }
/// }
///
/// let set = Arc::new(GrammarSet::schemaless());
/// let here = Encoder::new(set.clone())?;
/// let there = std::thread::spawn(move || Encoder::new(set)?.encode("x"));
/// assert_eq!(there.join().unwrap()?, here.encode("x")?);
/// # Ok::<(), exi::Error>(())
/// ```
///
/// What reads with the grammars cannot outlive them:
///
/// ```compile_fail
/// # use exi::{Reader, ReaderConfig};
/// # use exi::grammar::{GrammarSet, OwnedGrammars};
/// # use exi::strings::{GlobalConfig, GlobalStrings};
/// let pool = GlobalStrings::new(GlobalConfig::new()).unwrap();
/// let own = OwnedGrammars::new(GrammarSet::schemaless(), pool).unwrap();
/// let reader: Reader = Reader::new(ReaderConfig::new(own.get())).unwrap();
/// drop(own);
/// drop(reader);
/// ```
pub struct OwnedGrammars {
    // Freed in this order.
    attached: Attached,
    _strings: Pool,
}

// SAFETY: it owns everything it points to, and nothing borrowed from it
// is alive when it moves. The set is `Send + Sync`, so its `Arc` may
// move too, and the pool is `Send`.
unsafe impl Send for OwnedGrammars {}

/// An owned string pool. A raw pointer, since a reference or a `Box`
/// would claim memory that the grammars attached to it also refer to.
struct Pool(NonNull<GlobalStrings>);

impl Pool {
    fn new(strings: GlobalStrings) -> Pool {
        Pool(NonNull::from(Box::leak(Box::new(strings))))
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        // SAFETY: made in `new` and freed once.
        unsafe { drop(Box::from_raw(self.0.as_ptr())) }
    }
}

/// A grammar set and its attachment to a [`Pool`], which has to outlive
/// it.
struct Attached {
    // Raw pointers for the reason `Pool` gives.
    grammars: NonNull<Grammars<'static>>,
    set: NonNull<GrammarSet>,
}

impl Attached {
    /// # Safety
    ///
    /// The result has to be dropped before `strings`.
    unsafe fn new(set: Arc<GrammarSet>, strings: &Pool) -> Result<Attached> {
        let set = Arc::into_raw(set);
        // SAFETY: the set is freed in `drop`, after `grammars`, and the
        // caller keeps the pool. Both change only through shared
        // references.
        unsafe {
            match (*set).attach(&*strings.0.as_ptr()) {
                Ok(g) => Ok(Attached {
                    grammars: NonNull::from(Box::leak(Box::new(g))),
                    set: NonNull::new_unchecked(set.cast_mut()),
                }),
                Err(e) => {
                    drop(Arc::from_raw(set));
                    Err(e)
                }
            }
        }
    }
}

impl Drop for Attached {
    fn drop(&mut self) {
        // SAFETY: made in `new` and freed once, the borrower first.
        unsafe {
            drop(Box::from_raw(self.grammars.as_ptr()));
            drop(Arc::from_raw(self.set.as_ptr().cast_const()));
        }
    }
}

/// The grammars of an EXI 2 stream by number, attached to one pool so
/// that values can pass between them. Number 0 has no schema.
#[cfg(feature = "exi2")]
pub(crate) struct GrammarList {
    // Freed in this order.
    entries: alloc::vec::Vec<Option<Attached>>,
    strings: Pool,
}

#[cfg(feature = "exi2")]
impl GrammarList {
    pub fn new(strings: GlobalStrings) -> Result<GrammarList> {
        let mut list = GrammarList {
            entries: alloc::vec::Vec::new(),
            strings: Pool::new(strings),
        };
        list.push(Some(Arc::new(GrammarSet::schemaless())))?;
        Ok(list)
    }

    /// Adds a grammar, or `None` for one that is not known, and returns
    /// its number.
    pub fn push(&mut self, set: Option<Arc<GrammarSet>>) -> Result<u32> {
        // SAFETY: `entries` is dropped before `strings`.
        let entry = set
            .map(|s| unsafe { Attached::new(s, &self.strings) })
            .transpose()?;
        self.entries.push(entry);
        Ok(self.entries.len() as u32 - 1)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Every grammar in order.
    ///
    /// # Safety
    ///
    /// The references are valid until the list is dropped, not for
    /// `'static`.
    pub unsafe fn all(
        &self,
    ) -> impl Iterator<Item = Option<&'static Grammars<'static>>> + '_ {
        // SAFETY: entries are boxed and never removed; the caller keeps
        // the list.
        self.entries
            .iter()
            .map(|e| e.as_ref().map(|a| unsafe { a.grammars.as_ref() }))
    }
}

const _: () = {
    const fn shared<T: Send + Sync>() {}
    const fn moved<T: Send>() {}
    shared::<GrammarSet>();
    moved::<GlobalStrings>();
};

impl OwnedGrammars {
    /// Attaches `set` to `strings` and keeps both.
    ///
    /// # Errors
    ///
    /// Those of [`GrammarSet::attach`].
    ///
    /// ```
    /// use exi::grammar::{GrammarSet, OwnedGrammars};
    /// use exi::strings::{GlobalConfig, GlobalStrings};
    /// let pool = GlobalStrings::new(GlobalConfig::new())?;
    /// let own = OwnedGrammars::new(GrammarSet::schemaless(), pool)?;
    /// assert!(!own.get().set().is_schema_informed());
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn new(
        set: impl Into<Arc<GrammarSet>>,
        strings: GlobalStrings,
    ) -> Result<OwnedGrammars> {
        let strings = Pool::new(strings);
        // SAFETY: `attached` is dropped before `_strings`.
        let attached = unsafe { Attached::new(set.into(), &strings)? };
        Ok(OwnedGrammars { attached, _strings: strings })
    }

    /// The grammars, for readers and writers. [`Grammars::strings`]
    /// gives the pool, for documents.
    ///
    /// ```
    /// use exi::grammar::{GrammarSet, OwnedGrammars};
    /// use exi::strings::{GlobalConfig, GlobalStrings};
    /// let pool = GlobalStrings::new(GlobalConfig::new())?;
    /// let own = OwnedGrammars::new(GrammarSet::schemaless(), pool)?;
    /// let name = own.get().strings().values().intern("kept")?;
    /// assert_eq!(name.as_str(), "kept");
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn get(&self) -> &Grammars<'_> {
        // SAFETY: valid until `self` is dropped, and the result borrows
        // `self`.
        unsafe { self.attached.grammars.as_ref() }
    }
}

impl core::fmt::Debug for OwnedGrammars {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("OwnedGrammars").field("set", self.get().set()).finish()
    }
}
