// src/writer/exi2.rs
//
// Writing EXI 2 streams
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! [`StreamWriter`]: the items of a stream, and which elements a
//! [`Writer`] codes as embedded fragments.

use alloc::vec::Vec;

use super::{Writer, WriterConfig, state};
use crate::coding::bits::BitEncoder;
use crate::coding::datatypes::write_uint;
use crate::coding::{Channel, Encoder, Sink};
use crate::engine::{Top, WriteCode, err};
use crate::exi2::sensitive::Masks;
use crate::exi2::{
    DocumentConfig, GrammarFile, STREAM, Seed, check, item, strings,
};
use crate::grammar::{GrammarList, Grammars, Terminal};
use crate::header::{Exi2, write_options};
use crate::tables::NameCache;
use crate::{
    Error, ErrorKind, Event, EventSink, Limits, Name, Options, OwnedName,
    Result,
};

const S: Channel = Channel::Structure;

/// The names a document embeds, each with its grammar and the grammar's
/// number.
pub(super) type Embeds<'g> = Vec<(OwnedName, u32, &'g Grammars<'g>)>;

impl<'g, K: Sink> Writer<'g, K> {
    fn allow_embedded(&mut self, embeds: Embeds<'g>) {
        self.st.allow_embedded();
        self.tables.allow_embedded();
        self.embeds = embeds;
    }

    /// If `n` is to be embedded here, writes the start of the fragment,
    /// and returns the element's production in it.
    pub(super) fn embed(
        &mut self,
        n: Name<'_>,
    ) -> Result<Option<(Terminal, WriteCode<'g>)>> {
        let found = self
            .embeds
            .iter()
            .find(|(x, ..)| x.uri == n.uri() && x.local == n.local_name());
        let Some(&(_, number, grammars)) = found else { return Ok(None) };
        let Some(fr) = self.find(Terminal::FR)? else { return Ok(None) };
        let uri = Some(n.uri());
        let Some((wild, code)) =
            self.st.wildcard(|u| self.tables.uri_str(u) == uri)?
        else {
            return Ok(None);
        };
        self.st.check_depth()?;
        self.st.begin_embedded(grammars)?;
        self.tables.begin_embedded(grammars.initial());
        self.name_cache = NameCache::new();
        let Some(production) =
            self.match_name(n.uri(), n.local_name(), true)?
        else {
            self.end_embedded()?;
            return Ok(None);
        };
        if let Some(outer) = self.st.embedded_start() {
            outer.pass_embedded(wild, code)?;
        }
        self.write_code(fr)?;
        write_uint(&mut self.enc, S, number.into())?;
        Ok(Some(production))
    }

    pub(super) fn end_embedded(&mut self) -> Result<()> {
        self.tables.end_embedded()?;
        self.name_cache = NameCache::new();
        self.st.end_embedded()
    }
}

/// Writes an EXI 2 stream ([module documentation](crate::exi2)).
///
/// Between [`start_document`](Self::start_document) and
/// [`end_document`](Self::end_document) it is an [`EventSink`] like
/// [`Writer`].
///
/// ```
/// use exi::exi2::{DocumentConfig, StreamWriter};
/// use exi::{EventSink, Options};
/// let mut w = StreamWriter::new(Vec::new())?;
/// assert_eq!(w.sink(), &[0x91]);
/// w.start_document(DocumentConfig::new(Options::default()))?;
/// w.start_element("a")?;
/// w.end_element()?;
/// w.end_document()?;
/// assert_eq!(w.into_sink(), [0x91, 0x12, 0x03, 0x40, 0x98, 0x40]);
/// # Ok::<(), exi::Error>(())
/// ```
pub struct StreamWriter<K: Sink> {
    // Freed before the grammars it refers to. The lifetime is really
    // that of `grammars`, so nothing here gives it out.
    /// The open document, or the last one: the next with the same
    /// configuration uses its writer again.
    document: Option<Document>,
    open: bool,
    grammars: GrammarList,
    sink: K,
    limits: Limits,
    seed: Seed,
    masks: Option<Masks>,
    /// The sink failed, or a document broke off after some of it was
    /// sent.
    broken: bool,
}

// SAFETY: it owns everything it points to, as `OwnedGrammars` does, so
// all of it moves together.
unsafe impl<K: Sink + Send> Send for StreamWriter<K> {}

struct Document {
    writer: Writer<'static, Vec<u8>>,
    cfg: DocumentConfig,
    /// The item's first octet, and its options.
    tag: u8,
    options: Vec<u8>,
    /// The key it started with.
    masks: Option<Masks>,
}

impl Document {
    /// What a writer needs that is new or was reset.
    fn prepare(&mut self, seed: &Seed) -> Result<()> {
        self.writer.started = true; // the item stands for the header
        let embeds = core::mem::take(&mut self.writer.embeds);
        if !embeds.is_empty() {
            self.writer.allow_embedded(embeds);
        }
        self.writer.tables.seed(seed)
    }
}

/// The largest buffer kept for the next document.
const KEEP: usize = 4096;

impl<K: Sink> StreamWriter<K> {
    /// Starts a stream: writes the version octet.
    ///
    /// ```
    /// use exi::exi2::StreamWriter;
    /// assert_eq!(StreamWriter::new(Vec::new())?.into_sink(), [0x91]);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn new(sink: K) -> Result<StreamWriter<K>> {
        let mut w = StreamWriter {
            document: None,
            open: false,
            grammars: GrammarList::new(strings()?)?,
            sink,
            limits: Limits::new(),
            seed: Seed::default(),
            masks: None,
            broken: false,
        };
        w.send(&[STREAM])?;
        Ok(w)
    }

    /// Sets the limits of the documents that follow.
    ///
    /// ```
    /// use exi::exi2::{DocumentConfig, StreamWriter};
    /// use exi::{ErrorKind, EventSink, Limits, Options};
    /// let mut w = StreamWriter::new(Vec::new())?.limits(Limits::new().max_depth(0));
    /// w.start_document(DocumentConfig::new(Options::default()))?;
    /// assert_eq!(w.start_element("a").unwrap_err().kind(), ErrorKind::Limit);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn limits(self, limits: Limits) -> StreamWriter<K> {
        StreamWriter { limits, ..self }
    }

    /// What the documents that start after this begin with, empty at
    /// first. The reader needs the same: see [`Seed`].
    ///
    /// ```
    /// use exi::exi2::{Seed, StreamWriter};
    /// let mut w = StreamWriter::new(Vec::new())?;
    /// *w.seed_mut() = Seed::new(256);
    /// w.seed_mut().name("message");
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn seed_mut(&mut self) -> &mut Seed {
        &mut self.seed
    }

    /// Sets the key that sensitive values are masked with, from the
    /// next document on. Each direction of a connection needs one of
    /// its own, never used before. The [module](crate::exi2) has the
    /// rules.
    ///
    /// ```
    /// use exi::exi2::StreamWriter;
    /// let mut w = StreamWriter::new(Vec::new())?;
    /// w.set_sensitive_key([7; 32]);
    /// assert_eq!(w.sink(), &[0x91]);                       // it is not sent
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn set_sensitive_key(&mut self, key: [u8; 32]) {
        self.masks = Some(Masks::new(key));
    }

    /// Sends a grammar and returns its number.
    ///
    /// ```
    /// use exi::exi2::{GrammarFile, StreamWriter};
    /// let file = GrammarFile::new(include_bytes!("../../fixtures/exi2-stream/reading.exig"))?;
    /// let mut w = StreamWriter::new(Vec::new())?;
    /// assert_eq!(w.grammar(&file)?, 1);
    /// assert_eq!(w.grammar(&file)?, 2);
    /// assert_eq!(w.sink()[1], 0x02);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn grammar(&mut self, file: &GrammarFile) -> Result<u32> {
        self.item(item::GRAMMAR, &[file.octets()])?;
        self.grammars.push(Some(file.grammars().clone()))
    }

    /// Names a grammar by its digest, for a peer known to have it, and
    /// returns its number.
    ///
    /// ```
    /// use exi::exi2::{GrammarFile, StreamWriter};
    /// let file = GrammarFile::new(include_bytes!("../../fixtures/exi2-stream/reading.exig"))?;
    /// let mut w = StreamWriter::new(Vec::new())?;
    /// assert_eq!(w.grammar_by_digest(&file)?, 1);
    /// assert_eq!(w.sink()[2..], *file.digest());
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn grammar_by_digest(&mut self, file: &GrammarFile) -> Result<u32> {
        self.between()?;
        self.send(&[item::DIGEST])?;
        self.send(file.digest())?;
        self.grammars.push(Some(file.grammars().clone()))
    }

    /// Sends an octet that means nothing, to keep a connection open.
    ///
    /// ```
    /// use exi::exi2::StreamWriter;
    /// let mut w = StreamWriter::new(Vec::new())?;
    /// w.padding()?;
    /// assert_eq!(w.into_sink(), [0x91, 0x00]);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn padding(&mut self) -> Result<()> {
        self.between()?;
        self.send(&[item::PADDING])
    }

    /// Starts a document. Its events follow, without `StartDocument`
    /// or with it.
    ///
    /// # Errors
    ///
    /// `ErrorKind::Arg` for a grammar number not in use or options with
    /// a `schemaId`, `Limit` when the [`Seed`] is over one,
    /// `Unsupported` as the [module](crate::exi2) says,
    /// and `State` inside another document. Nothing is written.
    ///
    /// ```
    /// use exi::exi2::{DocumentConfig, StreamWriter};
    /// use exi::{ErrorKind, Options};
    /// let mut w = StreamWriter::new(Vec::new())?;
    /// let cfg = DocumentConfig::new(Options::default());
    /// w.start_document(cfg.clone())?;
    /// assert_eq!(w.start_document(cfg).unwrap_err().kind(), ErrorKind::State);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn start_document(&mut self, cfg: DocumentConfig) -> Result<()> {
        self.between()?;
        let same =
            |d: &Document| d.cfg == cfg && d.writer.cfg.limits == self.limits;
        if !self.document.as_ref().is_some_and(same) {
            self.document = Some(self.make(cfg)?);
        }
        let Some(d) = &mut self.document else { return Ok(()) };
        if let Err(e) = d.prepare(&self.seed) {
            self.document = None;
            return Err(e);
        }
        d.masks = self.masks.take();
        d.writer.tables.masks = d.masks.clone();
        if d.cfg.streamed {
            let start = [&[d.tag], &d.options[..]].concat();
            self.send(&start)?;
        }
        self.open = true;
        Ok(())
    }

    fn make(&self, cfg: DocumentConfig) -> Result<Document> {
        let embed = !cfg.embed.is_empty();
        check(&cfg.options, embed, !cfg.streamed)?;
        let numbered = |n: u32| {
            // SAFETY: `document` is dropped before `grammars`.
            let mut all = unsafe { self.grammars.all() };
            all.nth(n as usize).flatten().ok_or_else(|| {
                err(ErrorKind::Arg, "a grammar number not in use")
            })
        };
        let grammars = numbered(cfg.grammar)?;
        let embeds = cfg
            .embed
            .iter()
            .map(|(name, n)| Ok((name.clone(), *n, numbered(*n)?)))
            .collect::<Result<Embeds<'static>>>()?;
        let exi2 = Exi2 { grammar: cfg.grammar, xml_1_1: cfg.xml_1_1, embed };
        let mut tag = item::DOCUMENT;
        let mut options = Vec::new();
        if cfg.options != Options::default() || exi2 != Exi2::default() {
            tag |= item::OPTIONS;
            let mut e = BitEncoder::new(Vec::new());
            write_options(&mut e, &cfg.options, Some(&exi2))?;
            options = e.into_sink();
        }
        if !cfg.streamed {
            tag |= item::LENGTH;
        }
        let config = WriterConfig::new(cfg.options.clone(), grammars)
            .limits(self.limits);
        let mut writer = Writer::new(Vec::new(), config)?;
        writer.embeds = embeds;
        Ok(Document { writer, cfg, tag, options, masks: None })
    }

    /// Ends the document and sends what is left of it.
    ///
    /// ```
    /// use exi::exi2::{DocumentConfig, StreamWriter};
    /// use exi::{EventSink, Options};
    /// let mut w = StreamWriter::new(Vec::new())?;
    /// w.start_document(DocumentConfig::new(Options::default()))?;
    /// w.start_element("a")?;
    /// assert_eq!(w.sink().len(), 1);                       // not sent yet
    /// w.end_element()?;
    /// w.end_document()?;
    /// assert_eq!(w.sink().len(), 6);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn end_document(&mut self) -> Result<()> {
        self.event(&Event::EndDocument)
    }

    /// Gives up the document, for example when a strict grammar has no
    /// place for something in it. None of it is sent.
    ///
    /// # Errors
    ///
    /// `ErrorKind::State` when no document is open, or when it is
    /// [`streamed`](DocumentConfig::streamed): the stream cannot go on.
    ///
    /// ```
    /// use exi::exi2::{DocumentConfig, StreamWriter};
    /// use exi::{EventSink, Options};
    /// let mut w = StreamWriter::new(Vec::new())?;
    /// w.start_document(DocumentConfig::new(Options::default()))?;
    /// w.start_element("a")?;
    /// w.cancel_document()?;
    /// assert_eq!(w.sink(), &[0x91]);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn cancel_document(&mut self) -> Result<()> {
        let d = self.document.as_mut().filter(|_| self.open);
        let d = d.ok_or_else(no_document)?;
        self.open = false;
        self.broken |= d.cfg.streamed;
        d.writer.reset(Vec::new());
        self.masks = self.masks.take().or(d.masks.take());
        self.usable()
    }

    /// The sink. A document with its length is not in it before
    /// [`end_document`](Self::end_document).
    ///
    /// ```
    /// use exi::exi2::StreamWriter;
    /// assert_eq!(StreamWriter::new(Vec::new())?.sink().len(), 1);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn sink(&self) -> &K {
        &self.sink
    }

    /// The sink, to take out what was sent. What the application writes
    /// to it becomes part of the stream.
    ///
    /// ```
    /// use exi::exi2::StreamWriter;
    /// let mut w = StreamWriter::new(Vec::new())?;
    /// let message = std::mem::take(w.sink_mut());
    /// assert_eq!(message, [0x91]);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn sink_mut(&mut self) -> &mut K {
        &mut self.sink
    }

    /// Ends the stream. A document that is open is lost.
    ///
    /// ```
    /// use exi::exi2::StreamWriter;
    /// assert_eq!(StreamWriter::new(Vec::new())?.into_sink(), [0x91]);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn into_sink(self) -> K {
        self.sink
    }

    fn usable(&self) -> Result<()> {
        if self.broken {
            return Err(state("the stream broke off after an earlier error"));
        }
        Ok(())
    }

    fn between(&self) -> Result<()> {
        self.usable()?;
        if self.open {
            return Err(state("a document is open"));
        }
        Ok(())
    }

    fn send(&mut self, octets: &[u8]) -> Result<()> {
        let r = self.sink.write(octets);
        self.broken |= r.is_err();
        r
    }

    /// An item with its length.
    fn item(&mut self, tag: u8, parts: &[&[u8]]) -> Result<()> {
        self.between()?;
        let len: usize = parts.iter().map(|p| p.len()).sum();
        let mut e = BitEncoder::new(Vec::with_capacity(11));
        e.octets(S, &[tag])?;
        write_uint(&mut e, S, len as u64)?;
        self.send(&e.into_sink())?;
        parts.iter().try_for_each(|p| self.send(p))
    }
}

fn no_document() -> Error {
    state("no document is open")
}

impl<K: Sink> EventSink for StreamWriter<K> {
    fn event(&mut self, ev: &Event<'_>) -> Result<()> {
        self.usable()?;
        let d = self.document.as_mut().filter(|_| self.open);
        let d = d.ok_or_else(no_document)?;
        if matches!(ev, Event::StartDocument) && d.writer.events == 0 {
            return Ok(());
        }
        d.writer.event(ev)?;
        let done = d.writer.st.top == Top::Done;
        if !done && !d.cfg.streamed {
            return Ok(());
        }
        let mut body = match done {
            true => {
                let last = d.writer.tables.masks.take();
                self.masks = self.masks.take().or(last);
                // Lets go of the document's strings too.
                d.writer.reset(Vec::new())
            }
            false => core::mem::take(d.writer.sink_mut()),
        };
        self.open = !done;
        if d.cfg.streamed {
            if !body.is_empty() {
                self.send(&body)?;
            }
            return Ok(());
        }
        let (tag, options) = (d.tag, core::mem::take(&mut d.options));
        let sent = self.item(tag, &[&options, &body]);
        if let Some(d) = &mut self.document {
            d.options = options;
            if body.capacity() <= KEEP {
                body.clear();
                *d.writer.sink_mut() = body;
            }
        }
        sent
    }
}
