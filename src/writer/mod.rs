// src/writer/mod.rs
//
// The EXI writer events in/out and coding options
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! # Use
//!
//! Create a [`Writer`] over a [`Sink`], send events through
//! [`EventSink`] (or its provided methods), and finish with
//! [`Writer::end_document`]. SD is implicit before the first
//! event; an explicit `StartDocument` event is accepted once, first.
//!
//! # Rules the writer applies
//!
//! 1. **Header.** Written before the first event:
//!    [`WriterConfig::header`], default `Header::WithOptions { cookie:
//!    false }`.
//! 2. **Attributes wait** until the first content event, `end_element`
//!    or `flush`. SE is written with its own event; then come, in EXI's
//!    order, NS events, `xsi:type`, `xsi:nil` and the other attributes.
//!    Under schema-informed grammars the declared attributes are sorted
//!    by local name, then URI; callers need not sort. Schema-less
//!    streams keep the order of the remaining attributes.
//! 3. **Events the options do not keep are dropped** without error:
//!    comments without `Preserve.comments`, and so on (see
//!    [`crate::event`]).
//! 4. **`xmlns` attributes** given as attributes become NS events with
//!    `Preserve.prefixes`, and are dropped without it. Namespace
//!    declarations are never written as attributes.
//! 5. **Names** use the session's string tables and learned productions
//!    are always used when they exist.
//! 6. **Typed values** (schema-informed): a value given as text for a
//!    typed slot is parsed into the slot's datatype; a typed value is
//!    checked against it. Each event is one value: under `strict`, text
//!    cut in two by an event rule 3 drops, such as a comment, is
//!    refused. Leave those events out of the source instead, so that
//!    the text is one event.
//! 7. **Refused events**: under `strict`, an event that fits no
//!    production — an undeclared element or attribute, a value the type
//!    cannot hold, a missing required attribute before content —
//!    returns `ErrorKind::Unencodable`. Nothing is written and nothing
//!    changes; the writer stays usable. The caller skips the event (for
//!    a start element, the whole element) and carries on. What waits in
//!    a start tag (rule 2) is written before the next event is matched,
//!    because what may follow depends on the whole tag. When the
//!    element's type has sub-types, its attributes are checked only
//!    then (an `xsi:type` could still come), and a refusal there
//!    poisons the writer: the SE is already written.
//! 8. **Insignificant whitespace** (schema-informed): character data
//!    that is all XML whitespace, where the state has no CH production,
//!    is dropped. Indentation between elements of element-only content
//!    is not part of the document's data (EXIficient does the same).
//! 9. **Empty values** (schema-informed): an element that ends where
//!    its state allows only CH, such as `<name/>` of type `xs:string`,
//!    gets an empty value first. An empty value the type cannot hold,
//!    such as `<count/>` of type `xs:int`, is `Unencodable`.
//! 10. **Blocks** (pre-compression and compression): values wait until
//!     their block of `blockSize` values is complete, then go out in
//!     channel order, with the string tables updated in that order (EXI
//!     §9, `crate::coding::block`). The DEFLATE level is
//!     [`WriterConfig::deflate_level`].
//! 11. **Ends.** `end_document` writes ED, pads to an octet, writes the
//!     last block, and flushes. It is an error (`ErrorKind::State`)
//!     while elements are open, or before the document element of a
//!     non-fragment stream.
//!
//! Every other error poisons the writer: later calls return
//! `ErrorKind::State`.
//!
//! # Flushing
//!
//! [`Writer::flush`] writes what waits in a start tag and pushes every
//! complete octet to the sink. What stays behind depends on the coding:
//!
//! | Coding | Held after `flush` |
//! |---|---|
//! | byte-aligned | nothing: the receiver has every event written so far |
//! | bit-packed | up to 7 bits of the last event (`flush` returns how many) |
//! | pre-compression, compression | the whole current block, until it fills or the document ends |
//!
//! # Frames
//!
//! With `Sequence::Frames` the options must set `fragment` and byte
//! alignment, or [`Writer::new`] fails with `ErrorKind::Arg`. The
//! header goes at the start of the first frame. [`Writer::end_frame`]
//! is valid right after a top-level element ends, and returns
//! the octets written since the previous frame. Joined end to end, the
//! frames are one EXI fragment stream; `end_document` adds its ED.

#[cfg(doc)]
use crate::coding::Sink;
#[cfg(doc)]
use crate::stream::EventSink;

// EventSink::event enters handle in canonical.rs. After any text
// buffering, handle_event in body.rs dispatches the event. It shares
// the wire.rs coding methods with the start tag writer in
// attributes.rs.
mod attributes;
mod body;
mod canonical;
mod config;
mod deviations;
mod dynamic;
#[cfg(feature = "exi2")]
pub(crate) mod exi2;
mod output;
mod setup;
mod tag;
mod wire;

use crate::engine::WriteCode;
pub use config::WriterConfig;
pub use deviations::{DeviationKind, Deviations};
pub use dynamic::DynWriter;
pub use setup::Writer;
use setup::{Held, HeldName, HeldValue, Tag, state, unencodable};
