// src/reader/exi2.rs
//
// Reading EXI 2 streams
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! [`StreamReader`]: the items between documents, and the start and end
//! of each. A [`Reader`] holds the input and reads the bodies.

use alloc::vec::Vec;

use super::input::input_view;
use super::{Phase, Reader, ReaderConfig};
use crate::coding::bits::BitDecoder;
use crate::coding::datatypes::read_uint;
use crate::coding::{Channel, Decoder};
use crate::engine::{Top, check_options, err};
use crate::error::Position;
use crate::exi2::sensitive::Masks;
use crate::exi2::{
    GrammarFile, STREAM, Seed, StreamConfig, check, item, strings,
};
use crate::grammar::{GrammarList, GrammarSet, Grammars};
use crate::header::{Exi2, read_options};
use crate::stream::{EventSource, Step};
use crate::{ErrorKind, Options, Result, Status};

/// What a [`Reader`] keeps of the item it is in.
#[derive(Default)]
pub(super) struct Item<'g> {
    /// The options of a document that starts.
    pub(super) given: Option<Options>,
    /// Where the document ends, if it has a length.
    pub(super) end: Option<u64>,
    /// With `embed`, the grammars its fragments may use.
    embedded: Option<Vec<Option<&'g Grammars<'g>>>>,
    /// What the next document starts with.
    seed: Seed,
    /// A key set for the next document, or left by the last one.
    masks: Option<Masks>,
}

impl<'g, const N: usize> Reader<'g, N> {
    /// After a session starts: the option `embed`, and the seed.
    pub(super) fn prepare(&mut self) -> Result<()> {
        let Some(item) = &mut self.exi2 else { return Ok(()) };
        let sess = self.sess.as_mut().expect("a session has started");
        if let Some(grammars) = item.embedded.take() {
            sess.grammars = grammars;
            sess.st.allow_embedded();
            sess.tables.allow_embedded();
        }
        sess.tables.masks = item.masks.take();
        sess.tables.seed(&item.seed)
    }

    /// Whether the input ran out because the document's length did.
    pub(super) fn cut_short(&self) -> bool {
        self.exi2
            .as_ref()
            .and_then(|x| x.end)
            .is_some_and(|end| end - self.pos <= self.available() as u64)
    }

    /// After the last bit of a document: zero bits to an octet, and
    /// then its length is reached.
    pub(super) fn end_exi2(&self) -> Result<()> {
        let Some(item) = &self.exi2 else { return Ok(()) };
        if self.bit != 0 {
            let (a, b) = input_view(&self.ring, &self.spill, self.spilling, 1);
            let last = a.first().or(b.first()).copied().unwrap_or(0);
            if last << self.bit != 0 {
                return Err(err(
                    ErrorKind::Grammar,
                    "padding that is not zero after a document",
                ));
            }
        }
        let pos = self.pos + (self.bit != 0) as u64;
        if item.end.is_some_and(|end| end != pos) {
            return Err(err(
                ErrorKind::Grammar,
                "a document ends before its length",
            ));
        }
        Ok(())
    }
}

/// One item, or the version octet.
enum Read {
    Version,
    Padding,
    Digest([u8; 32]),
    /// An `.exig` file.
    Inline(Vec<u8>),
    Document {
        options: Options,
        exi2: Exi2,
        end: Option<u64>,
    },
    /// Octets still to skip.
    Skip(u64),
}

/// Reads an EXI 2 stream ([module documentation](crate::exi2)) with an
/// input ring of `N` octets, as [`Reader`] does.
///
/// Each document comes as its events, `StartDocument` to `EndDocument`.
/// `next` returns `End` after the last one, once
/// [`end_input`](Self::end_input) has been called.
///
/// ```
/// use exi::exi2::{DocumentConfig, StreamConfig, StreamReader, StreamWriter};
/// use exi::{EventSink, Options, OwnedEvent, Step};
/// let mut w = StreamWriter::new(Vec::new())?;
/// for text in ["one", "two"] {
///     w.start_document(DocumentConfig::new(Options::default()))?;
///     w.start_element("a")?;
///     w.text(text)?;
///     w.end_element()?;
///     w.end_document()?;
/// }
/// let octets = w.into_sink();
///
/// // One octet at a time gives the same events.
/// let mut r: StreamReader = StreamReader::new(StreamConfig::new())?;
/// let mut events = Vec::new();
/// for octet in &octets {
///     r.feed(&[*octet]);
///     while let Step::Event(e, _) = r.next()? { events.push(e.to_owned()); }
/// }
/// r.end_input();
/// assert!(matches!(r.next()?, Step::End));
/// assert_eq!(events.len(), 10);
/// assert_eq!(events[5], OwnedEvent::StartDocument);
/// # Ok::<(), exi::Error>(())
/// ```
pub struct StreamReader<const N: usize = 4096> {
    // Freed before the grammars it refers to. The lifetime is really
    // that of `grammars`, so nothing here gives it out.
    reader: Reader<'static, N>,
    grammars: GrammarList,
    cfg: StreamConfig,
    /// The version octet has been read.
    started: bool,
    /// Octets of an item still to skip.
    skip: u64,
    /// Octets of the inline grammars.
    grammar_bytes: u64,
    /// Of the document being read.
    document: Option<Exi2>,
}

// SAFETY: it owns everything it points to, as `OwnedGrammars` does, so
// all of it moves together, and events borrow the reader.
unsafe impl<const N: usize> Send for StreamReader<N> {}

impl<const N: usize> StreamReader<N> {
    /// ```
    /// use exi::exi2::{StreamConfig, StreamReader};
    /// use exi::{ErrorKind, Step};
    /// let mut r: StreamReader = StreamReader::new(StreamConfig::new())?;
    /// r.feed(&[0x80]);                                         // EXI 1.0
    /// assert_eq!(r.next().unwrap_err().kind(), ErrorKind::Header);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn new(cfg: StreamConfig) -> Result<Self> {
        let grammars = GrammarList::new(strings()?)?;
        let none = numbered(&grammars, 0).flatten().ok_or_else(|| {
            err(ErrorKind::Internal, "a stream has a grammar 0")
        })?;
        let mut reader =
            Reader::new(ReaderConfig::new(none).limits(cfg.limits))?;
        reader.exi2 = Some(Item::default());
        Ok(StreamReader {
            reader,
            grammars,
            cfg,
            started: false,
            skip: 0,
            grammar_bytes: 0,
            document: None,
        })
    }

    /// Takes as much of `data` as fits and returns how much, as
    /// [`Reader::feed`].
    ///
    /// ```
    /// use exi::exi2::{StreamConfig, StreamReader};
    /// use exi::Step;
    /// let mut r: StreamReader<64> = StreamReader::new(StreamConfig::new())?;
    /// assert_eq!(r.feed(&[0x91; 100]), 64);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn feed(&mut self, data: &[u8]) -> usize {
        self.reader.feed(data)
    }

    /// Free space to read input into, as [`Reader::buffer`].
    ///
    /// ```
    /// use exi::exi2::{StreamConfig, StreamReader};
    /// use exi::{Event, Step};
    /// let mut r: StreamReader = StreamReader::new(StreamConfig::new())?;
    /// r.buffer()[..6].copy_from_slice(&[0x91, 0x12, 0x03, 0x40, 0x98, 0x40]);
    /// assert!(matches!(r.next()?, Step::NeedInput));           // not committed
    /// r.commit(6);
    /// assert!(matches!(r.next()?, Step::Event(Event::StartDocument, _)));
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn buffer(&mut self) -> &mut [u8] {
        self.reader.buffer()
    }

    /// Makes `n` octets written into [`buffer`](Self::buffer) visible to
    /// `next`.
    ///
    /// ```
    /// use exi::exi2::{StreamConfig, StreamReader};
    /// use exi::Step;
    /// let mut r: StreamReader = StreamReader::new(StreamConfig::new())?;
    /// r.buffer()[0] = 0x91;
    /// r.commit(1);
    /// r.end_input();
    /// assert!(matches!(r.next()?, Step::End));
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn commit(&mut self, n: usize) {
        self.reader.commit(n);
    }

    /// No more input will come.
    ///
    /// ```
    /// use exi::exi2::{StreamConfig, StreamReader};
    /// use exi::{ErrorKind, Step};
    /// let mut r: StreamReader = StreamReader::new(StreamConfig::new())?;
    /// r.feed(&[0x91, 0x00, 0x12]);                             // ends inside an item
    /// assert!(matches!(r.next()?, Step::NeedInput));
    /// r.end_input();
    /// assert_eq!(r.next().unwrap_err().kind(), ErrorKind::Truncated);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn end_input(&mut self) {
        self.reader.end_input();
    }

    /// The next event of the current or next document, `NeedInput`, or
    /// `End`.
    ///
    /// # Errors
    ///
    /// `ErrorKind::Header` when this is not an EXI 2 stream or an item
    /// is unknown, `Schema` for a grammar that is not known,
    /// `Truncated` when the input ends inside an item, and those of
    /// [`Reader::next`]. After an error, `ErrorKind::State`.
    ///
    /// ```
    /// use exi::exi2::{StreamConfig, StreamReader};
    /// use exi::{ErrorKind, Event, Step};
    /// let read = |octets: &[u8]| -> exi::Result<usize> {
    ///     let mut r: StreamReader = StreamReader::new(StreamConfig::new())?;
    ///     r.feed(octets);
    ///     r.end_input();
    ///     let mut n = 0;
    ///     while let Step::Event(..) = r.next()? { n += 1; }
    ///     Ok(n)
    /// };
    /// // <a/> with its length, 3. Then with 2 and 4.
    /// assert_eq!(read(&[0x91, 0x12, 0x03, 0x40, 0x98, 0x40])?, 4);
    /// assert_eq!(read(&[0x91, 0x12, 0x02, 0x40, 0x98, 0x40]).unwrap_err().kind(), ErrorKind::Grammar);
    /// assert_eq!(read(&[0x91, 0x12, 0x04, 0x40, 0x98, 0x40, 0]).unwrap_err().kind(), ErrorKind::Grammar);
    /// # Ok::<(), exi::Error>(())
    /// ```
    #[allow(clippy::should_implement_trait)] // events borrow the reader
    pub fn next(&mut self) -> Result<Step<'_>> {
        if let Some(status) = self.items()? {
            return Ok(match status {
                Status::NeedInput => Step::NeedInput,
                Status::End => Step::End,
            });
        }
        self.reader.next()
    }

    /// Reads the rest of the current element without returning it, as
    /// [`Reader::skip_element`].
    ///
    /// ```
    /// use exi::exi2::{StreamConfig, StreamReader};
    /// use exi::{Event, Status, Step};
    /// let mut r: StreamReader = StreamReader::new(StreamConfig::new())?;
    /// r.feed(&[0x91, 0x12, 0x03, 0x40, 0x98, 0x40]);           // <a/>
    /// r.next()?;
    /// r.next()?;
    /// assert_eq!(r.skip_element()?, Status::End);
    /// assert!(matches!(r.next()?, Step::Event(Event::EndDocument, _)));
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn skip_element(&mut self) -> Result<Status> {
        self.reader.skip_element()
    }

    /// What the documents that start after this begin with, empty at
    /// first. Change it after `EndDocument`, before the next call of
    /// [`next`](Self::next), which can start another document. It has
    /// to be what the writer used: see [`Seed`].
    ///
    /// ```
    /// use exi::exi2::{Seed, StreamConfig, StreamReader};
    /// let mut r: StreamReader = StreamReader::new(StreamConfig::new())?;
    /// *r.seed_mut() = Seed::new(256);
    /// r.seed_mut().name("message");
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn seed_mut(&mut self) -> &mut Seed {
        &mut self.reader.exi2.get_or_insert_default().seed
    }

    /// Sets the key that sensitive values are masked with, from the
    /// next document on: the one the writer has. The
    /// [module](crate::exi2) has the rules.
    ///
    /// ```
    /// use exi::exi2::{StreamConfig, StreamReader};
    /// let mut r: StreamReader = StreamReader::new(StreamConfig::new())?;
    /// r.set_sensitive_key([7; 32]);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn set_sensitive_key(&mut self, key: [u8; 32]) {
        self.reader.exi2.get_or_insert_default().masks = Some(Masks::new(key));
    }

    /// The grammar number of the current document, or of the last one
    /// between documents.
    ///
    /// ```
    /// use exi::exi2::{StreamConfig, StreamReader};
    /// let mut r: StreamReader = StreamReader::new(StreamConfig::new())?;
    /// r.feed(&[0x91, 0x12, 0x03, 0x40, 0x98, 0x40]);
    /// assert_eq!(r.grammar(), None);
    /// r.next()?;
    /// assert_eq!(r.grammar(), Some(0));
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn grammar(&self) -> Option<u32> {
        self.document.as_ref().map(|d| d.grammar)
    }

    /// The options of that document.
    ///
    /// ```
    /// use exi::exi2::{StreamConfig, StreamReader};
    /// use exi::Options;
    /// let mut r: StreamReader = StreamReader::new(StreamConfig::new())?;
    /// r.feed(&[0x91, 0x12, 0x03, 0x40, 0x98, 0x40]);
    /// r.next()?;
    /// assert_eq!(r.options(), Some(&Options::default()));
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn options(&self) -> Option<&Options> {
        self.reader.options()
    }

    /// Whether that document is XML 1.1, to be written as such.
    ///
    /// ```
    /// use exi::exi2::{StreamConfig, StreamReader};
    /// let mut r: StreamReader = StreamReader::new(StreamConfig::new())?;
    /// r.feed(&[0x91, 0x12, 0x03, 0x40, 0x98, 0x40]);
    /// r.next()?;
    /// assert!(!r.is_xml_1_1());
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn is_xml_1_1(&self) -> bool {
        self.document.as_ref().is_some_and(|d| d.xml_1_1)
    }

    /// Open elements.
    ///
    /// ```
    /// use exi::exi2::{StreamConfig, StreamReader};
    /// let mut r: StreamReader = StreamReader::new(StreamConfig::new())?;
    /// r.feed(&[0x91, 0x12, 0x03, 0x40, 0x98, 0x40]);
    /// r.next()?;
    /// r.next()?;
    /// assert_eq!(r.depth(), 1);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn depth(&self) -> u32 {
        self.reader.depth()
    }

    /// Where the next event or item starts in the stream.
    ///
    /// ```
    /// use exi::exi2::{StreamConfig, StreamReader};
    /// let mut r: StreamReader = StreamReader::new(StreamConfig::new())?;
    /// r.feed(&[0x91, 0x12, 0x03, 0x40, 0x98, 0x40]);
    /// r.next()?;
    /// assert_eq!(r.position().byte, 3);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn position(&self) -> Position {
        self.reader.position()
    }

    /// Between documents, reads items up to the start of the next one.
    /// `None` when there is a document to read.
    fn items(&mut self) -> Result<Option<Status>> {
        let r = &self.reader;
        let between = match r.phase {
            Phase::Header => true,
            Phase::Body => {
                r.queue.is_empty()
                    && r.sess.as_ref().is_some_and(|s| s.st.top == Top::Done)
            }
            Phase::End => false,
        };
        if !between || r.poisoned {
            return Ok(None);
        }
        loop {
            let r = &mut self.reader;
            if let Some(x) = &mut r.exi2 {
                x.end = None;
            }
            let pos = r.position_now();
            if self.skip > 0 {
                let n = self.skip.min(r.available() as u64);
                r.consume(n as usize);
                self.skip -= n;
            }
            if r.available() == 0 && r.ended && self.skip == 0 && self.started
            {
                return Ok(Some(Status::End));
            }
            let read = match self.skip {
                0 => self.read(),
                _ => Ok(None),
            };
            let item = match read {
                Ok(Some((item, octets))) => {
                    self.reader.consume(octets);
                    self.take(item)
                }
                Ok(None) if self.reader.ended => Err(err(
                    ErrorKind::Truncated,
                    "the stream ends inside an item",
                )),
                Ok(None) => {
                    self.reader.spill_if_full();
                    return Ok(Some(Status::NeedInput));
                }
                Err(e) => Err(e),
            };
            if item.map_err(|e| self.reader.fail(e, pos))? {
                return Ok(None);
            }
        }
    }

    /// The item at the start of the input and the octets it takes, up
    /// to the body of a document. `None` when there is too little
    /// input.
    fn read(&self) -> Result<Option<(Read, usize)>> {
        let r = &self.reader;
        let (a, b) = input_view(&r.ring, &r.spill, r.spilling, r.available());
        let mut d = BitDecoder::split(a, b, 0);
        match self.read_item(&mut d, a, b) {
            Ok(item) => {
                Ok(Some((item, d.bit_position().div_ceil(8) as usize)))
            }
            Err(e) if e.kind() == ErrorKind::Truncated => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn read_item(
        &self,
        d: &mut BitDecoder<'_>,
        a: &[u8],
        b: &[u8],
    ) -> Result<Read> {
        const S: Channel = Channel::Structure;
        let limits = &self.cfg.limits;
        let mut first = [0];
        d.octets(S, &mut first)?;
        if !self.started {
            if first != [STREAM] {
                return Err(err(ErrorKind::Header, "not an EXI 2 stream"));
            }
            return Ok(Read::Version);
        }
        // Ten octets hold 64 bits.
        Ok(match first[0] {
            item::PADDING => Read::Padding,
            item::DIGEST => {
                let mut digest = [0; 32];
                d.octets(S, &mut digest)?;
                Read::Digest(digest)
            }
            item::GRAMMAR => {
                let len = read_uint(d, S, 10)?;
                let left = limits.get_max_grammar_bytes() - self.grammar_bytes;
                if len > left {
                    return Err(err(ErrorKind::Limit, "max_grammar_bytes"));
                }
                let at = (d.bit_position() / 8) as usize;
                if len > (a.len() + b.len() - at) as u64 {
                    return Err(err(ErrorKind::Truncated, "a grammar"));
                }
                let mut file = alloc::vec![0; len as usize];
                d.octets(S, &mut file)?;
                Read::Inline(file)
            }
            tag if tag & !(item::LENGTH | item::OPTIONS) == item::DOCUMENT => {
                let end = match tag & item::LENGTH {
                    0 => None,
                    _ => {
                        let len = read_uint(d, S, 10)?;
                        let at = self.reader.pos + d.bit_position() / 8;
                        Some(at.checked_add(len).ok_or_else(|| {
                            err(ErrorKind::Limit, "a length over 64 bits")
                        })?)
                    }
                };
                let mut exi2 = Exi2::default();
                let options = match tag & item::OPTIONS {
                    0 => Options::default(),
                    _ => self.read_options(d, &mut exi2, end)?,
                };
                Read::Document { options, exi2, end }
            }
            item::SKIPPED.. => Read::Skip(read_uint(d, S, 10)?),
            _ => {
                return Err(err(ErrorKind::Header, "an unknown kind of item"));
            }
        })
    }

    /// The options and their padding, which may not pass `end`.
    fn read_options(
        &self,
        d: &mut BitDecoder<'_>,
        exi2: &mut Exi2,
        end: Option<u64>,
    ) -> Result<Options> {
        let left = |d: &BitDecoder<'_>| {
            let at = self.reader.pos + d.bit_position().div_ceil(8);
            end.map(|end| end.checked_sub(at))
        };
        let past =
            || err(ErrorKind::Grammar, "a document's options pass its length");
        let options = read_options(d, &self.cfg.limits, Some(exi2));
        let whole = end.is_some_and(|end| {
            end - self.reader.pos <= self.reader.available() as u64
        });
        let options = match options {
            Err(e) if e.kind() == ErrorKind::Truncated && whole => {
                return Err(past());
            }
            r => r?,
        };
        if left(d) == Some(None) {
            return Err(past());
        }
        let bits = (d.bit_position() % 8) as u8;
        if bits != 0 && d.nbit(Channel::Structure, 8 - bits)? != 0 {
            return Err(err(
                ErrorKind::Header,
                "padding that is not zero after the options",
            ));
        }
        Ok(options)
    }

    /// Does what an item says. True when a document starts.
    fn take(&mut self, item: Read) -> Result<bool> {
        match item {
            Read::Version => self.started = true,
            Read::Padding => {}
            Read::Skip(n) => self.skip = n,
            Read::Digest(digest) => {
                let file = self.cfg.known.get(&digest);
                self.add(file.map(GrammarFile::grammars).cloned())?;
            }
            Read::Inline(file) => {
                self.grammar_bytes += file.len() as u64;
                let set = GrammarSet::from_exig_with(&file, self.cfg.limits)
                    // Its end is not that of the stream.
                    .map_err(|e| match e.kind() {
                        ErrorKind::Truncated => {
                            err(ErrorKind::Schema, "a grammar is cut short")
                        }
                        _ => e,
                    })?;
                self.add(Some(set.into()))?;
            }
            Read::Document { options, exi2, end } => {
                return self.start(options, exi2, end);
            }
        }
        Ok(false)
    }

    fn add(
        &mut self,
        set: Option<alloc::sync::Arc<GrammarSet>>,
    ) -> Result<()> {
        // Grammar 0 does not count.
        if self.grammars.len() > self.cfg.limits.get_max_grammars() as usize {
            return Err(err(ErrorKind::Limit, "max_grammars"));
        }
        self.grammars.push(set).map(|_| ())
    }

    fn start(
        &mut self,
        options: Options,
        exi2: Exi2,
        end: Option<u64>,
    ) -> Result<bool> {
        let grammar =
            numbered(&self.grammars, exi2.grammar).ok_or_else(|| {
                err(ErrorKind::Grammar, "a grammar number not in use")
            })?;
        let r = &mut self.reader;
        let Some(grammar) = grammar else {
            if let (Some(end), true) = (end, self.cfg.skip_missing) {
                self.skip = end - r.pos;
                // It may have had sensitive values, so the next key is
                // not known.
                if let Some(x) = &mut r.exi2 {
                    x.masks = None;
                }
                if let Some(s) = &mut r.sess {
                    s.tables.masks = None;
                }
                return Ok(false);
            }
            return Err(err(
                ErrorKind::Schema,
                "a document uses a grammar that is not known",
            ));
        };
        check(&options, exi2.embed, end.is_some())?;
        check_options(&options, grammar)?;
        let last = r.sess.as_mut().and_then(|s| s.tables.masks.take());
        r.clear();
        r.cfg.grammars = grammar;
        let old = r.exi2.take().unwrap_or_default();
        r.exi2 = Some(Item {
            given: Some(options),
            end,
            // SAFETY: the reader is dropped before the grammars.
            embedded: exi2
                .embed
                .then(|| unsafe { self.grammars.all() }.collect()),
            seed: old.seed,
            masks: old.masks.or(last),
        });
        self.document = Some(exi2);
        Ok(true)
    }
}

/// Grammar `n`: `None` when the number is not in use, `Some(None)` when
/// the grammar is not known.
fn numbered(
    list: &GrammarList,
    n: u32,
) -> Option<Option<&'static Grammars<'static>>> {
    // SAFETY: only a `StreamReader` calls this, for its `reader`, which
    // is dropped before `list`.
    unsafe { list.all() }.nth(n as usize)
}

impl<const N: usize> EventSource for StreamReader<N> {
    fn next(&mut self) -> Result<Step<'_>> {
        StreamReader::next(self)
    }
}
