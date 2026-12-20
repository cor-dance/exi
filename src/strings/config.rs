// src/strings/config.rs
//
// Global table settings and counts
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! The settings of the global tables, and the counts they report.

#[cfg(doc)]
use super::GlobalStrings;
use crate::{Error, ErrorKind, Result};

/// Configuration of a global table. Every table of a [`GlobalStrings`]
/// uses the same one.
///
/// | Setting | `new()` | `device()` |
/// |---|---|---|
/// | `hash_bits` | 16 | 16 |
/// | `chunk_bytes` | 16 384 | 1 024 |
/// | `max_bytes` | `u64::MAX` (no limit) | 65 536 |
/// | `max_strings` | `u32::MAX` (no limit) | 4 096 |
///
/// The `device()` values are placeholders until the benchmark suite
/// tunes them. Settings are checked by [`GlobalStrings::new`], not
/// here.
///
/// ```
/// use exi::strings::GlobalConfig;
/// let c = GlobalConfig::new().hash_bits(32).chunk_bytes(4096).max_bytes(1 << 20).max_strings(100);
/// assert_eq!((c.get_hash_bits(), c.get_chunk_bytes()), (32, 4096));
/// assert_eq!((c.get_max_bytes(), c.get_max_strings()), (1 << 20, 100));
/// let d = GlobalConfig::device();
/// assert_eq!((d.get_chunk_bytes(), d.get_max_bytes(), d.get_max_strings()), (1024, 65_536, 4096));
/// ```
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct GlobalConfig {
    hash_bits: u8,
    chunk_bytes: u32,
    max_bytes: u64,
    max_strings: u32,
}

impl GlobalConfig {
    /// Defaults for hosts and servers.
    ///
    /// ```
    /// use exi::strings::GlobalConfig;
    /// assert_eq!(GlobalConfig::new().get_chunk_bytes(), 16_384);
    /// ```
    pub const fn new() -> Self {
        GlobalConfig {
            hash_bits: 16,
            chunk_bytes: 16_384,
            max_bytes: u64::MAX,
            max_strings: u32::MAX,
        }
    }
    /// Small bounds for microcontrollers.
    ///
    /// ```
    /// use exi::strings::GlobalConfig;
    /// assert_eq!(GlobalConfig::device().get_chunk_bytes(), 1_024);
    /// ```
    pub const fn device() -> Self {
        GlobalConfig {
            hash_bits: 16,
            chunk_bytes: 1_024,
            max_bytes: 65_536,
            max_strings: 4_096,
        }
    }
    /// Width of the index key, 16 (default) or 32. With many thousands
    /// of strings, 32-bit keys keep the lists short at the cost of a
    /// larger index.
    ///
    /// ```
    /// use exi::strings::GlobalConfig;
    /// let config = GlobalConfig::new().hash_bits(32);
    /// assert_eq!(config.get_hash_bits(), 32);
    /// ```
    pub const fn hash_bits(self, bits: u8) -> Self {
        GlobalConfig { hash_bits: bits, ..self }
    }
    /// Size of each arena chunk in bytes: a power of two from 64 to
    /// 2^30.
    ///
    /// ```
    /// use exi::strings::GlobalConfig;
    /// let config = GlobalConfig::new().chunk_bytes(1024);
    /// assert_eq!(config.get_chunk_bytes(), 1024);
    /// ```
    pub const fn chunk_bytes(self, n: u32) -> Self {
        GlobalConfig { chunk_bytes: n, ..self }
    }
    /// Most live bytes in one table, counting `len + 1` per string (the
    /// NUL included).
    ///
    /// ```
    /// use exi::strings::GlobalConfig;
    /// let config = GlobalConfig::new().max_bytes(4096);
    /// assert_eq!(config.get_max_bytes(), 4096);
    /// ```
    pub const fn max_bytes(self, n: u64) -> Self {
        GlobalConfig { max_bytes: n, ..self }
    }
    /// Most live strings in one table.
    ///
    /// ```
    /// use exi::strings::GlobalConfig;
    /// let config = GlobalConfig::new().max_strings(256);
    /// assert_eq!(config.get_max_strings(), 256);
    /// ```
    pub const fn max_strings(self, n: u32) -> Self {
        GlobalConfig { max_strings: n, ..self }
    }
    /// Returns the configured hash key width in bits.
    ///
    /// ```
    /// use exi::strings::GlobalConfig;
    /// let config = GlobalConfig::new().hash_bits(32);
    /// assert_eq!(config.get_hash_bits(), 32);
    /// ```
    pub const fn get_hash_bits(&self) -> u8 {
        self.hash_bits
    }
    /// Returns the configured chunk size in bytes.
    ///
    /// ```
    /// use exi::strings::GlobalConfig;
    /// let config = GlobalConfig::new().chunk_bytes(1024);
    /// assert_eq!(config.get_chunk_bytes(), 1024);
    /// ```
    pub const fn get_chunk_bytes(&self) -> u32 {
        self.chunk_bytes
    }
    /// Returns the configured byte limit per table.
    ///
    /// ```
    /// use exi::strings::GlobalConfig;
    /// let config = GlobalConfig::new().max_bytes(4096);
    /// assert_eq!(config.get_max_bytes(), 4096);
    /// ```
    pub const fn get_max_bytes(&self) -> u64 {
        self.max_bytes
    }
    /// Returns the configured string limit per table.
    ///
    /// ```
    /// use exi::strings::GlobalConfig;
    /// let config = GlobalConfig::new().max_strings(256);
    /// assert_eq!(config.get_max_strings(), 256);
    /// ```
    pub const fn get_max_strings(&self) -> u32 {
        self.max_strings
    }

    /// Checks the settings [`GlobalStrings::new`] is given.
    pub(super) fn check(&self) -> Result<()> {
        let wrong = if self.hash_bits != 16 && self.hash_bits != 32 {
            "hash_bits must be 16 or 32"
        } else if !self.chunk_bytes.is_power_of_two()
            || !(64..=1 << 30).contains(&self.chunk_bytes)
        {
            "chunk_bytes must be a power of two from 64 to 2^30"
        } else {
            return Ok(());
        };
        Err(Error::new(ErrorKind::Arg, wrong))
    }
}

impl Default for GlobalConfig {
    fn default() -> Self {
        Self::new()
    }
}

/// Counts that describe a table, for tests, benchmarks and monitoring.
///
/// ```
/// # use exi::strings::{GlobalConfig, GlobalStrings, TableStats};
/// let g = GlobalStrings::new(GlobalConfig::new().chunk_bytes(64))?;
/// assert_eq!(g.values().stats(), TableStats::default());
/// let _hi = g.values().intern("hi")?;
/// let s = g.values().stats();
/// assert_eq!((s.strings, s.bytes, s.free_bytes), (1, 3, 61));
/// # Ok::<(), exi::Error>(())
/// ```
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct TableStats {
    /// Live strings: those with at least one reference.
    pub strings: u32,
    /// Live bytes: the sum of `len + 1` over live strings. This is what
    /// `max_bytes` bounds.
    pub bytes: u64,
    /// Arena bytes allocated but not holding a live string: freed
    /// slots, unused chunk tails and abandoned reservations. Released
    /// with the chunk when its last string is freed.
    pub free_bytes: u64,
    /// Arena chunks allocated, oversized ones included.
    pub chunks: u32,
    /// The longest list of ids sharing one index key. 1 when no keys
    /// collide; 0 when empty.
    pub longest_list: u32,
}
