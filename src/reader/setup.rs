// src/reader/setup.rs
//
// The EXI reader, making it and starting again
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use alloc::collections::VecDeque;
use alloc::string::String;

use super::ReaderConfig;
use super::delivery::Out;
use super::input::Spill;
use super::session::Session;
use crate::Result;
#[cfg(feature = "compression")]
use crate::coding::block::BlockRead;
use crate::engine::Decoded;
use crate::event::EventMeta;
use crate::grammar::Grammars;
use crate::input::InputRing;

/// A reader with an input ring of `N` octets (a power of two, at least
/// 64).
///
/// Setup used by the examples: global tables, schema-less grammars, and
/// options agreed out of band (byte-aligned), so each stream starts
/// with the bare header `0x80`.
///
/// ```
/// use exi::{Reader, ReaderConfig, Step, OwnedEvent, OwnedName, OwnedValue, Options, Coding};
/// use exi::grammar::GrammarSet;
/// use exi::strings::{GlobalStrings, GlobalConfig};
/// let strings = GlobalStrings::new(GlobalConfig::new())?;
/// let set = GrammarSet::schemaless();
/// let grammars = set.attach(&strings)?;
/// let byte = Options::builder().coding(Coding::ByteAligned).build()?;
/// let mut r: Reader = Reader::new(ReaderConfig::new(&grammars).options(byte))?;
/// // <a>hi</a>: SE(*) with URI 1 ("" hit), local miss "a"; CH as 0.3; "hi" literal; EE 0.
/// r.feed(&[0x80, 0x01, 0x02, b'a', 0x03, 0x04, b'h', b'i', 0x00]);
/// r.end_input();
/// let mut events = Vec::new();
/// loop {
///     match r.next()? {
///         Step::Event(e, _) => events.push(e.to_owned()),
///         Step::NeedInput => unreachable!("all input was given"),
///         Step::End => break,
///     }
/// }
/// let a = OwnedName::new("", "a");
/// assert_eq!(events, [
///     OwnedEvent::StartDocument,
///     OwnedEvent::StartElement(a.clone()),
///     OwnedEvent::Characters(OwnedValue::Str("hi".into())),
///     OwnedEvent::EndElement(a),
///     OwnedEvent::EndDocument,
/// ]);
/// assert!(matches!(r.next()?, Step::End));          // End again: nothing more
/// # Ok::<(), exi::Error>(())
/// ```
///
/// Learned grammars: `<r><a/><a/></r>`. The second `a` is a hit in the
/// local-name table and uses the production `r` learned for it; `a`
/// learned its EE.
///
/// ```
/// # use exi::{Reader, ReaderConfig, Step, Options, Coding, Event};
/// # use exi::grammar::GrammarSet;
/// # use exi::strings::{GlobalStrings, GlobalConfig};
/// # let strings = GlobalStrings::new(GlobalConfig::new())?;
/// # let set = GrammarSet::schemaless();
/// # let grammars = set.attach(&strings)?;
/// # let byte = Options::builder().coding(Coding::ByteAligned).build()?;
/// let mut r: Reader = Reader::new(ReaderConfig::new(&grammars).options(byte))?;
/// r.feed(&[0x80, 0x01, 0x02, b'r', 0x02, 0x01, 0x02, b'a', 0x00,
///          0x01, 0x00, 0x01, 0x00, 0x01, 0x00, 0x01]);
/// r.end_input();
/// let mut names = Vec::new();
/// while let Step::Event(e, meta) = r.next()? {
///     if let Event::StartElement(n) = e { names.push((n.local_name().to_owned(), n.id(), meta.depth)); }
/// }
/// assert_eq!(names, [
///     ("r".into(), Some(exi::NameId { uri: 0, local: 0 }), 1),
///     ("a".into(), Some(exi::NameId { uri: 0, local: 1 }), 2),
///     ("a".into(), Some(exi::NameId { uri: 0, local: 1 }), 2),
/// ]);
/// # Ok::<(), exi::Error>(())
/// ```
///
/// Input in pieces: every split point gives the same events, with
/// `NeedInput` between.
///
/// ```
/// # use exi::{Reader, ReaderConfig, Step, Options, Coding};
/// # use exi::grammar::GrammarSet;
/// # use exi::strings::{GlobalStrings, GlobalConfig};
/// # let strings = GlobalStrings::new(GlobalConfig::new())?;
/// # let set = GrammarSet::schemaless();
/// # let grammars = set.attach(&strings)?;
/// # let byte = Options::builder().coding(Coding::ByteAligned).build()?;
/// let stream = [0x80, 0x01, 0x02, b'a', 0x03, 0x04, b'h', b'i', 0x00];
/// let read = |chunks: &[&[u8]]| -> exi::Result<Vec<exi::OwnedEvent>> {
///     let mut r: Reader = Reader::new(ReaderConfig::new(&grammars).options(byte.clone()))?;
///     let mut out = Vec::new();
///     for (i, c) in chunks.iter().enumerate() {
///         assert_eq!(r.feed(c), c.len());
///         if i + 1 == chunks.len() { r.end_input(); }
///         loop {
///             match r.next()? {
///                 Step::Event(e, _) => out.push(e.to_owned()),
///                 Step::NeedInput | Step::End => break,
///             }
///         }
///     }
///     Ok(out)
/// };
/// let whole = read(&[&stream])?;
/// for cut in 1..stream.len() {
///     assert_eq!(read(&[&stream[..cut], &stream[cut..]])?, whole, "cut at {cut}");
/// }
/// let bytes: Vec<&[u8]> = stream.iter().map(core::slice::from_ref).collect();
/// assert_eq!(read(&bytes)?, whole);                       // one octet at a time
/// # Ok::<(), exi::Error>(())
/// ```
///
/// Errors: truncated input, an out-of-range value, poisoning, missing
/// options, and a limit.
///
/// ```
/// # use exi::{Reader, ReaderConfig, Step, Options, Coding, ErrorKind, Limits};
/// # use exi::grammar::GrammarSet;
/// # use exi::strings::{GlobalStrings, GlobalConfig};
/// # let strings = GlobalStrings::new(GlobalConfig::new())?;
/// # let set = GrammarSet::schemaless();
/// # let grammars = set.attach(&strings)?;
/// # let byte = Options::builder().coding(Coding::ByteAligned).build()?;
/// let run = |cfg: ReaderConfig<'_>, input: &[u8]| -> exi::Result<()> {
///     let mut r: Reader = Reader::new(cfg)?;
///     r.feed(input);
///     r.end_input();
///     loop { if let Step::End = r.next()? { return Ok(()); } }
/// };
/// let cfg = || ReaderConfig::new(&grammars).options(byte.clone());
/// assert_eq!(run(cfg(), &[0x80, 0x01, 0x02, b'a']).unwrap_err().kind(), ErrorKind::Truncated);
/// assert_eq!(run(cfg(), &[0x80, 0x04]).unwrap_err().kind(), ErrorKind::Grammar);  // URI 4 of 2 bits
/// assert_eq!(run(ReaderConfig::new(&grammars), &[0x80]).unwrap_err().kind(), ErrorKind::Header);
/// let shallow = cfg().limits(Limits::new().max_depth(1));
/// // <r><a/></r> needs depth 2.
/// let nested = [0x80, 0x01, 0x02, b'r', 0x02, 0x01, 0x02, b'a', 0x00, 0x00];
/// assert_eq!(run(shallow, &nested).unwrap_err().kind(), ErrorKind::Limit);
///
/// let mut r: Reader = Reader::new(cfg())?;
/// r.feed(&[0x80, 0x04]);
/// r.end_input();
/// let _ = r.next();                                        // SD
/// assert_eq!(r.next().unwrap_err().kind(), ErrorKind::Grammar);
/// assert_eq!(r.next().unwrap_err().kind(), ErrorKind::State);   // poisoned
/// # Ok::<(), exi::Error>(())
/// ```
///
/// Options in the header govern; the stream below says byte-aligned in
/// its own header.
///
/// ```
/// # use exi::{Reader, ReaderConfig, Step, Coding};
/// # use exi::grammar::GrammarSet;
/// # use exi::strings::{GlobalStrings, GlobalConfig};
/// # let strings = GlobalStrings::new(GlobalConfig::new())?;
/// # let set = GrammarSet::schemaless();
/// # let grammars = set.attach(&strings)?;
/// let mut r: Reader = Reader::new(ReaderConfig::new(&grammars))?;
/// r.feed(&[0xA0, 0x00, 0x4A, 0x01, 0x02, b'a', 0x00]);
/// r.end_input();
/// assert!(r.options().is_none());                          // the header is not read yet
/// assert!(matches!(r.next()?, Step::Event(exi::Event::StartDocument, _)));
/// assert_eq!(r.options().unwrap().coding(), Coding::ByteAligned);
/// # Ok::<(), exi::Error>(())
/// ```
///
/// A ring size that is not a power of two does not compile:
///
/// ```compile_fail
/// # use exi::grammar::GrammarSet;
/// # use exi::strings::{GlobalStrings, GlobalConfig};
/// # let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
/// # let set = GrammarSet::schemaless();
/// # let grammars = set.attach(&strings).unwrap();
/// let r: exi::Reader<'_, 100> = exi::Reader::new(exi::ReaderConfig::new(&grammars)).unwrap();
/// ```
pub struct Reader<'g, const N: usize = 4096> {
    pub(super) ring: InputRing<N>,
    pub(super) cfg: ReaderConfig<'g>,
    /// Input that did not fit the ring while one event was incomplete:
    /// decoding reads from here until it is used up, and new input is
    /// added here meanwhile.
    pub(super) spill: Spill,
    pub(super) spilling: bool,
    pub(super) ended: bool,
    pub(super) poisoned: bool,
    pub(super) phase: Phase,
    pub(super) sess: Option<Session<'g>>,
    /// Memory of the last stream's tables.
    pub(super) spare: crate::tables::Partitions,
    pub(super) dec: Decoded,
    pub(super) out: Out,
    /// Octets consumed and fed since the reader started (frame ends use
    /// the same count).
    pub(super) pos: u64,
    /// Bits already read of the first unconsumed octet: 0 unless the
    /// body is bit-packed.
    pub(super) bit: u8,
    pub(super) fed: u64,
    pub(super) frame_ends: VecDeque<u64>,
    pub(super) events: u64,
    pub(super) depth_out: u32,
    pub(super) skip_to: Option<u32>,
    /// Decoded events not yet returned.
    pub(super) queue: VecDeque<(Out, EventMeta)>,
    /// Literal strings referenced by queued `OutVal::Lit` events,
    /// cleared whenever `queue` empties.
    pub(super) str_buf: String,
    /// Pre-compression and compression: the block being read, and how
    /// many events at the front of the queue belong to blocks whose
    /// values are all read.
    #[cfg(feature = "compression")]
    pub(super) block: Option<BlockRead>,
    #[cfg(feature = "compression")]
    pub(super) released: usize,
    /// An SE is waiting for its NS events; it is at `collect_at` in the
    /// queue.
    pub(super) collecting: bool,
    pub(super) collect_at: usize,
    /// SC started while `collecting` still held the enclosing SE (and
    /// any NS events) in `queue`; resolve those from the saved outer
    /// partition until `Out::SC` is popped.
    pub(super) sc_collect: bool,
    /// Self-contained elements: the next SE repeats the element (not
    /// returned); the next ED ends its fragment (not returned); the
    /// event just decoded is not returned.
    pub(super) sc_se: bool,
    pub(super) sc_ed: bool,
    pub(super) suppress: bool,
    /// Reading the documents of an EXI 2 stream.
    #[cfg(feature = "exi2")]
    pub(super) exi2: Option<super::exi2::Item<'g>>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Header,
    Body,
    /// After ED of the last stream.
    End,
}

impl<'g, const N: usize> Reader<'g, N> {
    /// # Errors
    ///
    /// `ErrorKind::Arg` when the configuration is inconsistent:
    /// `Frames` with out-of-band options that do not set `fragment` and
    /// byte alignment.
    ///
    /// ```
    /// use exi::{Coding, ErrorKind, Options, Reader, ReaderConfig, Sequence};
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let grammars = set.attach(&strings)?;
    /// let small = Reader::<64>::new(ReaderConfig::new(&grammars))?;   // a 64-octet ring
    /// let usual: Reader = Reader::new(ReaderConfig::new(&grammars))?; // 4096 octets
    /// assert_eq!((small.depth(), usual.depth()), (0, 0));
    ///
    /// let frag = Options::builder().coding(Coding::ByteAligned).fragment(true).build()?;
    /// let frames = ReaderConfig::new(&grammars).sequence(Sequence::Frames);
    /// assert!(Reader::<64>::new(frames.clone().options(frag)).is_ok());
    /// let bits = Options::builder().fragment(true).build()?;              // bit-packed
    /// assert_eq!(Reader::<64>::new(frames.options(bits)).err().unwrap().kind(), ErrorKind::Arg);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn new(cfg: ReaderConfig<'g>) -> Result<Self> {
        let () = InputRing::<N>::VALID;
        if let Some(opts) = &cfg.options {
            cfg.sequence.check_options(opts)?;
        }
        Ok(Reader {
            ring: InputRing::new(),
            cfg,
            spill: Spill::default(),
            spilling: false,
            ended: false,
            poisoned: false,
            phase: Phase::Header,
            sess: None,
            spare: Default::default(),
            dec: Decoded::default(),
            out: Out::None,
            pos: 0,
            bit: 0,
            fed: 0,
            frame_ends: VecDeque::new(),
            events: 0,
            depth_out: 0,
            skip_to: None,
            queue: VecDeque::new(),
            str_buf: String::new(),
            #[cfg(feature = "compression")]
            block: None,
            #[cfg(feature = "compression")]
            released: 0,
            collecting: false,
            collect_at: 0,
            sc_collect: false,
            sc_se: false,
            sc_ed: false,
            suppress: false,
            #[cfg(feature = "exi2")]
            exi2: None,
        })
    }

    /// Starts a new stream with the same configuration, keeping
    /// allocations: for servers that read many short streams. Clears a
    /// poisoned state.
    ///
    /// ```
    /// use exi::{Coding, ErrorKind, Options, Reader, ReaderConfig, Step};
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let grammars = set.attach(&strings)?;
    /// let byte = Options::builder().coding(Coding::ByteAligned).build()?;
    /// let mut r: Reader = Reader::new(ReaderConfig::new(&grammars).options(byte))?;
    /// r.feed(&[0x80, 0x04]);                                   // a URI that does not exist
    /// r.end_input();
    /// r.next()?;
    /// assert_eq!(r.next().unwrap_err().kind(), ErrorKind::Grammar);
    /// assert_eq!(r.next().unwrap_err().kind(), ErrorKind::State);
    /// r.reset();
    /// r.feed(&[0x80, 0x01, 0x02, b'a', 0x00]);
    /// r.end_input();
    /// let mut n = 0;
    /// while let Step::Event(..) = r.next()? { n += 1; }
    /// assert_eq!(n, 4);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn reset(&mut self) {
        self.ring.clear();
        self.spill.clear();
        self.spilling = false;
        self.ended = false;
        self.pos = 0;
        self.fed = 0;
        self.frame_ends.clear();
        self.events = 0;
        self.clear();
    }

    /// Forgets the stream being read, and keeps its input and where
    /// that is.
    pub(super) fn clear(&mut self) {
        self.poisoned = false;
        self.phase = Phase::Header;
        if let Some(mut old) = self.sess.take() {
            self.spare = old.tables.take_spare();
        }
        self.dec.clear();
        self.out = Out::None;
        self.bit = 0;
        self.depth_out = 0;
        self.skip_to = None;
        self.queue.clear();
        self.str_buf.clear();
        #[cfg(feature = "compression")]
        {
            self.block = None;
            self.released = 0;
        }
        self.collecting = false;
        self.sc_collect = false;
        self.collect_at = 0;
        self.sc_se = false;
        self.sc_ed = false;
        self.suppress = false;
    }

    /// Starts a new stream with `grammars`, keeping the rest of the
    /// configuration and allocations. Clears a poisoned state.
    ///
    /// ```
    /// use exi::{Coding, EventSink, Header, Options, OwnedEvent, OwnedName, Reader, ReaderConfig, Writer, WriterConfig};
    /// use exi::grammar::{GrammarSet, informed::Prod};
    /// # use exi::{strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// let schemaless = GrammarSet::schemaless();
    /// let mut b = GrammarSet::builder();
    /// let empty = b.complex_type(None, vec![vec![Prod::EE]]);
    /// let ping = b.element(OwnedName::new("", "ping"), empty, false);
    /// b.global(ping);
    /// let informed = b.build()?;
    /// let (g_less, g_inf) = (schemaless.attach(&strings)?, informed.attach(&strings)?);
    ///
    /// let strict = Options::builder().coding(Coding::ByteAligned).strict(true).build()?;
    /// let mut w = Writer::new(Vec::new(), WriterConfig::new(strict, &g_inf).header(Header::WithOptions { cookie: false }))?;
    /// w.start_element("ping")?;
    /// w.end_element()?;
    /// w.end_document()?;
    /// let strict_bytes = w.into_sink();
    ///
    /// let mut r = Reader::<64>::new(ReaderConfig::new(&g_less))?;
    /// let mut events: Vec<OwnedEvent> = Vec::new();
    /// r.decode_all(&[0xA0, 0x00, 0x4A, 0x01, 0x02, b'a', 0x00], &mut events)?;
    /// assert_eq!(events.len(), 4);
    ///
    /// r.reset_with_grammars(&g_inf);
    /// events.clear();
    /// r.decode_all(&strict_bytes, &mut events)?;
    /// assert!(matches!(&events[1], OwnedEvent::StartElement(n) if n.as_name().local_name() == "ping"));
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn reset_with_grammars(&mut self, grammars: &'g Grammars<'g>) {
        self.cfg.grammars = grammars;
        self.reset();
    }
}
