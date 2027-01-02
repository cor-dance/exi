// src/exi2/mod.rs
//
// EXI 2 streams (preview)
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! A preview of EXI 2: a stream of grammars and documents.
//!
//! **The format is a draft.** It changes without a new major version of
//! this crate, and its version octet, `91`, marks it as a preview.
//!
//! A stream holds items, each starting on an octet:
//!
//! | First octet | Item | What follows |
//! |---|---|---|
//! | `00` | Padding, or a keepalive | nothing |
//! | `01` | Grammar, by digest | 32 octets: the SHA-256 of an `.exig` file |
//! | `02` | Grammar, inline | length, the `.exig` file |
//! | `10` | Document | body |
//! | `11` | Document | options, body |
//! | `12` | Document | length, body |
//! | `13` | Document | length, options, body |
//! | `80` to `FF` | Reserved | length, that many octets, which are skipped |
//! | others | Reserved | the stream is refused |
//!
//! A length is an Unsigned Integer (EXI 1.0 §7.1.6).
//!
//! The first octet has the fields of an EXI 1.0
//! [header](crate::header). They are shifted into place and combined
//! with OR:
//!
//! ```text
//! EXI        0b10 << 6    1 0 . . . . . .
//! options       0 << 5    . . 0 . . . . .   each document says
//! preview       1 << 4    . . . 1 . . . .
//! version       1 << 0    . . . . 0 0 0 1   2, less one
//!                         ---------------
//!                         1 0 0 1 0 0 0 1   91
//! ```
//!
//! So do those of a document item:
//!
//! ```text
//!   7   6   5   4   3   2   1   0
//! +---+---+---+---+---+---+---+---+
//! | 0   0   0   1   0   0 | L | O |
//! +---+---+---+---+---+---+---+---+
//!               |           |   |
//!               a document  |   options follow
//!                           a length follows
//! ```
//!
//! # Rules
//!
//! 1. The stream starts with `91`. The `$EXI` cookie is not allowed, as
//!    in Canonical EXI.
//! 2. Grammar 0 has no schema. Each grammar item takes the next number,
//!    also when the same grammar came before or cannot be found.
//! 3. String tables and learned grammars start fresh in every document.
//!    The list of grammars is all that lasts, unless the peers agree to
//!    start each document with a [`Seed`].
//! 4. Documents are coded as in EXI 1.0. The options are the EXI 1.0
//!    options document with `grammar`, a number, in the place of
//!    `schemaId`; `embed` last in `uncommon`; and `xml11` last in
//!    `preserve`. They and the body end with zero bits up to an octet.
//! 5. A document that ends before or after its length is refused.
//! 6. With `embed`, an element that a wildcard allows can be coded with
//!    a grammar of its own. Its names and learned grammars are its own;
//!    the string values are those of the document, found by the full
//!    name of the element or attribute. The reader returns the same
//!    events either way.
//!
//! # Grammar files
//!
//! A grammar item holds a file of EXIG 1 or EXIG 2, which its
//! `schemaId` tells apart. EXIG 2 adds simple types:
//!
//! | Element | Representation |
//! |---|---|
//! | `number` | [`Number`]: a decimal as one integer |
//! | `pieces` | [`Pieces`]: text in typed pieces |
//! | `union` | [`Union`]: the first member that takes the text codes it |
//! | `sensitive` | [`Sensitive`]: a string or binary value, masked |
//!
//! Its `schemaId` is `urn:exig:draft-3`, or `urn:exig:draft-4` with
//! `sensitive`, which is a proposal. Files with `urn:exig:draft-2`
//! are older and have other event codes: make them again.
//!
//! A member takes the values XSD 1.0 allows, so `+INF` is not a float
//! in a union. With `Preserve.lexicalValues`, unions and pieces are
//! plain strings. EXI 1 streams have none of these types: use such
//! grammars only here.
//!
//! [`Number`]: crate::grammar::informed::Representation::Number
//! [`Pieces`]: crate::grammar::informed::Representation::Pieces
//! [`Union`]: crate::grammar::informed::Representation::Union
//! [`Sensitive`]: crate::grammar::informed::Representation::Sensitive
//!
//! # Sensitive values
//!
//! An attacker who can have text sent next to a secret, and sees the
//! length of what is sent, can guess the secret where strings are
//! shared or compressed together. A value of a `sensitive` type is
//! never in the string tables, and what is sent of it looks random:
//!
//! 1. It is coded as its length in octets, an Unsigned Integer, and its
//!    octets, masked. Those of a string are UTF-8. Binary values are
//!    raw octets; only XML has them in Base64.
//! 2. Octets 32*n* to 32*n* + 31 are XORed with HMAC-SHA-256(key,
//!    `"mask"` + *n* as 4 octets, the highest first).
//! 3. After each sensitive value the key becomes HMAC-SHA-256(key,
//!    `"next"`), so none is used twice. Keys go on from document to
//!    document, in the order the values are written.
//! 4. The application gives both ends the first key, 32 random octets,
//!    another for each direction
//!    ([`set_sensitive_key`](StreamWriter::set_sensitive_key)). Send it
//!    over TLS before anything is shared or compressed. Without one,
//!    sensitive values are refused with `ErrorKind::State`.
//!
//! The length of a value still shows. This is not a cipher for data
//! that others can change or read on the way: that is what TLS is for.
//! Without `strict`, a declared name in a place the grammar does not
//! expect can be coded as plain text. A reader that skips a document
//! for a missing grammar needs a new key.
//!
//! A reader and a writer can move between threads, for servers. Each
//! has its own string pool.
//!
//! # Not supported
//!
//! | Document | Result |
//! |---|---|
//! | `embed` with self-contained elements, pre-compression or compression | `ErrorKind::Unsupported` |
//! | Compression without a length: the end of its last DEFLATE stream can look like the start of an item | `ErrorKind::Unsupported` |
//! | EXIG 2 with `dateTimeStamp`, `dayTimeDuration` or `yearMonthDuration`, and kilo's `xsd11` option | `ErrorKind::Unsupported` |
//! | EXIG 2 with a list whose items are lists, which XSD does not have | `ErrorKind::Schema` |
//!
//! `max_list_items` and `max_value_chars` count over all pieces of a
//! value. `max_depth` limits how deep embedded elements nest, since
//! each is an open element.
//!
//! # Example
//!
//! ```
//! use exi::exi2::{DocumentConfig, GrammarFile, StreamConfig, StreamReader, StreamWriter};
//! use exi::{Coding, Event, EventSink, Options, Step};
//! let file = GrammarFile::new(include_bytes!("../../fixtures/exi2-stream/reading.exig"))?;
//! let strict = Options::builder().coding(Coding::ByteAligned).strict(true).build()?;
//!
//! let mut w = StreamWriter::new(Vec::new())?;
//! let n = w.grammar_by_digest(&file)?;
//! w.start_document(DocumentConfig::new(strict).grammar(n).streamed())?;
//! w.start_element(exi::Name::new("urn:s", "reading"))?;
//! w.attribute("unit", "C")?;
//! w.start_element(exi::Name::new("urn:s", "temp"))?;
//! w.text("21")?;
//! w.end_element()?;
//! w.end_element()?;
//! w.end_document()?;
//! let octets = w.into_sink();
//! assert_eq!(octets.len(), 46);
//!
//! let mut r: StreamReader = StreamReader::new(StreamConfig::new().known(file))?;
//! r.feed(&octets);
//! r.end_input();
//! let mut names = Vec::new();
//! while let Step::Event(e, _) = r.next()? {
//!     if let Event::StartElement(n) = e { names.push(n.local_name().to_owned()); }
//! }
//! assert_eq!(names, ["reading", "temp"]);
//! assert_eq!(r.grammar(), Some(1));
//! # Ok::<(), exi::Error>(())
//! ```

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;

use sha2::{Digest, Sha256};

use crate::grammar::GrammarSet;
use crate::header::{EXI, PREVIEW};
use crate::options::{Coding, SchemaId};
use crate::strings::{GlobalConfig, GlobalStrings};
use crate::{Error, ErrorKind, Limits, Options, OwnedName, Result};

mod seed;
pub(crate) mod sensitive;

pub use self::seed::Seed;
pub use crate::reader::exi2::StreamReader;
pub use crate::writer::exi2::StreamWriter;

/// The first octet of a stream: a preview of version 2.
pub(crate) const STREAM: u8 = EXI | PREVIEW | (2 - 1);

/// The first octet of each item, with the fields of a document's.
pub(crate) mod item {
    pub const PADDING: u8 = 0;
    pub const DIGEST: u8 = 1;
    pub const GRAMMAR: u8 = 2;
    pub const DOCUMENT: u8 = 1 << 4;
    pub const LENGTH: u8 = 1 << 1;
    pub const OPTIONS: u8 = 1 << 0;
    /// The lowest of the reserved items that are skipped.
    pub const SKIPPED: u8 = 1 << 7;
}

/// An `.exig` file: its octets, their SHA-256 and the grammars in it.
/// Clones share all three.
///
/// ```
/// use exi::exi2::GrammarFile;
/// let octets = include_bytes!("../../fixtures/exi2-stream/reading.exig");
/// let file = GrammarFile::new(octets)?;
/// assert_eq!(file.octets(), octets);
/// assert_eq!(file.digest()[..4], [0x83, 0x71, 0x13, 0x20]);
/// assert!(file.grammars().stats().element_declarations > 0);
/// # Ok::<(), exi::Error>(())
/// ```
#[derive(Clone)]
pub struct GrammarFile {
    digest: [u8; 32],
    octets: Arc<[u8]>,
    set: Arc<GrammarSet>,
}

impl GrammarFile {
    /// Reads an `.exig` file.
    ///
    /// # Errors
    ///
    /// As [`GrammarSet::from_exig`].
    ///
    /// ```
    /// use exi::{ErrorKind, exi2::GrammarFile};
    /// assert!(GrammarFile::new(b"not a grammar").is_err());
    /// ```
    pub fn new(octets: &[u8]) -> Result<GrammarFile> {
        Ok(GrammarFile {
            digest: Sha256::digest(octets).into(),
            set: Arc::new(GrammarSet::from_exig(octets)?),
            octets: octets.into(),
        })
    }
    /// The SHA-256 of the file.
    ///
    /// ```
    /// use exi::exi2::GrammarFile;
    /// let file = GrammarFile::new(include_bytes!("../../fixtures/exi2-stream/reading.exig"))?;
    /// let hex: String = file.digest().iter().map(|b| format!("{b:02x}")).collect();
    /// assert_eq!(file.grammars().digest()?, format!("sha256:{hex}"));
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn digest(&self) -> &[u8; 32] {
        &self.digest
    }
    /// The file.
    ///
    /// ```
    /// use exi::exi2::GrammarFile;
    /// let file = GrammarFile::new(include_bytes!("../../fixtures/exi2-stream/reading.exig"))?;
    /// assert_eq!(GrammarFile::new(file.octets())?.digest(), file.digest());
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn octets(&self) -> &[u8] {
        &self.octets
    }
    /// The grammars in the file.
    ///
    /// ```
    /// use exi::exi2::GrammarFile;
    /// let file = GrammarFile::new(include_bytes!("../../fixtures/exi2-stream/reading.exig"))?;
    /// assert!(file.grammars().stats().type_grammars > 0);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn grammars(&self) -> &Arc<GrammarSet> {
        &self.set
    }
}

impl core::fmt::Debug for GrammarFile {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("GrammarFile")
            .field("octets", &self.octets.len())
            .field("digest", &self.digest)
            .finish()
    }
}

/// Configuration for a [`StreamReader`].
///
/// ```
/// use exi::exi2::{StreamConfig, StreamReader};
/// use exi::Limits;
/// let cfg = StreamConfig::new().limits(Limits::device()).skip_missing(true);
/// let reader: StreamReader<64> = StreamReader::new(cfg)?;
/// assert_eq!(reader.grammar(), None);
/// # Ok::<(), exi::Error>(())
/// ```
#[derive(Clone, Debug, Default)]
pub struct StreamConfig {
    pub(crate) limits: Limits,
    pub(crate) known: BTreeMap<[u8; 32], GrammarFile>,
    pub(crate) skip_missing: bool,
}

impl StreamConfig {
    /// The default limits, and no known grammars.
    ///
    /// ```
    /// use exi::exi2::{StreamConfig, StreamReader};
    /// let _: StreamReader = StreamReader::new(StreamConfig::new())?;
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn new() -> StreamConfig {
        StreamConfig::default()
    }
    /// Sets the limits.
    ///
    /// ```
    /// use exi::exi2::{StreamConfig, StreamReader};
    /// use exi::{ErrorKind, Limits};
    /// let cfg = StreamConfig::new().limits(Limits::new().max_grammars(0));
    /// let mut r: StreamReader = StreamReader::new(cfg)?;
    /// r.feed(&[0x91, 0x01]);
    /// r.feed(&[0; 32]);
    /// assert_eq!(r.next().unwrap_err().kind(), ErrorKind::Limit);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn limits(self, limits: Limits) -> StreamConfig {
        StreamConfig { limits, ..self }
    }
    /// Adds a grammar that streams may name by its digest.
    ///
    /// ```
    /// use exi::exi2::{GrammarFile, StreamConfig};
    /// let file = GrammarFile::new(include_bytes!("../../fixtures/exi2-stream/reading.exig"))?;
    /// let cfg = StreamConfig::new().known(file);
    /// # let _ = cfg;
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn known(mut self, file: GrammarFile) -> StreamConfig {
        self.known.insert(file.digest, file);
        self
    }
    /// Skips documents that have a length and use a grammar that is not
    /// known. Otherwise they are `ErrorKind::Schema`.
    ///
    /// ```
    /// use exi::exi2::{StreamConfig, StreamReader};
    /// use exi::{ErrorKind, Step};
    /// // An unknown grammar, and a document of 4 octets that uses it.
    /// let mut octets = vec![0x91, 0x01];
    /// octets.extend([0; 32]);
    /// octets.extend([0x13, 0x04, 0x00, 0x58, 0x80, 0x40]);
    /// let read = |cfg| -> exi::Result<bool> {
    ///     let mut r: StreamReader = StreamReader::new(cfg)?;
    ///     r.feed(&octets);
    ///     r.end_input();
    ///     Ok(matches!(r.next()?, Step::End))
    /// };
    /// assert!(read(StreamConfig::new().skip_missing(true))?);
    /// assert_eq!(read(StreamConfig::new()).unwrap_err().kind(), ErrorKind::Schema);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn skip_missing(self, on: bool) -> StreamConfig {
        StreamConfig { skip_missing: on, ..self }
    }
}

/// How a [`StreamWriter`] writes one document.
///
/// ```
/// use exi::exi2::{DocumentConfig, StreamWriter};
/// use exi::{EventSink, Options};
/// let mut w = StreamWriter::new(Vec::new())?;
/// w.start_document(DocumentConfig::new(Options::default()))?;
/// w.start_element("a")?;
/// w.end_element()?;
/// w.end_document()?;
/// assert_eq!(w.sink()[..3], [0x91, 0x12, 0x03]);           // with its length
/// # Ok::<(), exi::Error>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct DocumentConfig {
    pub(crate) options: Options,
    pub(crate) grammar: u32,
    pub(crate) xml_1_1: bool,
    pub(crate) streamed: bool,
    pub(crate) embed: Vec<(OwnedName, u32)>,
}

impl DocumentConfig {
    /// A document without a schema, sent whole with its length.
    /// `options` may not have a `schemaId`.
    ///
    /// ```
    /// use exi::exi2::{DocumentConfig, StreamWriter};
    /// use exi::{ErrorKind, Options, SchemaId};
    /// let named = Options::builder().schema_id(SchemaId::Nil).build()?;
    /// let mut w = StreamWriter::new(Vec::new())?;
    /// let e = w.start_document(DocumentConfig::new(named)).unwrap_err();
    /// assert_eq!(e.kind(), ErrorKind::Arg);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn new(options: Options) -> DocumentConfig {
        DocumentConfig {
            options,
            grammar: 0,
            xml_1_1: false,
            streamed: false,
            embed: Vec::new(),
        }
    }
    /// Uses the grammar with this number.
    ///
    /// ```
    /// use exi::exi2::{DocumentConfig, StreamWriter};
    /// use exi::{ErrorKind, Options};
    /// let mut w = StreamWriter::new(Vec::new())?;
    /// let cfg = DocumentConfig::new(Options::default()).grammar(1);
    /// assert_eq!(w.start_document(cfg).unwrap_err().kind(), ErrorKind::Arg); // none added
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn grammar(self, number: u32) -> DocumentConfig {
        DocumentConfig { grammar: number, ..self }
    }
    /// Says that the document is XML 1.1.
    ///
    /// ```
    /// use exi::exi2::{DocumentConfig, StreamConfig, StreamReader, StreamWriter};
    /// use exi::{EventSink, Options};
    /// let mut w = StreamWriter::new(Vec::new())?;
    /// w.start_document(DocumentConfig::new(Options::default()).xml_1_1(true))?;
    /// w.start_element("a")?;
    /// w.end_element()?;
    /// w.end_document()?;
    /// let mut r: StreamReader = StreamReader::new(StreamConfig::new())?;
    /// r.feed(w.sink());
    /// r.next()?;
    /// assert!(r.is_xml_1_1());
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn xml_1_1(self, on: bool) -> DocumentConfig {
        DocumentConfig { xml_1_1: on, ..self }
    }
    /// Sends the document as it is written, without its length. A
    /// reader that lacks its grammar cannot skip it, and
    /// [`cancel_document`](StreamWriter::cancel_document) cannot take
    /// it back.
    ///
    /// ```
    /// use exi::exi2::{DocumentConfig, StreamWriter};
    /// use exi::{EventSink, Options};
    /// let mut w = StreamWriter::new(Vec::new())?;
    /// w.start_document(DocumentConfig::new(Options::default()).streamed())?;
    /// w.start_element("a")?;
    /// w.end_element()?;
    /// w.end_document()?;
    /// assert_eq!(w.sink()[..2], [0x91, 0x10]);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn streamed(self) -> DocumentConfig {
        DocumentConfig { streamed: true, ..self }
    }
    /// Codes elements of this name with another grammar of the stream,
    /// where a wildcard allows them and that grammar has them.
    /// Elsewhere they are coded as usual.
    ///
    /// ```
    /// use exi::exi2::{DocumentConfig, GrammarFile, StreamWriter};
    /// use exi::{EventSink, Name, Options};
    /// let receipts = GrammarFile::new(include_bytes!("../../fixtures/exi2-stream/receipts.exig"))?;
    /// let request = Name::new("urn:xmpp:receipts", "request");
    /// let write = |embed: bool| -> exi::Result<usize> {
    ///     let mut w = StreamWriter::new(Vec::new())?;
    ///     let n = w.grammar_by_digest(&receipts)?;
    ///     let mut cfg = DocumentConfig::new(Options::default());
    ///     if embed { cfg = cfg.embed(request.to_owned(), n); }
    ///     w.start_document(cfg)?;
    ///     w.start_element("message")?;
    ///     w.start_element(request)?;
    ///     w.end_element()?;
    ///     w.end_element()?;
    ///     w.end_document()?;
    ///     Ok(w.sink().len())
    /// };
    /// assert!(write(true)? < write(false)?);              // the names are in the grammar
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn embed(mut self, name: OwnedName, grammar: u32) -> DocumentConfig {
        self.embed.push((name, grammar));
        self
    }
}

/// Refuses what this build cannot do with a document (module table).
pub(crate) fn check(
    options: &Options,
    embed: bool,
    has_length: bool,
) -> Result<()> {
    let blocks = matches!(
        options.coding(),
        Coding::PreCompression | Coding::Compression
    );
    let unsupported = |detail| Err(Error::new(ErrorKind::Unsupported, detail));
    if embed && (blocks || options.self_contained()) {
        return unsupported(
            "embedded fragments with compression or self-contained elements",
        );
    }
    if options.coding() == Coding::Compression && !has_length {
        return unsupported("a compressed document without its length");
    }
    if options.schema_id() != &SchemaId::Absent {
        return Err(Error::new(
            ErrorKind::Arg,
            "EXI 2 names a grammar by number, not by schemaId",
        ));
    }
    Ok(())
}

/// A string pool for one stream.
pub(crate) fn strings() -> Result<GlobalStrings> {
    GlobalStrings::new(GlobalConfig::new())
}
