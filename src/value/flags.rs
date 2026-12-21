// src/value/flags.rs
//
// How a value was carried
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

/// Facts about how a value was carried, reported in [`EventMeta`](crate::EventMeta).
///
/// | Flag | Set when |
/// |---|---|
/// | `UNTYPED` | the value was sent as a string where its schema type expected another datatype (non-strict grammars only) |
/// | `LEXICAL` | `Preserve.lexicalValues` is on: the value is a `Str` holding the original lexical form of a typed value |
///
/// ```
/// use exi::ValueFlags;
/// let f = ValueFlags::UNTYPED | ValueFlags::LEXICAL;
/// assert!(f.contains(ValueFlags::UNTYPED) && f.contains(ValueFlags::LEXICAL));
/// assert!(!ValueFlags::empty().contains(ValueFlags::UNTYPED));
/// assert_eq!(ValueFlags::empty().bits(), 0);
/// ```
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ValueFlags(u8);

impl ValueFlags {
    pub const UNTYPED: ValueFlags = ValueFlags(1);
    pub const LEXICAL: ValueFlags = ValueFlags(2);
    /// Returns an empty set of value flags.
    ///
    /// ```
    /// use exi::value::ValueFlags;
    /// assert_eq!(ValueFlags::empty().bits(), 0);
    /// ```
    pub const fn empty() -> Self {
        ValueFlags(0)
    }
    /// Returns the raw value flag bits.
    ///
    /// ```
    /// use exi::value::ValueFlags;
    /// assert_eq!(ValueFlags::UNTYPED.bits(), 1);
    /// ```
    pub const fn bits(self) -> u8 {
        self.0
    }
    /// Tests whether every requested flag is set.
    ///
    /// ```
    /// use exi::value::ValueFlags;
    /// assert!((ValueFlags::UNTYPED | ValueFlags::LEXICAL).contains(ValueFlags::LEXICAL));
    /// ```
    pub const fn contains(self, other: ValueFlags) -> bool {
        self.0 & other.0 == other.0
    }
}

impl core::ops::BitOr for ValueFlags {
    type Output = ValueFlags;
    fn bitor(self, rhs: ValueFlags) -> ValueFlags {
        ValueFlags(self.0 | rhs.0)
    }
}
