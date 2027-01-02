// src/writer/setup.rs
//
// The EXI writer, making it and starting again
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use alloc::string::String;
use alloc::vec::Vec;

use super::canonical::{CText, CanonicalElement};
use super::output::FrameSink;
use super::{Deviations, WriterConfig};
use crate::coding::Sink;
use crate::coding::body::BodyEncoder;
use crate::engine::{self, Prepared, State, check_options, err};
use crate::event::Event;
use crate::grammar::Grammars;
use crate::grammar::informed::SimpleTypeId;
use crate::header::Header;
use crate::name::OwnedName;
use crate::stream::EventSink;
use crate::tables::{NameCache, SessionTables};
use crate::value::OwnedValue;
use crate::{Coding, ErrorKind, Name, NameId, Result, Value};

/// Writes one EXI stream (or a sequence of frames) to a sink.
///
/// Setup used by the examples: schema-less grammars, byte-aligned
/// options agreed out of band, so the header is the single octet
/// `0x80`.
///
/// ```
/// use exi::{Writer, WriterConfig, Options, Coding, Header, EventSink};
/// use exi::grammar::GrammarSet;
/// use exi::strings::{GlobalStrings, GlobalConfig};
/// let strings = GlobalStrings::new(GlobalConfig::new())?;
/// let set = GrammarSet::schemaless();
/// let grammars = set.attach(&strings)?;
/// let byte = Options::builder().coding(Coding::ByteAligned).build()?;
/// let cfg = || WriterConfig::new(byte.clone(), &grammars).header(Header::Bare { cookie: false });
///
/// let mut w = Writer::new(Vec::new(), cfg())?;
/// w.start_element("a")?;
/// w.end_element()?;
/// w.end_document()?;
/// assert_eq!(w.into_sink(), [0x80, 0x01, 0x02, b'a', 0x00]);
///
/// // <a>hi</a>
/// let mut w = Writer::new(Vec::new(), cfg())?;
/// w.start_element("a")?;
/// w.text("hi")?;
/// w.end_element()?;
/// w.end_document()?;
/// assert_eq!(w.into_sink(), [0x80, 0x01, 0x02, b'a', 0x03, 0x04, b'h', b'i', 0x00]);
///
/// // <r><a>x</a><a>x</a></r>: the second "x" is a local hit; the second <a> uses the
/// // productions r and a learned the first time.
/// let mut w = Writer::new(Vec::new(), cfg())?;
/// w.start_element("r")?;
/// for _ in 0..2 { w.start_element("a")?; w.text("x")?; w.end_element()?; }
/// w.end_element()?;
/// w.end_document()?;
/// assert_eq!(w.into_sink(), [0x80, 0x01, 0x02, b'r', 0x02, 0x01, 0x02, b'a', 0x03, 0x03, b'x', 0x00,
///                            0x01, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01]);
/// # Ok::<(), exi::Error>(())
/// ```
///
/// Order and state errors poison the writer.
///
/// ```
/// # use exi::{Writer, WriterConfig, Options, Coding, Header, EventSink, ErrorKind, Limits};
/// # use exi::grammar::GrammarSet;
/// # use exi::strings::{GlobalStrings, GlobalConfig};
/// # let strings = GlobalStrings::new(GlobalConfig::new())?;
/// # let set = GrammarSet::schemaless();
/// # let grammars = set.attach(&strings)?;
/// # let byte = Options::builder().coding(Coding::ByteAligned).build()?;
/// # let cfg = || WriterConfig::new(byte.clone(), &grammars).header(Header::Bare { cookie: false });
/// let mut w = Writer::new(Vec::new(), cfg())?;
/// assert_eq!(w.end_element().unwrap_err().kind(), ErrorKind::State);   // nothing open
/// assert_eq!(w.start_element("a").unwrap_err().kind(), ErrorKind::State); // poisoned
///
/// let mut w = Writer::new(Vec::new(), cfg())?;
/// w.start_element("a")?;
/// assert_eq!(w.end_document().unwrap_err().kind(), ErrorKind::State);  // <a> still open
///
/// let mut w = Writer::new(Vec::new(), cfg())?;
/// w.start_element("a")?;
/// w.end_element()?;
/// assert_eq!(w.start_element("b").unwrap_err().kind(), ErrorKind::State); // a second root
///
/// let mut w = Writer::new(Vec::new(), cfg())?;
/// w.start_element("a")?;
/// w.text("x")?;
/// assert_eq!(w.attribute("late", "1").unwrap_err().kind(), ErrorKind::State); // after content
///
/// let mut w = Writer::new(Vec::new(), cfg().limits(Limits::new().max_depth(1)))?;
/// w.start_element("a")?;
/// assert_eq!(w.start_element("b").unwrap_err().kind(), ErrorKind::Limit);
///
/// let mut buf = [0u8; 2];
/// let mut w = Writer::new(exi::coding::SliceSink::new(&mut buf), cfg())?;
/// assert_eq!(w.start_element("long-name").unwrap_err().kind(), ErrorKind::BufferFull);
/// # Ok::<(), exi::Error>(())
/// ```
///
/// Events the options do not keep are dropped.
///
/// ```
/// # use exi::{Writer, WriterConfig, Options, Coding, Header, EventSink};
/// # use exi::grammar::GrammarSet;
/// # use exi::strings::{GlobalStrings, GlobalConfig};
/// # let strings = GlobalStrings::new(GlobalConfig::new())?;
/// # let set = GrammarSet::schemaless();
/// # let grammars = set.attach(&strings)?;
/// # let byte = Options::builder().coding(Coding::ByteAligned).build()?;
/// # let cfg = || WriterConfig::new(byte.clone(), &grammars).header(Header::Bare { cookie: false });
/// let mut w = Writer::new(Vec::new(), cfg())?;
/// w.start_element("a")?;
/// w.comment("dropped")?;
/// w.processing_instruction("dropped", "")?;
/// w.namespace("p", "urn:x")?;
/// w.end_element()?;
/// w.end_document()?;
/// assert_eq!(w.into_sink(), [0x80, 0x01, 0x02, b'a', 0x00]);
/// # Ok::<(), exi::Error>(())
/// ```
///
/// Strict schema-informed: `<reading
/// unit="C"><temp>21</temp></reading>` (the grammar of [`GrammarBuilder`](crate::grammar::informed::GrammarBuilder)'s example). Every code
/// has one alternative except DocContent's, so only values take octets.
/// A refused event changes nothing.
///
/// ```
/// use exi::{Writer, WriterConfig, Options, Coding, Header, EventSink, ErrorKind, OwnedName};
/// use exi::grammar::{GrammarSet, informed::{Prod, Representation, IntegerRep}};
/// use exi::strings::{GlobalStrings, GlobalConfig};
/// const NS: &str = "urn:example:sensor:1";
/// let mut b = GrammarSet::builder();
/// let int = b.simple_type(None, Representation::Integer(IntegerRep::Signed));
/// let string = b.simple_type(None, Representation::String { charset: None });
/// let temp_type = b.simple_content_type(None, int);
/// let temp = b.element(OwnedName::new(NS, "temp"), temp_type, false);
/// let reading_type = b.complex_type(None, vec![
///     vec![Prod::At { name: OwnedName::new("", "unit"), ty: string, next: 1 }],
///     vec![Prod::Se { element: temp, next: 2 }],
///     vec![Prod::EE],
/// ]);
/// let reading = b.element(OwnedName::new(NS, "reading"), reading_type, false);
/// b.global(reading);
/// let set = b.build()?;
/// let strings = GlobalStrings::new(GlobalConfig::new())?;
/// let grammars = set.attach(&strings)?;
/// let strict = Options::builder().coding(Coding::ByteAligned).strict(true).build()?;
/// let mut w = Writer::new(Vec::new(), WriterConfig::new(strict, &grammars).header(Header::Bare { cookie: false }))?;
/// w.start_element((NS, "reading"))?;
/// let err = w.start_element(("urn:other", "x")).unwrap_err();     // undeclared
/// assert!(err.kind() == ErrorKind::Unencodable && !err.is_fatal());
/// let err = w.start_element((NS, "temp")).unwrap_err();            // unit must come first
/// assert_eq!(err.kind(), ErrorKind::Unencodable);
/// w.attribute("unit", "C")?;
/// w.start_element((NS, "temp"))?;
/// assert_eq!(w.text("warm").unwrap_err().kind(), ErrorKind::Unencodable);  // not an integer
/// w.text("21")?;                                                    // text parsed as the type
/// w.end_element()?;
/// w.end_element()?;
/// w.end_document()?;
/// // DocContent SE(reading) 0 of 2; "C" literal 3, 'C'; 21 as sign 0, magnitude 21.
/// assert_eq!(w.into_sink(), [0x80, 0x00, 0x03, b'C', 0x00, 0x15]);
/// # Ok::<(), exi::Error>(())
/// ```
///
/// Values and attributes strict grammars refuse, and a namespace
/// declared too late.
///
/// ```
/// # #[cfg(feature = "xsd")] {
/// use exi::{Coding, ErrorKind, EventSink, Options, Preserve, Writer, WriterConfig};
/// use exi::grammar::GrammarSet;
/// # use exi::strings::{GlobalConfig, GlobalStrings};
/// const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
/// let set = GrammarSet::from_xsd(br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
///   <xs:complexType name="Base"><xs:sequence>
///     <xs:element name="v" type="xs:string" minOccurs="0"/>
///   </xs:sequence></xs:complexType>
///   <xs:complexType name="Sub"><xs:complexContent><xs:extension base="Base"/></xs:complexContent></xs:complexType>
///   <xs:element name="d" type="xs:decimal"/>
///   <xs:element name="f" type="xs:double"/>
///   <xs:element name="b" type="xs:base64Binary"/>
///   <xs:element name="t" type="xs:dateTime"/>
///   <xs:element name="n" type="xs:int" nillable="true"/>
///   <xs:element name="k" type="Base"/>
/// </xs:schema>"#)?;
/// # let strings = GlobalStrings::new(GlobalConfig::new())?;
/// let grammars = set.attach(&strings)?;
/// let strict = Options::builder().coding(Coding::ByteAligned).strict(true).build()?;
/// let writer = || Writer::new(Vec::new(), WriterConfig::new(strict.clone(), &grammars));
/// let text = |element: &str, text: &str| -> exi::Result<()> {
///     let mut w = writer()?;
///     w.start_element(element)?;
///     w.text(text)
/// };
/// let attr = |element: &str, name: (&str, &str), value: &str| -> exi::Result<()> {
///     let mut w = writer()?;
///     w.start_element(element)?;
///     w.attribute(name, value)?;
///     w.end_element()
/// };
/// let kind = |r: exi::Result<()>| r.unwrap_err().kind();
/// text("d", "1.5")?;
/// assert_eq!(kind(text("d", "one and a half")), ErrorKind::Unencodable);
/// assert_eq!(kind(text("f", "fast")), ErrorKind::Unencodable);
/// assert_eq!(kind(text("b", "not base64!")), ErrorKind::Unencodable);
/// assert_eq!(kind(text("t", "Tuesday")), ErrorKind::Unencodable);
/// attr("n", (XSI, "nil"), "true")?;
/// assert_eq!(kind(attr("n", (XSI, "nil"), "maybe")), ErrorKind::Unencodable);
/// assert_eq!(kind(attr("d", ("", "extra"), "1")), ErrorKind::Unencodable);   // undeclared
/// attr("k", (XSI, "type"), "Sub")?;
/// attr("k", (XSI, "type"), "Missing")?;   // no such type: k keeps Base's grammar
/// attr("k", (XSI, "type"), "p:Sub")?;     // no prefix p: the local name "p:Sub", no type
///
/// // With prefixes kept, a namespace must come before content.
/// let prefixes = Options::builder().coding(Coding::ByteAligned).preserve(Preserve::PREFIXES).build()?;
/// let schemaless = GrammarSet::schemaless();
/// let g = schemaless.attach(&strings)?;
/// let mut w = Writer::new(Vec::new(), WriterConfig::new(prefixes, &g))?;
/// w.start_element("a")?;
/// w.text("x")?;
/// assert_eq!(w.namespace("p", "urn:p").unwrap_err().kind(), ErrorKind::State);
/// # }
/// # Ok::<(), exi::Error>(())
/// ```
pub struct Writer<'g, S: Sink> {
    pub(super) enc: BodyEncoder<FrameSink<S>>,
    pub(super) cfg: WriterConfig<'g>,
    pub(super) st: State<'g>,
    pub(super) tables: SessionTables<'g>,
    pub(super) name_cache: NameCache<16>,
    /// The header has been written.
    pub(super) started: bool,
    pub(super) poisoned: bool,
    pub(super) tag: Tag,
    /// The innermost open element has had no content yet: attributes
    /// may still come.
    pub(super) in_start: bool,
    /// With `Preserve.prefixes`: the prefix and URI of that element
    /// while no NS event has been marked `local_element_ns` for it.
    pub(super) unmarked: Option<(String, String)>,
    /// Namespace bindings in scope, for QName values given as text:
    /// prefix, URI, depth.
    pub(super) bindings: Vec<(String, String, u32)>,
    pub(super) events: u64,
    /// A top-level element just ended (frames).
    pub(super) frame_ready: bool,
    pub(super) deviations: Option<Deviations>,
    /// Canonical EXI: text waiting for the next event, and for each
    /// open element whether it has had a child element and whether
    /// `xml:space="preserve"` is in scope.
    pub(super) ctext: Option<CText>,
    pub(super) canonical_elements: Vec<CanonicalElement>,
    /// Elements to embed with a grammar of their own (EXI 2).
    #[cfg(feature = "exi2")]
    pub(super) embeds: super::exi2::Embeds<'g>,
}

/// What waits for the end of a start tag whose SE is written: its
/// attributes, which EXI orders, and with `Preserve.prefixes` its NS
/// events. The next tag uses the same memory.
#[derive(Default)]
pub(super) struct Tag {
    pub(super) waiting: bool,
    /// The element's name, kept for prefixes and SC.
    pub(super) name: Option<OwnedName>,
    /// Where its declarations start in `Writer::bindings`.
    pub(super) ns: usize,
    pub(super) attrs: Vec<Held>,
    /// The text of `attrs`.
    pub(super) text: String,
    /// The places of attributes in EXI's order.
    pub(super) order: Vec<usize>,
}

/// An attribute that waits.
pub(super) struct Held {
    /// Settles most of the order without the name's text.
    pub(super) rank: (u8, u64),
    pub(super) name: HeldName,
    pub(super) value: HeldValue,
}

pub(super) enum HeldName {
    /// Declared in the schema, with this type: the value is checked.
    Declared(NameId, SimpleTypeId),
    Given {
        uri: Span,
        local: Span,
        prefix: Option<Span>,
    },
}

pub(super) enum HeldValue {
    Text(Span),
    Given(OwnedValue),
    Ready(Prepared<'static>),
}

/// A place in `Tag::text`.
pub(super) type Span = core::ops::Range<usize>;

impl Tag {
    pub(super) fn clear(&mut self) {
        self.waiting = false;
        self.attrs.clear();
        self.text.clear();
    }

    fn keep(&mut self, s: &str) -> Span {
        let start = self.text.len();
        self.text.push_str(s);
        start..self.text.len()
    }

    /// Keeps an attribute as it was given.
    pub(super) fn hold(
        &mut self,
        rank: (u8, u64),
        n: Name<'_>,
        v: &Value<'_>,
    ) {
        let name = HeldName::Given {
            uri: self.keep(n.uri()),
            local: self.keep(n.local_name()),
            prefix: n.prefix().map(|p| self.keep(p)),
        };
        let value = match v {
            Value::Str(s) => HeldValue::Text(self.keep(s)),
            v => HeldValue::Given(v.to_owned()),
        };
        self.attrs.push(Held { rank, name, value });
    }

    /// Keeps an attribute ready to write.
    pub(super) fn hold_checked(
        &mut self,
        rank: (u8, u64),
        (id, ty, v): (NameId, SimpleTypeId, Prepared<'_>),
    ) {
        let value = match v {
            Prepared::Str(s, None) => HeldValue::Text(self.keep(&s)),
            v => HeldValue::Ready(v.into_owned()),
        };
        let name = HeldName::Declared(id, ty);
        self.attrs.push(Held { rank, name, value });
    }
}

pub(super) fn state(detail: &'static str) -> crate::Error {
    err(ErrorKind::State, detail)
}

pub(super) fn unencodable(detail: &'static str) -> crate::Error {
    err(ErrorKind::Unencodable, detail)
}

impl<'g, S: Sink> Writer<'g, S> {
    /// # Errors
    ///
    /// `ErrorKind::Arg` for an inconsistent configuration (frames
    /// without `fragment` and byte alignment); `ErrorKind::Unsupported`
    /// for a coding whose feature is not built (`bit-packed`,
    /// `compression`); `ErrorKind::Schema` when the options'
    /// `schemaId` contradicts the grammars (nil with schema-informed
    /// grammars).
    ///
    /// ```
    /// use exi::{Coding, ErrorKind, Header, Options, Writer, WriterConfig};
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let grammars = set.attach(&strings)?;
    /// let byte = Options::builder().coding(Coding::ByteAligned).build()?;
    /// assert!(Writer::new(Vec::new(), WriterConfig::new(byte.clone(), &grammars)).is_ok());
    /// // Canonical EXI has no cookie and no compression.
    /// let cookie = WriterConfig::new(byte, &grammars).canonical(true).header(Header::Bare { cookie: true });
    /// assert_eq!(Writer::new(Vec::new(), cookie).err().unwrap().kind(), ErrorKind::Arg);
    /// # #[cfg(feature = "compression")] {
    /// let deflate = Options::builder().coding(Coding::Compression).build()?;
    /// let cfg = WriterConfig::new(deflate, &grammars).canonical(true);
    /// assert_eq!(Writer::new(Vec::new(), cfg).err().unwrap().kind(), ErrorKind::Arg);
    /// # }
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn new(sink: S, cfg: WriterConfig<'g>) -> Result<Self> {
        cfg.sequence.check_options(&cfg.options)?;
        check_options(&cfg.options, cfg.grammars)?;
        if cfg.canonical {
            if matches!(
                cfg.header,
                Header::WithOptions { cookie: true }
                    | Header::Bare { cookie: true }
            ) {
                return Err(err(
                    ErrorKind::Arg,
                    "canonical EXI has no cookie",
                ));
            }
            if cfg.options.coding() == Coding::Compression {
                return Err(err(
                    ErrorKind::Arg,
                    "canonical EXI does not use compression: use pre-compression",
                ));
            }
        }
        let (st, tables) = Self::new_session(&cfg);
        let cfg_counts = cfg.count_deviations;
        Ok(Writer {
            enc: Self::encoder(sink, &cfg),
            cfg,
            st,
            tables,
            name_cache: NameCache::new(),
            started: false,
            poisoned: false,
            tag: Tag::default(),
            in_start: false,
            unmarked: None,
            bindings: Vec::new(),
            events: 0,
            frame_ready: false,
            deviations: if cfg_counts {
                Some(Deviations::default())
            } else {
                None
            },
            ctext: None,
            canonical_elements: Vec::new(),
            #[cfg(feature = "exi2")]
            embeds: Vec::new(),
        })
    }

    /// Starts a new stream with the same configuration and returns
    /// the old sink. Clears learned grammars, session tables, deviation
    /// counts, and any poisoned state.
    ///
    /// ```
    /// use exi::{Coding, EventSink, Options, Writer, WriterConfig};
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let grammars = set.attach(&strings)?;
    /// let opts = Options::builder().coding(Coding::ByteAligned).build()?;
    /// let mut writer = Writer::new(Vec::new(), WriterConfig::new(opts, &grammars))?;
    /// let write = |writer: &mut Writer<'_, Vec<u8>>| -> exi::Result<()> {
    ///     writer.start_element("reading")?;
    ///     writer.text("warm")?;
    ///     writer.end_element()?;
    ///     writer.end_document()
    /// };
    /// write(&mut writer)?;
    /// let first = writer.reset(Vec::new());
    /// assert_eq!(writer.position().event, 0);
    /// write(&mut writer)?;
    /// assert_eq!(writer.into_sink(), first);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn reset(&mut self, sink: S) -> S {
        let fresh = Self::encoder(sink, &self.cfg);
        let old = core::mem::replace(&mut self.enc, fresh);
        let spare = self.tables.take_spare();
        (self.st, self.tables) = Self::new_session(&self.cfg);
        self.tables.use_spare(spare);
        self.name_cache = NameCache::new();
        self.started = false;
        self.poisoned = false;
        self.tag.clear();
        self.in_start = false;
        self.unmarked = None;
        self.bindings.clear();
        self.events = 0;
        self.frame_ready = false;
        self.ctext = None;
        self.canonical_elements.clear();
        if let Some(d) = &mut self.deviations {
            *d = Deviations::default();
        }
        old.into_sink().sink
    }

    /// Starts a new stream with `grammars` and `sink`, returning the
    /// old sink. Clears learned grammars, session tables, deviation
    /// counts, and any poisoned state.
    ///
    /// # Errors
    ///
    /// `ErrorKind::Schema` or `ErrorKind::Unsupported` when the
    /// writer's options cannot be used with `grammars`; nothing is
    /// changed on error.
    ///
    /// ```
    /// use exi::{Coding, EventSink, Header, Options, OwnedName, Writer, WriterConfig};
    /// use exi::grammar::{GrammarSet, informed::Prod};
    /// # use exi::{strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// let mut b1 = GrammarSet::builder();
    /// let e1 = b1.complex_type(None, vec![vec![Prod::EE]]);
    /// let a = b1.element(OwnedName::new("", "a"), e1, false);
    /// b1.global(a);
    /// let mut b2 = GrammarSet::builder();
    /// let e2 = b2.complex_type(None, vec![vec![Prod::EE]]);
    /// let b = b2.element(OwnedName::new("", "b"), e2, false);
    /// b2.global(b);
    /// let (s1, s2) = (b1.build()?, b2.build()?);
    /// let (g1, g2) = (s1.attach(&strings)?, s2.attach(&strings)?);
    ///
    /// let strict = Options::builder().coding(Coding::ByteAligned).strict(true).build()?;
    /// let cfg = WriterConfig::new(strict, &g1).header(Header::Bare { cookie: false });
    /// let mut w = Writer::new(Vec::new(), cfg)?;
    /// w.start_element("a")?;
    /// w.end_element()?;
    /// w.end_document()?;
    /// let first = w.reset_with_grammars(Vec::new(), &g2)?;
    /// w.start_element("b")?;
    /// w.end_element()?;
    /// w.end_document()?;
    /// assert_eq!(first, [0x80, 0x00]);
    /// assert_eq!(w.into_sink(), [0x80, 0x00]);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn reset_with_grammars(
        &mut self,
        sink: S,
        grammars: &'g Grammars<'g>,
    ) -> Result<S> {
        check_options(&self.cfg.options, grammars)?;
        self.cfg.grammars = grammars;
        Ok(self.reset(sink))
    }

    pub(super) fn new_session(
        cfg: &WriterConfig<'g>,
    ) -> (State<'g>, SessionTables<'g>) {
        engine::new_session(
            cfg.options.clone(),
            cfg.grammars,
            cfg.limits,
            SessionTables::new,
        )
    }

    pub(super) fn guard<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        if self.poisoned {
            return Err(state("the writer is poisoned by an earlier error"));
        }
        let r = f(self);
        if let Err(e) = &r {
            if e.is_fatal() {
                self.poisoned = true;
            }
        }
        r
    }

    /// Checks a value for `slot`. Without `strict`, a value its type
    /// cannot hold is `Unencodable` and then goes untyped, which is no
    /// place for a sensitive one: that is `Arg`.
    pub(super) fn prepare<'a>(
        &self,
        slot: engine::Slot,
        v: &Value<'a>,
    ) -> Result<engine::Prepared<'a>> {
        let r = engine::prepare(self.st.schema, slot, v);
        #[cfg(feature = "exi2")]
        if r.is_err()
            && self.informed_non_strict()
            && self.st.is_sensitive(slot)
        {
            return Err(err(
                ErrorKind::Arg,
                "a sensitive value that its type cannot hold",
            ));
        }
        r
    }

    pub(super) fn informed_non_strict(&self) -> bool {
        !self.cfg.options.strict()
            && matches!(
                self.st.stack.last().map(|f| f.kind),
                Some(engine::FrameKind::Informed { .. })
            )
    }
}

impl<S: Sink> EventSink for Writer<'_, S> {
    fn event(&mut self, ev: &Event<'_>) -> Result<()> {
        self.guard(|w| w.handle(ev))
    }
}
