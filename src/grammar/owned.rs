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
    // Raw pointers, since a reference or a `Box` here would claim
    // memory that `grammars` also refers to. Freed in this order.
    grammars: NonNull<Grammars<'static>>,
    set: NonNull<GrammarSet>,
    strings: NonNull<GlobalStrings>,
}

// SAFETY: it owns everything it points to, and nothing borrowed from it
// is alive when it moves. The set is `Send + Sync`, so its `Arc` may
// move too, and the pool is `Send`.
unsafe impl Send for OwnedGrammars {}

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
        let set = Arc::into_raw(set.into());
        let strings = Box::into_raw(Box::new(strings));
        // SAFETY: both pointers are valid until freed, which is below
        // or in `drop`, after `grammars` is gone. Nothing changes the
        // set or the pool other than through shared references.
        unsafe {
            match (*set).attach(&*strings) {
                Ok(g) => Ok(OwnedGrammars {
                    grammars: NonNull::from(Box::leak(Box::new(g))),
                    set: NonNull::new_unchecked(set.cast_mut()),
                    strings: NonNull::new_unchecked(strings),
                }),
                Err(e) => {
                    drop(Arc::from_raw(set));
                    drop(Box::from_raw(strings));
                    Err(e)
                }
            }
        }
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
        unsafe { self.grammars.as_ref() }
    }
}

impl Drop for OwnedGrammars {
    fn drop(&mut self) {
        // SAFETY: made in `new` and freed once, the borrower first.
        unsafe {
            drop(Box::from_raw(self.grammars.as_ptr()));
            drop(Arc::from_raw(self.set.as_ptr().cast_const()));
            drop(Box::from_raw(self.strings.as_ptr()));
        }
    }
}

impl core::fmt::Debug for OwnedGrammars {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("OwnedGrammars").field("set", self.get().set()).finish()
    }
}
