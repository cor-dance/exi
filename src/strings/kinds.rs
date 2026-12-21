// src/strings/kinds.rs
//
// Kinds of strings and their ids
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use core::marker::PhantomData;

#[cfg(doc)]
use super::GlobalStrings;

mod sealed {
    pub trait Sealed {}
}

/// The kind of string a table holds.
/// The four kinds below are all there are.
///
/// ```
/// use exi::strings::{GlobalConfig, GlobalStrings, GlobalTable, Kind};
/// fn count<K: Kind>(t: &GlobalTable<K>, s: &str) -> u32 {
///     t.get(s).map_or(0, |id| t.refs(id))
/// }
/// let pool = GlobalStrings::new(GlobalConfig::new())?;
/// let held = pool.locals().intern("item")?;
/// assert_eq!(count(pool.locals(), "item"), 1);
/// assert_eq!(count(pool.uris(), "item"), 0); // each kind has its own table
/// # drop(held);
/// # Ok::<(), exi::Error>(())
/// ```
pub trait Kind:
    sealed::Sealed
    + Copy
    + Eq
    + Ord
    + core::hash::Hash
    + core::fmt::Debug
    + 'static
{
}

/// Namespace URIs. Holds `""`, which is "no namespace".
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Uri {}
/// Namespace prefixes.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Prefix {}
/// Local names of elements and attributes.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Local {}
/// Attribute values and character content.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Value {}

macro_rules! kinds {
    ($($kind:ty)*) => {$(
        impl sealed::Sealed for $kind {}
        impl Kind for $kind {}
    )*};
}
kinds!(Uri Prefix Local Value);

/// The id of one string in a global table of kind `K`.
///
/// Ids are dense integers from 0, so callers can index arrays with
/// them. An id is the same string for as long as the string has a
/// reference; after that it may be reused. Ids from different
/// [`GlobalStrings`] are unrelated, and the type does not tell them
/// apart: mixing them is a logic error the tables cannot detect.
///
/// ```
/// # use exi::strings::{GlobalStrings, GlobalConfig};
/// let g = GlobalStrings::new(GlobalConfig::new())?;
/// let first = g.values().intern("first")?;
/// assert_eq!(first.id().index(), 0);
/// assert_eq!(g.values().intern("second")?.id().index(), 1);
/// # Ok::<(), exi::Error>(())
/// ```
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StrId<K: Kind>(pub(super) u32, pub(super) PhantomData<K>);

impl<K: Kind> StrId<K> {
    /// The id as an integer.
    ///
    /// ```
    /// # use exi::strings::{GlobalConfig, GlobalStrings};
    /// let pool = GlobalStrings::new(GlobalConfig::new())?;
    /// let entry = pool.values().intern("hello")?;
    /// assert_eq!(entry.id().index(), 0);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub const fn index(self) -> u32 {
        self.0
    }
    #[cfg(feature = "dom")]
    pub(crate) const fn from_raw(index: u32) -> Self {
        StrId(index, PhantomData)
    }
}

pub type UriId = StrId<Uri>;
pub type PrefixId = StrId<Prefix>;
pub type LocalId = StrId<Local>;
pub type ValueId = StrId<Value>;
