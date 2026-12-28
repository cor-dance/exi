// src/xml/reader.rs
//
// XML 1.0 text reader
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! # What it accepts
//!
//! | Area | Rule |
//! |---|---|
//! | Version | XML 1.0, and XML 1.1 when the declaration says `version="1.1"` (below). Any other version is `ErrorKind::Xml` |
//! | Encoding | UTF-8, with or without the byte order mark `EF BB BF`; UTF-16 with a byte order mark (`FF FE` little-endian, `FE FF` big-endian). Input without a byte order mark is UTF-8 unless declared otherwise. A declared encoding must match (`UTF-8` or `UTF-16`, any letter case), otherwise `ErrorKind::Xml`. Without a byte order mark, a declared `ISO-8859-1` (or `latin1`) or `windows-1252` (or `cp1252`) is read as such; a byte windows-1252 leaves undefined is `ErrorKind::Xml`. Any other declared encoding is `ErrorKind::Unsupported`: decode the input first and set [`XmlConfig::ignore_declared_encoding`] |
//! | Line ends | CR LF and a lone CR become LF before anything else is parsed |
//! | Characters | only XML `Char`: `#x9`, `#xA`, `#xD`, `#x20–#xD7FF`, `#xE000–#xFFFD`, `#x10000–#x10FFFF`; anything else, including in UTF-8 that is malformed, is `ErrorKind::Xml` |
//! | Names | element and attribute names are QNames: an NCName, or `prefix:local` with both NCNames. Entity, PI target and DOCTYPE names are Names |
//! | Namespaces | `xmlns="uri"` sets the default namespace for elements (`xmlns=""` removes it); `xmlns:p="uri"` binds `p`. Errors (`ErrorKind::Xml`): an undeclared prefix; `xmlns:p=""`; declaring the `xmlns` prefix; binding `xml` to any URI but `http://www.w3.org/XML/1998/namespace`, or that URI to any other prefix or as the default; binding `http://www.w3.org/2000/xmlns/` at all. Unprefixed attributes are in no namespace. The `xml` prefix is always bound |
//! | Attributes | `<` in a value is an error. Values are normalized: each literal tab, LF or CR becomes a space; character references keep the character they name; entity references are expanded (internal entities only). Attributes the internal subset declares with a type other than CDATA then also lose leading and trailing spaces, and runs of spaces become one. Two attributes with the same QName, or the same URI and local name, are an error |
//! | Character data | the text `]]>` outside a CDATA section is an error. CDATA sections are character data: EXI has no CDATA event |
//! | References | character references `&#n;` and `&#xh;` must name a `Char`; the five predefined entities `lt`, `gt`, `amp`, `apos`, `quot` |
//! | Comments | `--` inside a comment is an error, so is a comment ending `--->` |
//! | PIs | a target `xml` in any letter case is an error, except the XML declaration at the very start |
//! | Structure | one root element; comments, PIs and whitespace before and after it; a DOCTYPE only before it. Text other than whitespace outside the root is an error |
//!
//! # XML 1.1
//!
//! A document that declares `version="1.1"` follows these rules in
//! place of those above:
//!
//! | Area | Rule |
//! |---|---|
//! | Line ends | NEL (`#x85`), CR NEL and LINE SEPARATOR (`#x2028`) also become LF (XML 1.1 §2.11) |
//! | Characters | every character but `#x0`, `#xFFFE` and `#xFFFF`. The control characters `#x1–#x1F` and `#x7F–#x9F` have to be character references, except tab, LF, CR and NEL (XML 1.1 §2.2) |
//! | Namespaces | `xmlns:p=""` removes the binding of `p` (Namespaces in XML 1.1 §5) |
//!
//! Events do not say which version the text had. EXI streams and trees
//! hold all of these characters; XML text holds them only when written
//! as 1.1 ([`XmlWriterConfig::xml_1_1`](crate::xml::XmlWriterConfig::xml_1_1)).
//!
//! # The DOCTYPE and entities
//!
//! The reader is a non-validating processor: it reads the internal
//! subset for entity declarations and attribute defaults and fetches
//! nothing.
//!
//! - **Internal general entities** are expanded under
//!   `EntityPolicy::Internal` (the default). The replacement text of
//!   every entity expanded, at every level of nesting, counts in bytes
//!   toward `Limits::max_expanded_bytes` for the whole document, and
//!   nesting counts toward `max_entity_depth`. Counting every level
//!   (not only the text that reaches the document) also bounds chains
//!   of entities that expand to nothing. This stops exponential
//!   ("billion laughs") and quadratic blowup. An entity that refers to
//!   itself, directly or not, is an error. The replacement text must be
//!   balanced: an element started in it ends in it.
//! - **Attribute defaults** declared in the internal subset are added
//!   to elements that lack the attribute, after the attributes given.
//!   Those of an element count toward `max_expanded_bytes` past 16
//!   times the length of its tag, and an element may declare at most
//!   `Limits::max_attributes`.
//! - **Parameter entities** are expanded only between declarations. A
//!   reference to a parameter entity the reader cannot read (an
//!   external one) means later declarations may depend on what it
//!   holds: after it, entity and attribute-list declarations are
//!   ignored, unless the document says `standalone="yes"`.
//! - **External entities and the external subset are never fetched.** A
//!   reference to an external parsed entity becomes an
//!   `EntityReference` event. A reference to an unparsed (NDATA) entity
//!   in content is an error.
//! - **Undeclared entities** are an error, except when the DOCTYPE has
//!   an external subset or an unread parameter entity reference:
//!   declarations may then be missing, and the reference becomes an
//!   `EntityReference` event.
//! - Under `EntityPolicy::PredefinedOnly`, a DOCTYPE that declares any
//!   entity is an error.
//! - With `report_doctype(true)` the DOCTYPE arrives as a `Doctype`
//!   event with its name, public and system ids and internal subset
//!   text.
//!
//! # Events
//!
//! `StartDocument`; then, in document order, `Doctype` (when reported),
//! `Comment` and `ProcessingInstruction` (when reported),
//! `StartElement`, one `Namespace` per declaration in the order
//! written, the element's `Attribute`s in the order written (then
//! defaults), `Characters`, `EntityReference`, `EndElement`; finally
//! `EndDocument`.
//!
//! - Adjacent character data, CDATA sections, character references and
//!   expanded entity text form one `Characters` event, ended by markup
//!   that is not a reference. A run longer than
//!   `Limits::max_value_chars` is `ErrorKind::Limit`.
//! - Whitespace inside the root element is reported like any text;
//!   whitespace outside it is not reported.
//! - The XML declaration is not an event.
//!
//! # Errors
//!
//! Well-formedness errors are `ErrorKind::Xml`, with `line` and
//! `column` (1-based, columns in characters) of the token that failed.
//! After any error the reader is poisoned.

use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::chars::{
    is_char, is_char_1_1, is_name, is_name_char, is_name_start, is_ncname,
    is_restricted_char, is_space,
};
use crate::error::Position;
use crate::event::{Doctype, Event, EventMeta, NsDecl};
use crate::grammar::Grammars;
use crate::input::InputRing;
use crate::name::{GlobalName, Name};
use crate::stream::{EventSource, Step};
use crate::tables::{NameCache, SessionTables, ValueRules};
use crate::value::{Value, ValueFlags};
use crate::xml::{scan, whole};
use crate::{Error, ErrorKind, Limits, NameId, Result};

mod cursor;
mod delivery;
mod dtd;
mod input;
mod parser;
mod references;
mod tags;

use super::{lookup_ns, xml_err};
pub(crate) use super::{XML_NS, XMLNS_NS};
use cursor::sniff_decl;
pub(crate) use cursor::{Cur, split_qname, xml_decl};
pub(crate) use references::{normalize_attribute, reference_char};
use references::{expand_char_refs, normalize_into};

/// How entity references are treated (module documentation).
///
/// ```
/// use exi::xml::{EntityPolicy, XmlConfig, XmlReader};
/// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
/// # let strings = GlobalStrings::new(GlobalConfig::new())?;
/// # let set = GrammarSet::schemaless();
/// # let grammars = set.attach(&strings)?;
/// let doc = b"<!DOCTYPE a [<!ENTITY e 'x'>]><a>&e;</a>";
/// let cfg = XmlConfig::new().entities(EntityPolicy::PredefinedOnly);
/// let mut r = XmlReader::<64>::new(cfg, &grammars);
/// r.feed(doc);
/// r.end_input();
/// let mut events: Vec<exi::OwnedEvent> = Vec::new();
/// assert_eq!(exi::transcode(&mut r, &mut events).unwrap_err().kind(), exi::ErrorKind::Xml);
/// # Ok::<(), exi::Error>(())
/// ```
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum EntityPolicy {
    /// Only the five predefined entities and character references.
    PredefinedOnly,
    /// Also internal general entities declared in the internal subset.
    #[default]
    Internal,
}

/// Configuration for an [`XmlReader`].
///
/// ```
/// use exi::xml::{XmlConfig, EntityPolicy};
/// let c = XmlConfig::new();
/// assert_eq!((c.get_entities(), c.get_report_doctype(), c.get_report_comments(), c.get_report_pis()),
///            (EntityPolicy::Internal, false, true, true));
/// ```
#[derive(Clone, Debug)]
pub struct XmlConfig {
    limits: Limits,
    ignore_encoding: bool,
    entities: EntityPolicy,
    report_doctype: bool,
    report_comments: bool,
    report_pis: bool,
}

impl XmlConfig {
    ///
    /// ```
    /// use exi::xml::XmlConfig;
    /// let config = XmlConfig::new();
    /// assert!(config.get_report_comments());
    /// assert!(config.get_report_pis());
    /// assert!(!config.get_report_doctype());
    /// ```
    pub fn new() -> Self {
        XmlConfig {
            limits: Limits::new(),
            ignore_encoding: false,
            entities: EntityPolicy::Internal,
            report_doctype: false,
            report_comments: true,
            report_pis: true,
        }
    }
    ///
    /// ```
    /// use exi::{Step, xml::{XmlConfig, XmlReader}};
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let grammars = set.attach(&strings)?;
    /// let mut r = XmlReader::<64>::new(XmlConfig::new().limits(exi::Limits::new().max_depth(1)), &grammars);
    /// r.feed(b"<a><b/></a>");
    /// r.end_input();
    /// loop {
    ///     match r.next() {
    ///         Ok(Step::Event(..)) => {}
    ///         Err(e) => { assert_eq!(e.kind(), exi::ErrorKind::Limit); break; }
    ///         other => panic!("expected a depth error, got {other:?}"),
    ///     }
    /// }
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn limits(self, l: Limits) -> Self {
        XmlConfig { limits: l, ..self }
    }
    ///
    /// ```
    /// use exi::xml::{EntityPolicy, XmlConfig};
    /// let config = XmlConfig::new().entities(EntityPolicy::PredefinedOnly);
    /// assert_eq!(config.get_entities(), EntityPolicy::PredefinedOnly);
    /// ```
    pub fn entities(self, p: EntityPolicy) -> Self {
        XmlConfig { entities: p, ..self }
    }
    /// Read the input as UTF-8 (or UTF-16 with a byte order mark)
    /// whatever encoding its declaration names, for input the caller
    /// has already decoded (default off).
    ///
    /// ```
    /// use exi::{ErrorKind, OwnedEvent, OwnedValue, xml::{XmlConfig, XmlReader}};
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let grammars = set.attach(&strings)?;
    /// // Decoded from KOI8-R, with the declaration left as it was.
    /// let xml = "<?xml version='1.0' encoding='KOI8-R'?><a>да</a>";
    /// let read = |cfg| {
    ///     let mut events: Vec<OwnedEvent> = Vec::new();
    ///     let mut r: XmlReader = XmlReader::from_slice(cfg, &grammars, xml.as_bytes());
    ///     exi::transcode(&mut r, &mut events).map(|_| events)
    /// };
    /// assert_eq!(read(XmlConfig::new()).unwrap_err().kind(), ErrorKind::Unsupported);
    /// let events = read(XmlConfig::new().ignore_declared_encoding(true))?;
    /// assert_eq!(events[2], OwnedEvent::Characters(OwnedValue::Str("да".into())));
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn ignore_declared_encoding(self, on: bool) -> Self {
        XmlConfig { ignore_encoding: on, ..self }
    }
    /// Report the DOCTYPE as a `Doctype` event (default off; needed for
    /// `Preserve.dtd`).
    ///
    /// ```
    /// use exi::xml::XmlConfig;
    /// let config = XmlConfig::new();
    /// assert!(!config.get_report_doctype());
    /// let config = config.report_doctype(true);
    /// assert!(config.get_report_doctype());
    /// assert!(!config.report_doctype(false).get_report_doctype());
    /// ```
    pub fn report_doctype(self, on: bool) -> Self {
        XmlConfig { report_doctype: on, ..self }
    }
    ///
    /// ```
    /// use exi::xml::XmlConfig;
    /// assert!(!XmlConfig::new().report_comments(false).get_report_comments());
    /// ```
    pub fn report_comments(self, on: bool) -> Self {
        XmlConfig { report_comments: on, ..self }
    }
    ///
    /// ```
    /// use exi::xml::XmlConfig;
    /// assert!(!XmlConfig::new().report_pis(false).get_report_pis());
    /// ```
    pub fn report_pis(self, on: bool) -> Self {
        XmlConfig { report_pis: on, ..self }
    }
    ///
    /// ```
    /// use exi::xml::XmlConfig;
    /// assert!(!XmlConfig::new().get_ignore_declared_encoding());
    /// ```
    pub fn get_ignore_declared_encoding(&self) -> bool {
        self.ignore_encoding
    }
    ///
    /// ```
    /// use exi::xml::{EntityPolicy, XmlConfig};
    /// assert_eq!(XmlConfig::new().get_entities(), EntityPolicy::Internal);
    /// ```
    pub fn get_entities(&self) -> EntityPolicy {
        self.entities
    }
    ///
    /// ```
    /// use exi::xml::XmlConfig;
    /// assert!(XmlConfig::new().report_doctype(true).get_report_doctype());
    /// ```
    pub fn get_report_doctype(&self) -> bool {
        self.report_doctype
    }
    ///
    /// ```
    /// use exi::xml::XmlConfig;
    /// assert!(XmlConfig::new().get_report_comments());
    /// ```
    pub fn get_report_comments(&self) -> bool {
        self.report_comments
    }
    ///
    /// ```
    /// use exi::xml::XmlConfig;
    /// assert!(XmlConfig::new().get_report_pis());
    /// ```
    pub fn get_report_pis(&self) -> bool {
        self.report_pis
    }
}

impl Default for XmlConfig {
    fn default() -> Self {
        Self::new()
    }
}

/// Reads XML 1.0 text into events, through an input ring of `N` octets.
///
/// Setup used by the examples, and a helper that reads a whole document
/// into owned events.
///
/// ```
/// use exi::xml::{XmlReader, XmlConfig};
/// use exi::{Step, Event, OwnedEvent};
/// use exi::grammar::GrammarSet;
/// use exi::strings::{GlobalStrings, GlobalConfig};
/// let strings = GlobalStrings::new(GlobalConfig::new())?;
/// let set = GrammarSet::schemaless();
/// let grammars = set.attach(&strings)?;
/// let mut r: XmlReader = XmlReader::new(XmlConfig::new(), &grammars);
/// r.feed(br#"<svg xmlns="http://www.w3.org/2000/svg"><g/></svg>"#);
/// r.end_input();
/// assert!(matches!(r.next()?, Step::Event(Event::StartDocument, _)));
/// match r.next()? {
///     Step::Event(Event::StartElement(n), meta) => {
///         assert!(n.is("http://www.w3.org/2000/svg", "svg"));
///         assert!(n.id().is_none() && n.global().is_some());
///         assert_eq!(meta.depth, 1);
///     }
///     other => panic!("{other:?}"),
/// }
/// # Ok::<(), exi::Error>(())
/// ```
///
/// Text rules: line ends, CDATA, references, and `]]>`.
///
/// ```
/// # use exi::xml::{XmlReader, XmlConfig};
/// # use exi::{Step, OwnedEvent, OwnedValue, ErrorKind};
/// # use exi::grammar::GrammarSet;
/// # use exi::strings::{GlobalStrings, GlobalConfig};
/// # let strings = GlobalStrings::new(GlobalConfig::new())?;
/// # let set = GrammarSet::schemaless();
/// # let grammars = set.attach(&strings)?;
/// let text = |xml: &[u8]| -> exi::Result<Vec<String>> {
///     let mut r: XmlReader = XmlReader::new(XmlConfig::new(), &grammars);
///     r.feed(xml);
///     r.end_input();
///     let mut out = Vec::new();
///     loop {
///         match r.next()? {
///             Step::Event(e, _) => if let OwnedEvent::Characters(OwnedValue::Str(s)) = e.to_owned() { out.push(s.into()) },
///             Step::End => return Ok(out),
///             Step::NeedInput => unreachable!(),
///         }
///     }
/// };
/// assert_eq!(text(b"<a>x\r\ny\rz</a>")?, ["x\ny\nz"]);
/// assert_eq!(text(b"<a>1<![CDATA[<2>]]>&amp;&#51;&#x34;</a>")?, ["1<2>&34"]);  // one event
/// assert_eq!(text(b"<a>&#x10FFFF;</a>")?, ["\u{10FFFF}"]);
/// assert_eq!(text(b"<a> </a>")?, [" "]);                      // whitespace inside the root
/// let err = |xml: &[u8]| text(xml).unwrap_err().kind();
/// assert_eq!(err(b"<a>]]></a>"), ErrorKind::Xml);
/// assert_eq!(err(b"<a>&#0;</a>"), ErrorKind::Xml);
/// assert_eq!(err(b"<a>&#xD800;</a>"), ErrorKind::Xml);
/// assert_eq!(err(b"<a>&nope;</a>"), ErrorKind::Xml);           // undeclared
/// assert_eq!(err(b"<a>\xFF</a>"), ErrorKind::Xml);             // malformed UTF-8
/// assert_eq!(err(b"<a>\x01</a>"), ErrorKind::Xml);             // not a Char
/// assert_eq!(err(b"<a/>text"), ErrorKind::Xml);                // text after the root
/// assert_eq!(err(b"<a/><b/>"), ErrorKind::Xml);                // two roots
/// # Ok::<(), exi::Error>(())
/// ```
///
/// Namespaces and attributes.
///
/// ```
/// # use exi::xml::{XmlReader, XmlConfig};
/// # use exi::{Step, ErrorKind};
/// # use exi::grammar::GrammarSet;
/// # use exi::strings::{GlobalStrings, GlobalConfig};
/// # let strings = GlobalStrings::new(GlobalConfig::new())?;
/// # let set = GrammarSet::schemaless();
/// # let grammars = set.attach(&strings)?;
/// let check = |xml: &str| -> exi::Result<()> {
///     let mut r: XmlReader = XmlReader::new(XmlConfig::new(), &grammars);
///     r.feed(xml.as_bytes());
///     r.end_input();
///     loop { if let Step::End = r.next()? { return Ok(()); } }
/// };
/// let err = |xml: &str| check(xml).unwrap_err().kind();
/// assert_eq!(err(r#"<r xmlns:a="u" xmlns:b="u" a:x="1" b:x="2"/>"#), ErrorKind::Xml);  // same expanded name
/// assert_eq!(err(r#"<r x="1" x="2"/>"#), ErrorKind::Xml);
/// assert_eq!(err(r#"<p:r/>"#), ErrorKind::Xml);                                       // undeclared prefix
/// assert_eq!(err(r#"<r xmlns:p=""/>"#), ErrorKind::Xml);
/// assert_eq!(err(r#"<r xmlns:xml="urn:other"/>"#), ErrorKind::Xml);
/// assert_eq!(err(r#"<r xmlns:xmlns="urn:x"/>"#), ErrorKind::Xml);
/// assert_eq!(err(r#"<r a="<"/>"#), ErrorKind::Xml);
/// assert_eq!(err(r#"<a:b:c xmlns:a="u"/>"#), ErrorKind::Xml);                          // not a QName
/// assert!(check(r#"<r xmlns:xml="http://www.w3.org/XML/1998/namespace" xml:lang="en"/>"#).is_ok());
/// assert!(check(r#"<r xmlns="u"><s xmlns=""/></r>"#).is_ok());
/// # Ok::<(), exi::Error>(())
/// ```
///
/// Comments, PIs, the declaration, encodings and versions.
///
/// ```
/// # use exi::xml::{XmlReader, XmlConfig};
/// # use exi::{Step, ErrorKind, Event};
/// # use exi::grammar::GrammarSet;
/// # use exi::strings::{GlobalStrings, GlobalConfig};
/// # let strings = GlobalStrings::new(GlobalConfig::new())?;
/// # let set = GrammarSet::schemaless();
/// # let grammars = set.attach(&strings)?;
/// let count = |xml: &[u8]| -> exi::Result<usize> {
///     let mut r: XmlReader = XmlReader::new(XmlConfig::new(), &grammars);
///     r.feed(xml);
///     r.end_input();
///     let mut n = 0;
///     loop { match r.next()? { Step::Event(..) => n += 1, Step::End => return Ok(n), Step::NeedInput => unreachable!() } }
/// };
/// let err = |xml: &[u8]| count(xml).unwrap_err().kind();
/// assert_eq!(count(b"<?xml version=\"1.0\"?><!--c--><?pi d?><a/>")?, 6);   // SD CM PI SE EE ED
/// assert_eq!(err(b"<a><!-- a -- b --></a>"), ErrorKind::Xml);
/// assert_eq!(err(b"<a><!-- x ---></a>"), ErrorKind::Xml);
/// assert_eq!(err(b"<a><?XmL x?></a>"), ErrorKind::Xml);
/// assert_eq!(count(b"<?xml version=\"1.1\"?><a>&#1;</a>")?, 5);         // only in XML 1.1
/// assert_eq!(err(b"<?xml version=\"1.1\"?><a>\x01</a>"), ErrorKind::Xml); // not as itself
/// assert_eq!(err(b"<?xml version=\"2.0\"?><a/>"), ErrorKind::Xml);
/// assert_eq!(count(b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><a>\xE9</a>")?, 5);   // é
/// assert_eq!(err(b"<?xml version=\"1.0\" encoding=\"KOI8-R\"?><a/>"), ErrorKind::Unsupported);
/// assert_eq!(err(b"<?xml version=\"1.0\" encoding=\"UTF-16\"?><a/>"), ErrorKind::Xml);  // bytes are UTF-8
/// assert_eq!(err(b" <?xml version=\"1.0\"?><a/>"), ErrorKind::Xml);   // the declaration must be first
/// // UTF-16 little-endian with a byte order mark, and UTF-8 with one:
/// let utf16: Vec<u8> = [0xFF, 0xFE].into_iter().chain("<a/>".encode_utf16().flat_map(|u| u.to_le_bytes())).collect();
/// assert_eq!(count(&utf16)?, 4);
/// assert_eq!(count(b"\xEF\xBB\xBF<a/>")?, 4);
/// # Ok::<(), exi::Error>(())
/// ```
///
/// Entities: expansion, limits, external references, defaults, and the
/// parameter-entity rule.
///
/// ```
/// # use exi::xml::{XmlReader, XmlConfig, EntityPolicy};
/// # use exi::{Step, ErrorKind, OwnedEvent, Limits};
/// # use exi::grammar::GrammarSet;
/// # use exi::strings::{GlobalStrings, GlobalConfig};
/// # let strings = GlobalStrings::new(GlobalConfig::new())?;
/// # let set = GrammarSet::schemaless();
/// # let grammars = set.attach(&strings)?;
/// let events = |cfg: XmlConfig, xml: &str| -> exi::Result<Vec<OwnedEvent>> {
///     let mut r: XmlReader = XmlReader::new(cfg, &grammars);
///     r.feed(xml.as_bytes());
///     r.end_input();
///     let mut out = Vec::new();
///     loop { match r.next()? { Step::Event(e, _) => out.push(e.to_owned()), Step::End => return Ok(out), Step::NeedInput => unreachable!() } }
/// };
/// let ev = |xml: &str| events(XmlConfig::new(), xml);
/// let has = |v: &[OwnedEvent], e: &OwnedEvent| v.contains(e);
///
/// let lol = r#"<!DOCTYPE r [<!ENTITY a "aaaaaaaaaa"><!ENTITY b "&a;&a;&a;&a;&a;&a;&a;&a;&a;&a;">
///   <!ENTITY c "&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;"><!ENTITY d "&c;&c;&c;&c;&c;&c;&c;&c;&c;&c;">]><r>&d;&d;</r>"#;
/// // Expanded replacement text: 2 × 30 (d) + 20 × 30 (c) + 200 × 30 (b) + 2000 × 10 (a) = 26 660.
/// let small = XmlConfig::new().limits(Limits::new().max_expanded_bytes(26_659));
/// assert_eq!(events(small, lol).unwrap_err().kind(), ErrorKind::Limit);
/// let exact = XmlConfig::new().limits(Limits::new().max_expanded_bytes(26_660));
/// assert!(events(exact, lol).is_ok());                                  // exactly the limit
/// let shallow = XmlConfig::new().limits(Limits::new().max_entity_depth(3));
/// assert_eq!(events(shallow, lol).unwrap_err().kind(), ErrorKind::Limit); // d → c → b → a is 4
/// assert_eq!(ev(r#"<!DOCTYPE r [<!ENTITY a "&a;">]><r>&a;</r>"#).unwrap_err().kind(), ErrorKind::Xml);
/// assert_eq!(ev(r#"<!DOCTYPE r [<!ENTITY a "<x>">]><r>&a;</r>"#).unwrap_err().kind(), ErrorKind::Xml); // unbalanced
/// // Comments in the internal subset follow the same rules as in content.
/// assert_eq!(ev("<!DOCTYPE r [<!-- a -- b -->]><r/>").unwrap_err().kind(), ErrorKind::Xml);
/// assert_eq!(ev("<!DOCTYPE r [<!-- a --->]><r/>").unwrap_err().kind(), ErrorKind::Xml);
/// assert!(ev("<!DOCTYPE r [<!-- a - b -->]><r/>").is_ok());
///
/// let xxe = ev(r#"<!DOCTYPE r [<!ENTITY e SYSTEM "file:///etc/passwd">]><r>&e;</r>"#)?;
/// assert!(has(&xxe, &OwnedEvent::EntityReference("e".into())));        // reported, never fetched
///
/// let unicode = ev("<!DOCTYPE café [<!ENTITY mot 'été'>]><café>&mot;</café>")?;
/// assert!(unicode.iter().any(|e| matches!(e.as_event(), exi::Event::Characters(v) if v.as_str() == Some("été"))));
/// let defaults = ev(r#"<!DOCTYPE r [<!ATTLIST r lang CDATA "en" kind NMTOKEN " a ">]><r/>"#)?;
/// assert!(has(&defaults, &OwnedEvent::Attribute(exi::OwnedName::new("", "lang"), exi::OwnedValue::Str("en".into()))));
/// assert!(has(&defaults, &OwnedEvent::Attribute(exi::OwnedName::new("", "kind"), exi::OwnedValue::Str("a".into()))));
///
/// // After an unread parameter entity, later ATTLIST declarations are ignored...
/// let pe = r#"<!DOCTYPE r [<!ENTITY % ext SYSTEM "x.dtd">%ext;<!ATTLIST r lang CDATA "en">]><r/>"#;
/// assert!(ev(pe)?.iter().all(|e| !matches!(e, OwnedEvent::Attribute(..))));
/// // ...unless the document is standalone.
/// let standalone = format!("<?xml version=\"1.0\" standalone=\"yes\"?>{pe}");
/// assert!(ev(&standalone)?.iter().any(|e| matches!(e, OwnedEvent::Attribute(..))));
///
/// let only = XmlConfig::new().entities(EntityPolicy::PredefinedOnly);
/// assert_eq!(events(only, r#"<!DOCTYPE r [<!ENTITY a "x">]><r/>"#).unwrap_err().kind(), ErrorKind::Xml);
/// # Ok::<(), exi::Error>(())
/// ```
///
/// Positions, limits and partial input.
///
/// ```
/// # use exi::xml::{XmlReader, XmlConfig};
/// # use exi::{Step, ErrorKind, OwnedEvent, Limits};
/// # use exi::grammar::GrammarSet;
/// # use exi::strings::{GlobalStrings, GlobalConfig};
/// # let strings = GlobalStrings::new(GlobalConfig::new())?;
/// # let set = GrammarSet::schemaless();
/// # let grammars = set.attach(&strings)?;
/// let read = |cfg: XmlConfig, chunks: &[&[u8]]| -> exi::Result<Vec<OwnedEvent>> {
///     let mut r: XmlReader = XmlReader::new(cfg, &grammars);
///     let mut out = Vec::new();
///     for (i, c) in chunks.iter().enumerate() {
///         let mut rest = *c;
///         loop {                                    // the ring takes what fits
///             rest = &rest[r.feed(rest)..];
///             if rest.is_empty() && i + 1 == chunks.len() { r.end_input(); }
///             loop { match r.next()? { Step::Event(e, _) => out.push(e.to_owned()), Step::NeedInput | Step::End => break } }
///             if rest.is_empty() { break; }
///         }
///     }
///     Ok(out)
/// };
/// let e = read(XmlConfig::new(), &[b"<r>\n  <a></b>\n</r>"]).unwrap_err();
/// assert_eq!((e.kind(), e.position().line, e.position().column), (ErrorKind::Xml, 2, 6)); // at </b>
///
/// let doc = "<r a=\"é\">x<b>😀</b><!--c--></r>".as_bytes();
/// let whole = read(XmlConfig::new(), &[doc])?;
/// for cut in 1..doc.len() {                                  // splits inside UTF-8 too
///     assert_eq!(read(XmlConfig::new(), &[&doc[..cut], &doc[cut..]])?, whole, "cut at {cut}");
/// }
///
/// let deep = "<a>".repeat(10_000) + &"</a>".repeat(10_000);   // no recursion
/// let cfg = XmlConfig::new().limits(Limits::new().max_depth(10_000));
/// assert!(read(cfg, &[deep.as_bytes()]).is_ok());
/// let cfg = XmlConfig::new().limits(Limits::new().max_depth(9_999));
/// assert_eq!(read(cfg, &[deep.as_bytes()]).unwrap_err().kind(), ErrorKind::Limit);
/// let cfg = XmlConfig::new().limits(Limits::new().max_attributes(1));
/// assert_eq!(read(cfg, &[b"<r a='1' b='2'/>"]).unwrap_err().kind(), ErrorKind::Limit);
/// let cfg = XmlConfig::new().limits(Limits::new().max_value_chars(3));
/// assert_eq!(read(cfg, &[b"<r>abcd</r>"]).unwrap_err().kind(), ErrorKind::Limit);
/// # Ok::<(), exi::Error>(())
/// ```
pub struct XmlReader<'g, const N: usize = 4096> {
    ring: InputRing<N>,
    cfg: XmlConfig,
    tables: SessionTables<'g>,
    enc: Enc,
    /// No `>` has been read, so the end of an XML declaration that
    /// names the version and encoding may still come. False when the
    /// encoding is known already.
    in_decl: Option<bool>,
    /// Decoded characters, line ends normalized, from `cur` on not yet
    /// parsed.
    text: Cow<'g, str>,
    cur: usize,
    line: u32,
    col: u32,
    bytes: u64,
    pending_cr: bool,
    decode_err: Option<Error>,
    ended: bool,
    started: bool,
    phase: XPhase,
    /// Nothing but the byte order mark has been read: an XML
    /// declaration may come.
    at_start: bool,
    standalone: bool,
    seen_doctype: bool,
    dtd: Dtd,
    stack: Vec<Open>,
    ns: Vec<(String, String)>,
    ents: Vec<Src>,
    expanded: u64,
    /// The character data run being collected, and where it started.
    chars: String,
    chars_len: u64,
    chars_pos: Position,
    chars_ready: bool,
    /// `]` characters just before the current point of a text run.
    brackets: u8,
    /// Next offset from the opening angle bracket and active quote on refill.
    partial_tag: Option<(usize, u8)>,
    /// Bytes after `cur` that a search for the end of a comment, PI,
    /// CDATA section or DOCTYPE has looked through: more input resumes
    /// the search there, not at the start of a long token.
    searched: usize,
    /// Where the DOCTYPE scan stopped for input, and whether it was in
    /// the internal subset.
    doctype_at: (usize, bool),
    /// One token may deliver a whole tag. Its spans live until the next token.
    pending: XEv,
    meta: EventMeta,
    /// Zero for the start element, then declarations, then attributes.
    field: usize,
    ev_buf: String,
    /// Scratch buffers reused across start tags.
    tag_buf: String,
    raw_attrs: Vec<AttrSpan>,
    resolved_attrs: Vec<(Ids, Span, ValSpan)>,
    ns_decls: Vec<(Span, Span)>,
    norm_open: Vec<String>,
    last_uri: u32,
    name_cache: NameCache,
    poisoned: bool,
    events: u64,
    /// The rest of a [`from_slice`](Self::from_slice) document that
    /// has not gone into the ring yet.
    rest: &'g [u8],
}

impl<'g, const N: usize> XmlReader<'g, N> {
    /// Names are numbered in session tables started from `grammars`'
    /// initial entries.
    ///
    /// ```
    /// use exi::{Step, xml::{XmlConfig, XmlReader}};
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let grammars = set.attach(&strings)?;
    /// let mut r = XmlReader::<64>::new(XmlConfig::new(), &grammars);
    /// assert!(matches!(r.next()?, Step::Event(exi::Event::StartDocument, _)));
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn new(cfg: XmlConfig, grammars: &'g Grammars<'g>) -> Self {
        let () = InputRing::<N>::VALID;
        let tables = SessionTables::new_for_reader(
            grammars.initial(),
            ValueRules::unbounded(),
            &cfg.limits,
        );
        XmlReader {
            ring: InputRing::new(),
            cfg,
            tables,
            enc: Enc::Unknown,
            in_decl: None,
            text: Cow::Owned(String::new()),
            cur: 0,
            line: 1,
            col: 1,
            bytes: 0,
            pending_cr: false,
            decode_err: None,
            ended: false,
            started: false,
            phase: XPhase::Prolog,
            at_start: true,
            standalone: false,
            seen_doctype: false,
            dtd: Dtd::default(),
            stack: Vec::new(),
            ns: Vec::new(),
            ents: Vec::new(),
            expanded: 0,
            chars: String::new(),
            chars_len: 0,
            chars_pos: Position::default(),
            chars_ready: false,
            brackets: 0,
            partial_tag: None,
            searched: 0,
            doctype_at: (9, false),
            pending: XEv::None,
            meta: EventMeta::default(),
            field: 0,
            ev_buf: String::new(),
            tag_buf: String::new(),
            raw_attrs: Vec::new(),
            resolved_attrs: Vec::new(),
            ns_decls: Vec::new(),
            norm_open: Vec::new(),
            last_uri: 0,
            name_cache: NameCache::new(),
            poisoned: false,
            events: 0,
            rest: &[],
        }
    }

    /// A reader of a whole document in memory. It never needs input.
    /// UTF-8 is parsed where it lies when it is valid, has no CR to
    /// normalize, and fits the token limit; other input goes through
    /// the ring as if fed.
    ///
    /// ```
    /// use exi::{Event, Step, xml::{XmlConfig, XmlReader}};
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let grammars = set.attach(&strings)?;
    /// let count = |xml: &[u8]| -> exi::Result<usize> {
    ///     let mut r = XmlReader::<64>::from_slice(XmlConfig::new(), &grammars, xml);
    ///     let mut n = 0;
    ///     while let Step::Event(e, _) = r.next()? {
    ///         n += usize::from(matches!(e, Event::Characters(_)));
    ///     }
    ///     Ok(n)
    /// };
    /// assert_eq!(count(b"<a>text</a>")?, 1);                  // borrowed
    /// let long = format!("<a>{}</a>\r\n", "x".repeat(200));
    /// assert_eq!(count(long.as_bytes())?, 1);                 // a CR, through a 64-byte ring
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn from_slice(
        cfg: XmlConfig,
        grammars: &'g Grammars<'g>,
        xml: &'g [u8],
    ) -> Self {
        let mut r = Self::new(cfg, grammars);
        let bytes = xml.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(xml);
        let (xml11, encoding) = sniff_decl(bytes);
        let text = (bytes.len() <= r.token_cap()
            && !bytes.contains(&b'\r')
            && !xml11
            && (r.cfg.ignore_encoding || encoding.is_none()))
            .then(|| scan::xml_utf8(bytes))
            .flatten();
        match text {
            Some(text) => {
                r.text = Cow::Borrowed(text);
                r.enc = Enc::Utf8;
                r.bytes = xml.len() as u64;
                r.ended = true;
            }
            None => r.rest = xml,
        }
        r
    }

    /// Same contract as [`Reader::feed`](crate::Reader::feed).
    ///
    /// ```
    /// use exi::{Step, xml::{XmlConfig, XmlReader}};
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let grammars = set.attach(&strings)?;
    /// let mut r = XmlReader::<64>::new(XmlConfig::new(), &grammars);
    /// assert_eq!(r.feed(b"<root/>"), 7);
    /// r.end_input();
    /// assert!(matches!(r.next()?, Step::Event(exi::Event::StartDocument, _)));
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn feed(&mut self, data: &[u8]) -> usize {
        self.ring.feed(data)
    }
    ///
    /// ```
    /// use exi::{Step, xml::{XmlConfig, XmlReader}};
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let grammars = set.attach(&strings)?;
    /// let mut r = XmlReader::<64>::new(XmlConfig::new(), &grammars);
    /// r.buffer()[..4].copy_from_slice(b"<a/>");
    /// r.commit(4);
    /// r.end_input();
    /// r.next()?;
    /// assert!(matches!(r.next()?, Step::Event(exi::Event::StartElement(_), _)));
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn buffer(&mut self) -> &mut [u8] {
        self.ring.buffer()
    }
    ///
    /// ```
    /// use exi::{Step, xml::{XmlConfig, XmlReader}};
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let grammars = set.attach(&strings)?;
    /// let mut r = XmlReader::<64>::new(XmlConfig::new(), &grammars);
    /// r.buffer()[..4].copy_from_slice(b"<a/>");
    /// r.commit(4);
    /// r.end_input();
    /// r.next()?;
    /// assert!(matches!(r.next()?, Step::Event(exi::Event::StartElement(_), _)));
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn commit(&mut self, n: usize) {
        self.ring.commit(n);
    }
    ///
    /// ```
    /// use exi::{Step, xml::{XmlConfig, XmlReader}};
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let grammars = set.attach(&strings)?;
    /// let mut r = XmlReader::<64>::new(XmlConfig::new(), &grammars);
    /// r.feed(b"<a");
    /// r.end_input();
    /// r.next()?;
    /// assert_eq!(r.next().unwrap_err().kind(), exi::ErrorKind::Xml);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn end_input(&mut self) {
        self.ended = true;
    }
    ///
    /// ```
    /// use exi::{Step, xml::{XmlConfig, XmlReader}};
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let grammars = set.attach(&strings)?;
    /// let mut r = XmlReader::<64>::new(XmlConfig::new(), &grammars);
    /// r.feed(b"<root/>");
    /// r.end_input();
    /// assert!(matches!(r.next()?, Step::Event(exi::Event::StartDocument, _)));
    /// assert!(matches!(r.next()?, Step::Event(exi::Event::StartElement(_), _)));
    /// # Ok::<(), exi::Error>(())
    /// ```
    #[allow(clippy::should_implement_trait)] // events borrow the reader: not an Iterator
    pub fn next(&mut self) -> Result<Step<'_>> {
        self.step()
    }
    ///
    /// ```
    /// use exi::{Step, xml::{XmlConfig, XmlReader}};
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let grammars = set.attach(&strings)?;
    /// let mut r = XmlReader::<64>::new(XmlConfig::new(), &grammars);
    /// assert_eq!(r.position().byte, 0);
    /// r.feed(b"<root>");
    /// r.next()?;
    /// assert!(matches!(r.next()?, Step::Event(exi::Event::StartElement(_), _)));
    /// assert_eq!(r.position().byte, 6);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn position(&self) -> Position {
        self.pos_now()
    }
    /// Whether the document is XML 1.1, known once the event after
    /// `StartDocument` has been returned. Give it to
    /// [`XmlWriterConfig::xml_1_1`](crate::xml::XmlWriterConfig::xml_1_1)
    /// to write the document as it was.
    ///
    /// ```
    /// use exi::xml::{XmlConfig, XmlReader};
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let grammars = set.attach(&strings)?;
    /// let mut r = XmlReader::<64>::new(XmlConfig::new(), &grammars);
    /// r.feed(b"<?xml version='1.1'?><a>&#8;</a>");
    /// r.next()?;                                               // StartDocument
    /// r.next()?;
    /// assert!(r.is_xml_1_1());
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn is_xml_1_1(&self) -> bool {
        self.dtd.xml11
    }
    ///
    /// ```
    /// use exi::{Step, xml::{XmlConfig, XmlReader}};
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let grammars = set.attach(&strings)?;
    /// let mut r = XmlReader::<64>::new(XmlConfig::new(), &grammars);
    /// r.feed(b"<root>");
    /// r.next()?;
    /// assert!(matches!(r.next()?, Step::Event(exi::Event::StartElement(_), _)));
    /// assert_eq!(r.depth(), 1);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn depth(&self) -> u32 {
        self.stack.len() as u32
    }
}

impl<const N: usize> EventSource for XmlReader<'_, N> {
    fn next(&mut self) -> Result<Step<'_>> {
        self.step()
    }
}

fn limit(detail: &'static str) -> Error {
    Error::new(ErrorKind::Limit, detail)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Enc {
    Unknown,
    Utf8,
    Utf16Le,
    Utf16Be,
    Latin1,
    Windows1252,
}

impl Enc {
    fn utf16(self) -> bool {
        matches!(self, Enc::Utf16Le | Enc::Utf16Be)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum XPhase {
    Prolog,
    Content,
    Epilog,
    /// ED queued.
    Done,
}

/// The replacement text of an entity being read.
struct Src {
    name: String,
    text: String,
    pos: usize,
    /// Open elements when the entity started: it must end with the same
    /// number.
    depth: usize,
}

#[derive(Clone, Debug)]
enum Entity {
    Internal(String),
    External,
    Unparsed,
}

#[derive(Clone, Debug)]
struct AttDef {
    name: String,
    cdata: bool,
    default: Option<String>,
}

#[derive(Default)]
struct Dtd {
    entities: BTreeMap<String, Entity>,
    pes: BTreeMap<String, Entity>,
    attlists: BTreeMap<String, Vec<AttDef>>,
    has_external: bool,
    /// The document is XML 1.1. Kept here since the rules for
    /// references need both.
    xml11: bool,
    unread_pe: bool,
}

impl Dtd {
    fn entity(&self, name: &str) -> Option<&Entity> {
        self.entities.get(name)
    }
    fn attdefs(&self, element: &str) -> &[AttDef] {
        self.attlists.get(element).map_or(&[], Vec::as_slice)
    }
}

type Span = (usize, usize);

/// Offsets in the input. A clean value needs no XML normalization.
#[derive(Clone, Copy)]
pub(crate) struct AttrSpan {
    pub(crate) name: Span,
    pub(crate) value: Span,
    pub(crate) clean: bool,
    pub(crate) declaration: bool,
}

impl AttrSpan {
    pub(crate) fn declared_prefix<'a>(&self, tag: &'a str) -> Result<&'a str> {
        let name = &tag[self.name.0..self.name.1];
        if name == "xmlns" {
            return Ok("");
        }
        name.strip_prefix("xmlns:")
            .filter(|p| is_ncname(p))
            .ok_or_else(|| xml_err("a namespace prefix that is not an NCName"))
    }
}

#[derive(Copy, Clone, Debug)]
enum ValSpan {
    Text(usize, usize),
    Ev(usize, usize),
}

/// A name's number in the session tables, which tells attributes apart,
/// and its global ids, which give its strings without going through the
/// session.
type Ids = (NameId, GlobalName);

struct Open {
    id: Ids,
    prefix: Option<Box<str>>,
    ns_mark: usize,
}

#[derive(Debug)]
enum XEv {
    None,
    SD,
    ED,
    SE(Ids, Span, bool),
    EE(Ids, Span),
    CH,
    Text(Span),
    CM(Span),
    PI(Span, Span),
    DT(Span, Span, Span, Span),
    ER(Span),
}

/// Borrowed namespace declarations and attributes of an opening tag.
/// See [`XmlReader::visit_elements`] for a complete example.
pub struct StartTag<'a> {
    name: Name<'a>,
    declarations: &'a [(Span, Span)],
    attrs: &'a [(Ids, Span, ValSpan)],
    tables: &'a SessionTables<'a>,
    text: &'a str,
    scratch: &'a str,
}

impl<'a> StartTag<'a> {
    fn visit(
        &self,
        meta: &EventMeta,
        visit: &mut impl FnMut(&Event<'_>, &EventMeta) -> Result<()>,
    ) -> Result<()> {
        visit(&Event::StartElement(self.name), meta)?;
        for ns in self.namespaces() {
            visit(&Event::Namespace(ns), meta)?;
        }
        for (name, value) in self.attributes() {
            visit(&Event::Attribute(name, Value::Str(value)), meta)?;
        }
        Ok(())
    }

    /// Namespace declarations in document order.
///
/// ```
/// use exi::xml::{XmlConfig, XmlReader};
/// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
/// # let strings = GlobalStrings::new(GlobalConfig::new())?;
/// # let set = GrammarSet::schemaless();
/// # let grammars = set.attach(&strings)?;
/// let mut r = XmlReader::<64>::new(XmlConfig::new(), &grammars);
/// r.feed(b"<s:a xmlns:s='urn:s' xmlns='urn:d'/>");
/// r.end_input();
/// r.visit_elements(1, |_, tag| {
///     if let Some(tag) = tag {
///         let ns: Vec<_> = tag.namespaces().map(|d| (d.prefix, d.local_element_ns)).collect();
///         assert_eq!(ns, [("s", true), ("", false)]);
///     }
///     Ok(())
/// })?;
/// # Ok::<(), exi::Error>(())
/// ```
    pub fn namespaces(&self) -> impl Iterator<Item = NsDecl<'a>> + '_ {
        self.declarations.iter().map(|&d| self.namespace(d))
    }

    fn namespace(&self, (p, u): (Span, Span)) -> NsDecl<'a> {
        let prefix = &self.scratch[p.0..p.1];
        let uri = &self.scratch[u.0..u.1];
        NsDecl {
            prefix,
            uri,
            local_element_ns: prefix == self.name.prefix().unwrap_or("")
                && uri == self.name.uri(),
        }
    }

    /// Attributes with resolved names and normalized values.
///
/// ```
/// use exi::xml::{XmlConfig, XmlReader};
/// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
/// # let strings = GlobalStrings::new(GlobalConfig::new())?;
/// # let set = GrammarSet::schemaless();
/// # let grammars = set.attach(&strings)?;
/// let mut r = XmlReader::<64>::new(XmlConfig::new(), &grammars);
/// r.feed(b"<a xmlns:p='urn:p' p:x='1' y=' a&amp;b '/>");
/// r.end_input();
/// r.visit_elements(1, |_, tag| {
///     if let Some(tag) = tag {
///         let at: Vec<_> = tag.attributes().map(|(n, v)| (n.uri(), n.local_name(), v)).collect();
///         assert_eq!(at, [("urn:p", "x", "1"), ("", "y", " a&b ")]);
///     }
///     Ok(())
/// })?;
/// # Ok::<(), exi::Error>(())
/// ```
    pub fn attributes(&self) -> impl Iterator<Item = (Name<'_>, &str)> {
        self.attrs.iter().map(|&(id, p, v)| {
            let name = xname(self.tables, id, &self.scratch[p.0..p.1]);
            let value = match v {
                ValSpan::Text(a, b) => &self.text[a..b],
                ValSpan::Ev(a, b) => &self.scratch[a..b],
            };
            (name, value)
        })
    }
}

/// What one parsing step did.
enum P {
    Again,
    Produced,
    Need,
}

fn xname<'a>(
    t: &'a SessionTables<'_>,
    (_, global): Ids,
    prefix: &'a str,
) -> Name<'a> {
    let pool = t.global_ref();
    let n = Name::new(
        pool.uris().resolve(global.uri),
        pool.locals().resolve(global.local),
    );
    let n = if prefix.is_empty() { n } else { n.with_prefix(prefix) };
    n.with_ids(None, Some(global)).with_pool(pool)
}

impl<'g, const N: usize> XmlReader<'g, N> {
    fn push_ev_str(&mut self, s: &str) -> Span {
        if s.is_empty() {
            return (0, 0);
        }
        let start = self.ev_buf.len();
        self.ev_buf.push_str(s);
        (start, self.ev_buf.len())
    }

    fn emit(&mut self, ev: XEv, depth: u32, pos: Position) {
        self.pending = ev;
        self.meta =
            EventMeta { depth, position: pos, flags: ValueFlags::empty() };
    }
}
