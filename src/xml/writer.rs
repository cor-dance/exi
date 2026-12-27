// src/xml/writer.rs
//
// XML 1.0 text writer
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! # What it writes
//!
//! UTF-8, without a byte order mark, with LF line ends, and no
//! whitespace of its own.
//!
//! | Item | Written as |
//! |---|---|
//! | Declaration | `<?xml version="1.0" encoding="UTF-8"?>` when configured; always for XML 1.1 ([`XmlWriterConfig::xml_1_1`]) |
//! | Start tag | `<name`, namespace declarations, attributes, then `>`; an element with no content is `<name/>` |
//! | Text | `&` as `&amp;`, `<` as `&lt;`, `>` as `&gt;`, CR as `&#13;`; in XML 1.1 also control characters, NEL and U+2028 as character references; typed values in their canonical lexical form ([`Value::write_lexical`](crate::Value::write_lexical)) |
//! | Attribute value | in `"`; `&`, `<`, `"` escaped as `&amp;`, `&lt;`, `&quot;`; tab, LF and CR as `&#9;`, `&#10;`, `&#13;`, so the value survives attribute normalization |
//! | Comment | `<!--text-->` |
//! | PI | `<?target data?>`, or `<?target?>` when the data is empty |
//! | DOCTYPE | `<!DOCTYPE name PUBLIC "p" "s" [subset]>`, with each part present only when not empty (`SYSTEM "s"` when there is no public id); a system id holding `"` is written in `'` |
//! | Entity reference | `&name;` |
//!
//! Errors (`ErrorKind::Xml`): text, attribute values, comments, PI
//! data or a DOCTYPE holding a character outside XML `Char`, or in XML
//! 1.1 markup holding a control character; a comment
//! containing `--` or ending with `-`; PI data containing `?>`; a PI
//! target `xml` in any case; element and attribute names that are not
//! QNames; entity and DOCTYPE names that are not Names; a public id
//! with a character outside `PubidChar`; a system id holding both `"`
//! and `'`.
//!
//! Errors (`ErrorKind::State`): a second document element (unless
//! [`XmlWriterConfig::fragment`]), a DOCTYPE once the document element
//! has begun, and text or an entity reference outside the document
//! element (unless `fragment`). `EndElement` closes the innermost open
//! element whatever name the event carries: events from a reader are
//! already paired.
//!
//! # Prefixes
//!
//! | [`PrefixPolicy`] | Behaviour |
//! |---|---|
//! | `Generate` (default) | NS events are ignored. An element in a namespace is written with no prefix, declaring `xmlns="uri"` where the default namespace changes; an element in no namespace inside a default namespace gets `xmlns=""`. An attribute in a namespace uses a prefix already bound to its URI, else a new one declared on its element: the name's own prefix when it is free there, else `ns1`, `ns2`, … (the lowest number not in scope). The XML namespace always uses `xml` and is never declared |
//! | `FromEvents` | Prefixes and declarations as the events give them (streams with `Preserve.prefixes`). A name whose prefix is not declared in scope is written as `Generate` would |

use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::chars::{
    escape_attribute, escape_text, is_char, is_char_1_1, is_name, is_ncname,
    is_pubid_char, is_restricted_char,
};
use crate::coding::Sink;
use crate::engine::lexical_string;
use crate::event::Event;
use crate::name::{Name, OwnedName};
use crate::stream::EventSink;
use crate::{Error, ErrorKind, Result, Value};

mod tag;

use super::{XML_NS, lookup_ns, xml_err};

fn state(detail: &'static str) -> Error {
    Error::new(ErrorKind::State, detail)
}

fn check_chars(s: &str) -> Result<()> {
    if s.chars().all(is_char) {
        Ok(())
    } else {
        Err(xml_err("a character outside XML Char"))
    }
}

/// For XML 1.1, `escaped` with its control characters and the line ends
/// XML 1.0 does not have as character references too.
pub(crate) fn escape_1_1(escaped: Cow<'_, str>, xml11: bool) -> Cow<'_, str> {
    let special =
        |c| is_restricted_char(c) || matches!(c, '\u{85}' | '\u{2028}');
    if !xml11 || !escaped.contains(special) {
        return escaped;
    }
    let mut out = String::new();
    for c in escaped.chars() {
        if special(c) {
            out.push_str(&format!("&#{};", u32::from(c)));
        } else {
            out.push(c);
        }
    }
    Cow::Owned(out)
}

fn check_qname(n: Name<'_>) -> Result<()> {
    let prefix_ok = n.prefix().is_none_or(|p| p.is_empty() || is_ncname(p));
    if is_ncname(n.local_name()) && prefix_ok {
        Ok(())
    } else {
        Err(xml_err("a name that is not a QName"))
    }
}

/// How prefixes are chosen (module documentation).
///
/// ```
/// use exi::{EventSink, Name, xml::{PrefixPolicy, XmlWriter, XmlWriterConfig}};
/// let write = |p| -> exi::Result<Vec<u8>> {
///     let mut w = XmlWriter::new(Vec::new(), XmlWriterConfig::new().prefixes(p));
///     w.start_element(Name::new("urn:x", "a").with_prefix("x"))?;
///     w.namespace("x", "urn:x")?;
///     w.end_element()?;
///     w.end_document()?;
///     Ok(w.into_sink())
/// };
/// assert_eq!(write(PrefixPolicy::FromEvents)?, br#"<x:a xmlns:x="urn:x"/>"#);
/// assert_eq!(write(PrefixPolicy::Generate)?, br#"<a xmlns="urn:x"/>"#);
/// # Ok::<(), exi::Error>(())
/// ```
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum PrefixPolicy {
    #[default]
    Generate,
    FromEvents,
}

/// Configuration for an [`XmlWriter`].
#[derive(Clone, Debug, Default)]
pub struct XmlWriterConfig {
    declaration: bool,
    prefixes: PrefixPolicy,
    fragment: bool,
    xml11: bool,
}

impl XmlWriterConfig {
    ///
    /// ```
    /// use exi::{EventSink, xml::{XmlWriter, XmlWriterConfig}};
    /// let mut w = XmlWriter::new(Vec::new(), XmlWriterConfig::new());
    /// w.start_element("a")?;
    /// w.end_element()?;
    /// w.end_document()?;
    /// assert_eq!(w.into_sink(), b"<a/>");
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn new() -> Self {
        XmlWriterConfig {
            declaration: false,
            prefixes: PrefixPolicy::Generate,
            fragment: false,
            xml11: false,
        }
    }
    /// Write the XML declaration first (default off).
    ///
    /// ```
    /// use exi::{EventSink, xml::{XmlWriter, XmlWriterConfig}};
    /// let cfg = XmlWriterConfig::new().declaration(true);
    /// let mut w = XmlWriter::new(Vec::new(), cfg);
    /// w.start_element("a")?;
    /// w.end_element()?;
    /// assert!(w.into_sink().starts_with(b"<?xml "));
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn declaration(self, on: bool) -> Self {
        XmlWriterConfig { declaration: on, ..self }
    }
    ///
    /// ```
    /// use exi::{EventSink, xml::{XmlWriter, XmlWriterConfig}};
    /// use exi::xml::PrefixPolicy;
    /// let cfg = XmlWriterConfig::new().prefixes(PrefixPolicy::FromEvents);
    /// let mut w = XmlWriter::new(Vec::new(), cfg);
    /// w.start_element("a")?;
    /// w.namespace("p", "urn:p")?;
    /// w.end_element()?;
    /// assert_eq!(w.into_sink(), br#"<a xmlns:p="urn:p"/>"#);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn prefixes(self, p: PrefixPolicy) -> Self {
        XmlWriterConfig { prefixes: p, ..self }
    }
    /// Allow any number of top-level elements, as an EXI fragment has,
    /// and text beside them (default off: one document element). The
    /// output is then not an XML document but a well-formed external
    /// parsed entity.
    ///
    /// ```
    /// use exi::{EventSink, xml::{XmlWriter, XmlWriterConfig}};
    /// let mut w = XmlWriter::new(Vec::new(), XmlWriterConfig::new().fragment(true));
    /// w.start_element("a")?;
    /// w.end_element()?;
    /// w.text("x < y")?;
    /// w.start_element("a")?;
    /// w.end_element()?;
    /// assert_eq!(w.into_sink(), b"<a/>x &lt; y<a/>");
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn fragment(self, on: bool) -> Self {
        XmlWriterConfig { fragment: on, ..self }
    }
    /// Write XML 1.1 (default off: XML 1.0). It can hold control
    /// characters, as character references, and take a prefix's binding
    /// away. XML 1.0 can do neither: such a character is an error, and
    /// the prefix stays bound. The XML declaration is always written,
    /// since text without one is XML 1.0.
    ///
    /// ```
    /// use exi::{EventSink, ErrorKind, xml::{PrefixPolicy, XmlWriter, XmlWriterConfig}};
    /// let write = |xml11| -> exi::Result<String> {
    ///     let cfg = XmlWriterConfig::new().prefixes(PrefixPolicy::FromEvents).xml_1_1(xml11);
    ///     let mut w = XmlWriter::new(Vec::new(), cfg);
    ///     w.start_element("a")?;
    ///     w.namespace("p", "urn:p")?;
    ///     w.start_element("b")?;
    ///     w.namespace("p", "")?;
    ///     w.end_element()?;
    ///     if xml11 { w.text("\u{1}\u{85}")?; }
    ///     w.end_element()?;
    ///     Ok(String::from_utf8(w.into_sink()).unwrap())
    /// };
    /// assert_eq!(write(false)?, r#"<a xmlns:p="urn:p"><b/></a>"#);
    /// assert_eq!(write(true)?, concat!(
    ///     r#"<?xml version="1.1" encoding="UTF-8"?>"#,
    ///     r#"<a xmlns:p="urn:p"><b xmlns:p=""/>&#1;&#133;</a>"#));
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn xml_1_1(self, on: bool) -> Self {
        XmlWriterConfig { xml11: on, ..self }
    }
}

/// Writes events as XML text.
///
/// ```
/// use exi::xml::{XmlWriter, XmlWriterConfig};
/// use exi::{EventSink, Value};
/// let mut w = XmlWriter::new(Vec::new(), XmlWriterConfig::new());
/// w.start_element(("http://www.w3.org/1999/xhtml", "p"))?;
/// w.attribute("title", "a\"b\n<c>&")?;
/// w.text("x < y & z > w\r")?;
/// w.start_element(("http://www.w3.org/2000/svg", "svg"))?;
/// w.attribute(("http://www.w3.org/1999/xlink", "href"), "#a")?;
/// w.attribute(("http://www.w3.org/XML/1998/namespace", "lang"), "en")?;
/// w.end_element()?;
/// w.start_element("plain")?;
/// w.end_element()?;
/// w.text(Value::Int(-3))?;
/// w.end_element()?;
/// w.end_document()?;
/// assert_eq!(String::from_utf8(w.into_sink()).unwrap(), concat!(
///     r#"<p xmlns="http://www.w3.org/1999/xhtml" title="a&quot;b&#10;&lt;c>&amp;">"#,
///     "x &lt; y &amp; z &gt; w&#13;",
///     r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:ns1="http://www.w3.org/1999/xlink" ns1:href="#a" xml:lang="en"/>"##,
///     r#"<plain xmlns=""/>-3</p>"#));
/// # Ok::<(), exi::Error>(())
/// ```
///
/// A `QName` attribute value (such as `xsi:type` decoded without
/// `Preserve.prefixes`) gets a prefix and namespace declaration when
/// its URI is non-empty.
///
/// ```
/// use exi::xml::{XmlWriter, XmlWriterConfig};
/// use exi::{EventSink, Name, Value};
/// let mut w = XmlWriter::new(Vec::new(), XmlWriterConfig::new());
/// w.start_element("n")?;
/// w.attribute(
///     ("http://www.w3.org/2001/XMLSchema-instance", "type"),
///     Value::QName(Name::new("http://www.w3.org/2001/XMLSchema", "int")),
/// )?;
/// w.end_element()?;
/// w.end_document()?;
/// assert_eq!(
///     String::from_utf8(w.into_sink()).unwrap(),
///     r#"<n xmlns:ns1="http://www.w3.org/2001/XMLSchema-instance" xmlns:xs="http://www.w3.org/2001/XMLSchema" ns1:type="xs:int"/>"#,
/// );
/// # Ok::<(), exi::Error>(())
/// ```
///
/// A shadowed prefix returns to its outer binding when the element
/// closes.
///
/// ```
/// use exi::xml::{PrefixPolicy, XmlWriter, XmlWriterConfig};
/// use exi::EventSink;
/// let config = XmlWriterConfig::new().prefixes(PrefixPolicy::FromEvents);
/// let mut w = XmlWriter::new(Vec::new(), config);
/// w.start_element("root")?;
/// w.namespace("p", "urn:outer")?;
/// w.start_element("child")?;
/// w.namespace("p", "urn:inner")?;
/// w.attribute(("urn:outer", "a"), "x")?;
/// w.attribute(("urn:inner", "b"), "y")?;
/// w.end_element()?;
/// w.start_element("sibling")?;
/// w.attribute(("urn:outer", "a"), "z")?;
/// w.end_element()?;
/// w.end_element()?;
/// w.end_document()?;
/// assert_eq!(w.into_sink(), br#"<root xmlns:p="urn:outer"><child xmlns:p="urn:inner" xmlns:ns1="urn:outer" ns1:a="x" p:b="y"/><sibling p:a="z"/></root>"#);
/// # Ok::<(), exi::Error>(())
/// ```
///
/// What cannot be written.
///
/// ```
/// use exi::xml::{XmlWriter, XmlWriterConfig};
/// use exi::{Doctype, Event, EventSink, ErrorKind};
/// let fails = |f: &dyn Fn(&mut XmlWriter<Vec<u8>>) -> exi::Result<()>| {
///     let mut w = XmlWriter::new(Vec::new(), XmlWriterConfig::new());
///     w.start_element("r").unwrap();
///     f(&mut w).unwrap_err().kind()
/// };
/// assert_eq!(fails(&|w| w.comment("a -- b")), ErrorKind::Xml);
/// assert_eq!(fails(&|w| w.comment("ends -")), ErrorKind::Xml);
/// assert_eq!(fails(&|w| w.processing_instruction("p", "a ?> b")), ErrorKind::Xml);
/// assert_eq!(fails(&|w| w.processing_instruction("XML", "")), ErrorKind::Xml);
/// assert_eq!(fails(&|w| w.text("\u{0}")), ErrorKind::Xml);
/// assert_eq!(fails(&|w| w.start_element("not a name")), ErrorKind::Xml);
/// assert_eq!(fails(&|w| w.event(&Event::EntityReference("not a name"))), ErrorKind::Xml);
/// let doctype = |public_id, system_id| Event::Doctype(Doctype { name: "r", public_id, system_id, text: "" });
/// assert_eq!(fails(&|w| w.event(&doctype("", ""))), ErrorKind::State); // after the root began
/// let before = |e: &Event| XmlWriter::new(Vec::new(), XmlWriterConfig::new()).event(e).map_err(|e| e.kind());
/// assert_eq!(before(&doctype("a\"b", "")), Err(ErrorKind::Xml));      // not a PubidChar
/// assert_eq!(before(&doctype("", "a\"b'c")), Err(ErrorKind::Xml));    // both quotes
/// assert_eq!(before(&Event::EntityReference("e")), Err(ErrorKind::State)); // outside the root
/// # Ok::<(), exi::Error>(())
/// ```
///
/// One document element, unless the config allows a fragment (EXI
/// fragments have any number).
///
/// ```
/// use exi::xml::{XmlWriter, XmlWriterConfig};
/// use exi::{EventSink, ErrorKind};
/// let two = |cfg| {
///     let mut w = XmlWriter::new(Vec::new(), cfg);
///     w.start_element("a")?;
///     w.end_element()?;
///     w.start_element("b")?;
///     w.end_element()?;
///     w.end_document()?;
///     Ok::<_, exi::Error>(w.into_sink())
/// };
/// assert_eq!(two(XmlWriterConfig::new()).unwrap_err().kind(), ErrorKind::State);
/// assert_eq!(two(XmlWriterConfig::new().fragment(true))?, b"<a/><b/>");
/// # Ok::<(), exi::Error>(())
/// ```
pub struct XmlWriter<S: Sink> {
    sink: S,
    cfg: XmlWriterConfig,
    begun: bool,
    done: bool,
    /// A top-level element has begun.
    rooted: bool,
    /// Bindings in scope: prefix ("" for the default namespace) and
    /// URI.
    bindings: Vec<(String, String)>,
    /// Open elements: the written name and the bindings length before
    /// the element.
    stack: Vec<(String, usize)>,
    open: Option<OpenTag>,
}

struct OpenTag {
    name: OwnedName,
    /// Declarations from NS events (`FromEvents`).
    ns: Vec<(String, String)>,
    attrs: Vec<(OwnedName, AttrValue)>,
}

enum AttrValue {
    Text(String),
    QName(OwnedName),
}

impl<S: Sink> XmlWriter<S> {
    ///
    /// ```
    /// use exi::{EventSink, xml::{XmlWriter, XmlWriterConfig}};
    /// assert!(XmlWriter::new(Vec::new(), XmlWriterConfig::new()).into_sink().is_empty());
    /// ```
    pub fn new(sink: S, cfg: XmlWriterConfig) -> Self {
        XmlWriter {
            sink,
            cfg,
            begun: false,
            done: false,
            rooted: false,
            bindings: Vec::new(),
            stack: Vec::new(),
            open: None,
        }
    }
    /// Ends the document: an error while elements are open. The
    /// `EndDocument` event does the same.
    ///
    /// ```
    /// use exi::{EventSink, xml::{XmlWriter, XmlWriterConfig}};
    /// let mut w = XmlWriter::new(Vec::new(), XmlWriterConfig::new());
    /// w.start_element("a")?;
    /// assert_eq!(w.end_document().unwrap_err().kind(), exi::ErrorKind::State);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn end_document(&mut self) -> Result<()> {
        self.end_doc()
    }
    ///
    /// ```
    /// use exi::{EventSink, xml::{XmlWriter, XmlWriterConfig}};
    /// let w = XmlWriter::new(b"prefix".to_vec(), XmlWriterConfig::new());
    /// assert_eq!(w.into_sink(), b"prefix");
    /// ```
    pub fn into_sink(self) -> S {
        self.sink
    }
}

impl<S: Sink> EventSink for XmlWriter<S> {
    fn event(&mut self, ev: &Event<'_>) -> Result<()> {
        self.begin()?;
        match *ev {
            Event::StartDocument | Event::SelfContained => Ok(()),
            Event::EndDocument => self.end_doc(),
            Event::StartElement(n) => {
                check_qname(n)?;
                if self.open.is_none() && self.stack.is_empty() {
                    if self.rooted && !self.cfg.fragment {
                        return Err(state("a second document element"));
                    }
                    self.rooted = true;
                }
                self.close_tag(false)?;
                self.open = Some(OpenTag {
                    name: n.to_owned(),
                    ns: Vec::new(),
                    attrs: Vec::new(),
                });
                Ok(())
            }
            Event::Namespace(ns) => {
                if self.cfg.prefixes == PrefixPolicy::FromEvents {
                    // XML 1.0 cannot take a prefix's binding away.
                    let written = self.cfg.xml11
                        || ns.prefix.is_empty()
                        || !ns.uri.is_empty();
                    if let Some(t) = self.open.as_mut().filter(|_| written) {
                        t.ns.push((ns.prefix.into(), ns.uri.into()));
                    }
                }
                Ok(())
            }
            Event::Attribute(n, v) => {
                check_qname(n)?;
                let value = match v {
                    Value::QName(q) => {
                        check_qname(q)?;
                        AttrValue::QName(q.to_owned())
                    }
                    _ => {
                        let text = lexical_string(&v)?;
                        self.check_text(&text)?;
                        AttrValue::Text(text)
                    }
                };
                match &mut self.open {
                    Some(t) => {
                        t.attrs.push((n.to_owned(), value));
                        Ok(())
                    }
                    None => Err(state("attribute after content")),
                }
            }
            Event::EndElement(_) => {
                if self.open.is_some() {
                    return self.close_tag(true);
                }
                let (name, mark) = self.stack.pop().ok_or_else(|| {
                    state("end_element with no element open")
                })?;
                self.bindings.truncate(mark);
                self.put(&format!("</{name}>"))
            }
            Event::Characters(v) => {
                let owned;
                let text = match v.as_str() {
                    Some(text) => text,
                    None => {
                        owned = lexical_string(&v)?;
                        &owned
                    }
                };
                self.check_text(text)?;
                self.close_tag(false)?;
                if self.stack.is_empty() && !self.cfg.fragment {
                    return Err(state(
                        "character data outside the document element",
                    ));
                }
                self.put(&escape_1_1(escape_text(text), self.cfg.xml11))
            }
            Event::Comment(c) => {
                self.check_literal(c)?;
                if c.contains("--") || c.ends_with('-') {
                    return Err(xml_err(
                        "a comment holding -- or ending with -",
                    ));
                }
                self.close_tag(false)?;
                self.put(&format!("<!--{c}-->"))
            }
            Event::ProcessingInstruction { target, data } => {
                self.check_literal(data)?;
                if !is_ncname(target)
                    || target.eq_ignore_ascii_case("xml")
                    || data.contains("?>")
                {
                    return Err(xml_err(
                        "a PI target that is not a name or is xml, or data holding ?>",
                    ));
                }
                self.close_tag(false)?;
                if data.is_empty() {
                    self.put(&format!("<?{target}?>"))
                } else {
                    self.put(&format!("<?{target} {data}?>"))
                }
            }
            Event::Doctype(d) => {
                if self.rooted {
                    return Err(state("a DOCTYPE after the document element"));
                }
                if !is_name(d.name)
                    || !d.public_id.chars().all(is_pubid_char)
                    || (d.system_id.contains('"')
                        && d.system_id.contains('\''))
                {
                    return Err(xml_err(
                        "a DOCTYPE name, public id or system id that cannot be written",
                    ));
                }
                self.check_literal(d.system_id)?;
                self.check_literal(d.text)?;
                let q = if d.system_id.contains('"') { '\'' } else { '"' };
                let mut out = format!("<!DOCTYPE {}", d.name);
                if !d.public_id.is_empty() {
                    out.push_str(&format!(
                        " PUBLIC \"{}\" {q}{}{q}",
                        d.public_id, d.system_id
                    ));
                } else if !d.system_id.is_empty() {
                    out.push_str(&format!(" SYSTEM {q}{}{q}", d.system_id));
                }
                if !d.text.is_empty() {
                    out.push_str(&format!(" [{}]", d.text));
                }
                out.push('>');
                self.put(&out)
            }
            Event::EntityReference(name) => {
                if !is_name(name) {
                    return Err(xml_err("an entity name that is not a Name"));
                }
                self.close_tag(false)?;
                if self.stack.is_empty() && !self.cfg.fragment {
                    return Err(state(
                        "an entity reference outside the document element",
                    ));
                }
                self.put(&format!("&{name};"))
            }
        }
    }
}

impl<S: Sink> XmlWriter<S> {
    /// The sink, for the C API's accumulating writer.
    #[cfg(feature = "capi")]
    pub(crate) fn sink_mut(&mut self) -> &mut S {
        &mut self.sink
    }

    fn put(&mut self, s: &str) -> Result<()> {
        self.sink.write(s.as_bytes())
    }

    /// Checks text that can hold character references.
    fn check_text(&self, s: &str) -> Result<()> {
        if self.cfg.xml11 && s.chars().all(is_char_1_1) {
            return Ok(());
        }
        check_chars(s)
    }

    /// Checks markup, which is written as it is.
    fn check_literal(&self, s: &str) -> Result<()> {
        if self.cfg.xml11 && s.contains(is_restricted_char) {
            return Err(xml_err("a control character in markup"));
        }
        check_chars(s)
    }

    fn begin(&mut self) -> Result<()> {
        if !self.begun {
            self.begun = true;
            if self.cfg.xml11 {
                self.put("<?xml version=\"1.1\" encoding=\"UTF-8\"?>")?;
            } else if self.cfg.declaration {
                self.put("<?xml version=\"1.0\" encoding=\"UTF-8\"?>")?;
            }
        }
        if self.done {
            return Err(state("event after the end of the document"));
        }
        Ok(())
    }

    fn end_doc(&mut self) -> Result<()> {
        self.begin()?;
        if self.open.is_some() || !self.stack.is_empty() {
            return Err(state("end_document while elements are open"));
        }
        self.done = true;
        Ok(())
    }
}

/// An [`XmlWriter`] over a boxed sink, compiled in this crate once, as
/// [`DynWriter`](crate::DynWriter) is for EXI.
///
/// ```
/// use exi::{EventSink, xml::{DynXmlWriter, XmlWriterConfig}};
/// let mut out = Vec::new();
/// let mut w = DynXmlWriter::new(Box::new(&mut out), XmlWriterConfig::new());
/// w.start_element("a")?;
/// w.end_element()?;
/// w.end_document()?;
/// drop(w);
/// assert_eq!(out, b"<a/>");
/// # Ok::<(), exi::Error>(())
/// ```
pub struct DynXmlWriter<'s>(XmlWriter<Box<dyn Sink + 's>>);

impl<'s> DynXmlWriter<'s> {
    /// See [`XmlWriter::new`].
    pub fn new(sink: Box<dyn Sink + 's>, cfg: XmlWriterConfig) -> Self {
        DynXmlWriter(XmlWriter::new(sink, cfg))
    }
    /// See [`XmlWriter::end_document`].
    ///
    /// # Errors
    ///
    /// Those of [`XmlWriter::end_document`].
    pub fn end_document(&mut self) -> Result<()> {
        self.0.end_document()
    }
}

impl EventSink for DynXmlWriter<'_> {
    fn event(&mut self, ev: &Event<'_>) -> Result<()> {
        self.0.event(ev)
    }
}
