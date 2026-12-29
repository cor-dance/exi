// src/strings/mod.rs
//
// Global string tables
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! # What this module is for
//!
//! An EXI stream gives each string a small number so a repeated string
//! is sent as that number. Each stream keeps its own numbering.
//! A server may hold thousands of streams at once,
//! and most of their strings are the same: the same namespaces, element
//! names and addresses. This module stores each distinct string once
//! for all of them, and gives it an integer id. Two sessions that hold
//! the same id hold the same string, so a server compares strings from
//! different connections as integers.
//!
//! The global tables only share storage. They never change what any
//! stream writes: a stream encoded with shared tables is byte for byte
//! the same as one encoded with private tables.
//!
//! # Four tables, one per kind
//!
//! [`GlobalStrings`] holds four [`GlobalTable`]s: URIs, prefixes, local
//! names and values. Strings of different kinds are never compared with
//! each other, so they never share a table. The same text, such as
//! `"id"`, can be in two tables with unrelated ids. Each kind
//! has its own id type ([`UriId`], [`PrefixId`], [`LocalId`],
//! [`ValueId`]), so the compiler rejects an id used with the wrong
//! table.
//!
//! # References
//!
//! Every string counts its references. A string with at least one
//! reference keeps its id and its bytes. When the count reaches zero
//! the string is freed: its id and its bytes may be reused by a later
//! string. References are held by:
//!
//! - a [`Held`] handle, returned by [`GlobalTable::intern`] and
//!   [`PendingStr::finish`]. It releases its reference when dropped.
//!   Code that keeps an id for later, such as a router keeping a JID,
//!   keeps a `Held`;
//! - session tables, for every entry they hold (crate-internal
//!   `retain`/`release`);
//! - The attached grammar, for every initial entry.
//!
//! An id obtained with [`GlobalTable::get`] carries no reference. It
//! names the string only while something else holds one. Kept beyond
//! that, it may name a different string later.
//!
//! # Soundness rule for the implementation
//!
//! Tables are shared by `&` reference and add strings through interior
//! mutability (`UnsafeCell`). This is sound because of one rule: **the
//! bytes of a string with at least one reference are never written.**
//! Every `&str` this module hands out is borrowed from something that
//! holds a reference (a [`Held`], or a session table), so no `&str` can
//! point at bytes being reused. Consequences for the code:
//!
//! - chunk bytes are written only through raw pointers into free or
//!   reserved space; never form a `&mut [u8]` over a chunk that other
//!   strings live in;
//! - chunks are separate heap allocations that never move or shrink;
//!   the `Vec` of chunk pointers may reallocate, which does not move
//!   the chunks;
//! - no method keeps a reference into `entries`, the index or the free
//!   lists across a call that can modify them. No method calls back
//!   into user code;
//! - `GlobalTable` and `GlobalStrings` are `Send` but not `Sync`: one
//!   thread at a time. A shared form for many threads is an open
//!   question.
//!
//! Run the tests of this module under Miri.
//!
//! # Representation
//!
//! | Part | Representation |
//! |---|---|
//! | Arena | A `Vec` of chunks, each a `Box<[u8]>` of `chunk_bytes`. Each string is stored contiguously, followed by one NUL byte that its length does not count, so C callers can use it directly. A string longer than `chunk_bytes − 1` bytes gets a chunk of its own, exactly `len + 1` bytes. A string that does not fit in the rest of the current chunk starts a new chunk; the unused tail is counted in [`TableStats::free_bytes`] |
//! | Entry, per id | `{ slot: { chunk: u32, start: u32, cap: u32 }, len: u32, hash: u32, refs: u32, next: u32 }`. `cap` is the slot size in bytes (at least `len + 1`). `refs == 0` marks a free entry |
//! | Index | A Swiss table (`hashbrown::HashMap`, hasher `rustc_hash::FxBuildHasher`) from the key of a string's hash to every id with that key. The key is `hash::key16` of the table's hash with `hash_bits(16)`, or the full hash with `hash_bits(32)`. With `std` the hash is SipHash with a random key for each table, so nobody can choose strings that collide. The value is the newest id. Each entry links to the next id with the same key, or `u32::MAX` at the end |
//! | Free lists | Freed entries by size class: class `k` holds slots with `cap` in `[2^k, 2^(k+1))`. A new string of `n + 1` bytes takes, in this order: a freed slot from the smallest non-empty class `k` with `2^k ≥ n + 1`, with its id; a freed id whose slot went with its chunk, with fresh bytes; a new id with fresh bytes |
//! | Chunk release | Each chunk counts its live strings. When the count reaches 0, the chunk's slots leave the free lists and the chunk is returned to the allocator; if it is the chunk being appended to, its write position goes back to 0 instead. So memory follows the live strings without a compaction step, which could never run anyway: compacting needs `&mut`, and every holder of a reference borrows the tables |
//!
//! Lookup: hash the string, find its key, and for each id listed
//! compare the full hash, length and bytes. Insertion: store the bytes
//! and NUL, fill an entry, add the id under its key. Freeing: remove
//! the id from its key's list, move the entry to its free list.
//!
//! # Limits
//!
//! | Limit | Value | When exceeded |
//! |---|---|---|
//! | Ids per table | `0 ..= u32::MAX − 1` | `ErrorKind::Limit` |
//! | Live strings per table | [`GlobalConfig::max_strings`], default `u32::MAX` | `ErrorKind::Limit`; interning a string already present still succeeds |
//! | Live bytes per table: the sum of `len + 1` over live strings | [`GlobalConfig::max_bytes`], default `u64::MAX` | `ErrorKind::Limit` |
//! | One string | at most `u32::MAX − 1` bytes, and within `max_bytes` | `ErrorKind::Limit` |
//! | References per string | `u32::MAX − 1` | Panic, as `Arc` aborts on overflow: it means a leak, not input |
//! | Chunk size | a power of two, `64 ..= 2^30` | [`GlobalStrings::new`] returns `ErrorKind::Arg` |
//! | Key width | 16 or 32 bits | [`GlobalStrings::new`] returns `ErrorKind::Arg` |
//!
//! When a limit is exceeded, nothing is changed.

mod arena;
mod config;
mod freed;
mod global;
pub(crate) mod hash;
mod held;
mod inner;
mod kinds;
mod pending;
mod table;

pub use self::config::{GlobalConfig, TableStats};
pub use self::global::GlobalStrings;
pub use self::held::Held;
pub use self::kinds::{
    Kind, Local, LocalId, Prefix, PrefixId, StrId, Uri, UriId, Value, ValueId,
};
pub use self::pending::PendingStr;
pub use self::table::GlobalTable;
