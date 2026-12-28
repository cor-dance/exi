// src/reader/mod.rs
//
// Pull parser for EXI Streams
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! # Use
//!
//! Give input with [`Reader::feed`] (or [`Reader::buffer`] and
//! [`Reader::commit`]), call [`Reader::end_input`] after the last of
//! it, and call [`Reader::next`] until it returns `Step::NeedInput`
//! (give more) or `Step::End`. Each event is returned as soon as all
//! its octets have been given; the reader never waits for the end of
//! the document. With pre-compression and compression, events come a
//! block at a time: a block's values follow its structure, so its
//! events are returned once the whole block has arrived (EXI §9).
//!
//! # The header
//!
//! The reader reads the header first ([`crate::header`]). Options in
//! the header govern; the options given with [`ReaderConfig::options`]
//! are used only when the header has none. With neither,
//! `ErrorKind::Header`.
//!
//! | Options of the stream | Result |
//! |---|---|
//! | `Coding::ByteAligned` | read |
//! | `Coding::BitPacked` | read with the feature `bit-packed` (default); else `ErrorKind::Unsupported` |
//! | `Coding::PreCompression`, `Coding::Compression` | read with the feature `compression` (default); else `ErrorKind::Unsupported` |
//! | `schemaId` empty, and the grammars are not `GrammarSet::builtin_types` | `ErrorKind::Schema` |
//! | `schemaId` given but the grammars are schema-less, or `schemaId` nil but the grammars are schema-informed | `ErrorKind::Schema` |
//!
//! A `schemaId` that names a schema is not resolved: the reader trusts
//! the grammars it was given. Giving the wrong schema-informed grammars
//! does not fail; it decodes wrong data.
//!
//! # What the reader reports
//!
//! - Names carry their [`NameId`](crate::NameId) (except names learned
//!   inside a self-contained element) and their
//!   [`GlobalName`](crate::GlobalName).
//! - Prefixes: with `Preserve.prefixes`, names carry their prefixes and
//!   NS events arrive. Without it, names have no prefix; writers of XML
//!   text generate them.
//! - `EndElement` carries the element's name.
//! - Values are typed by their schema type;
//!   [`EventMeta::flags`](crate::EventMeta) says when a value is
//!   lexical.
//! - Strings in events borrow the reader until the next call to `next`.
//!
//! # Stream sequences
//!
//! | [`Sequence`] | Input | After ED |
//! |---|---|---|
//! | `Single` | one stream | `End` once input has ended |
//! | `Streams` | complete streams back to back, each with its own header | the next stream's SD, `NeedInput`, or `End` once input has ended |
//! | `Frames` | one fragment stream given one frame at a time: each frame is fed, then [`Reader::end_frame`] | (see below) |
//!
//! With `Frames` the options must set `fragment` and byte alignment, or
//! [`Reader::new`] fails with `ErrorKind::Arg`. The first frame begins
//! with the header. After each `end_frame` the reader returns that
//! frame's events, then `NeedInput`. A frame must hold exactly one
//! complete top-level element: a frame that ends inside one, or holds
//! octets after it, is `ErrorKind::Grammar`. `end_input` after a
//! complete frame ends the stream normally without an ED (a libexi
//! convention: long connections close without one).
//!
//! A frame is held whole until its `end_frame`, so it has the size
//! limit of one event (below).
//!
//! # Limits and errors
//!
//! Every [`Limits`] field the reader checks is checked before
//! allocating. An event larger than the ring is held whole until it is
//! complete, up to 4 × `max_value_chars` octets (or `max_binary_bytes`)
//! plus 64 KiB; a larger one, such as a DOCTYPE with several long
//! parts, is `ErrorKind::Limit`. Input that ends inside an event after
//! `end_input` is `ErrorKind::Truncated`; events already returned
//! remain valid. After any error the reader is poisoned: every later
//! call to `next` returns `ErrorKind::State`.

#[cfg(doc)]
use crate::Limits;

// Follow next() to step in delivery.rs, then advance in decode.rs.
// input.rs feeds the ring. bulk.rs sends events straight to a sink.
// Both read_event and the bulk loop in drain use Session::apply in
// session.rs to commit a complete event.
#[cfg(feature = "compression")]
mod blocks;
mod bulk;
mod config;
mod decode;
mod delivery;
#[cfg(feature = "exi2")]
pub(crate) mod exi2;
mod input;
#[cfg(not(feature = "compression"))]
mod no_blocks;
mod pull;
mod sequence;
mod session;
mod setup;

pub use config::ReaderConfig;
pub use sequence::Sequence;
use session::Session;
use setup::Phase;
pub use setup::Reader;
