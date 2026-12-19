// src/xml/reader/delivery.rs
//
// XML visitors and delivery of staged events
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use super::*;

impl<'g, const N: usize> XmlReader<'g, N> {
    /// Visits element boundaries at `depth` in a whole XML document,
    /// read as [`from_slice`](Self::from_slice) reads it.
    ///
    /// ```
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// use exi::xml::{XmlConfig, XmlReader};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let g = set.attach(&strings)?;
    /// let mut opened = 0;
    /// XmlReader::<4096>::visit_document(XmlConfig::new(), &g, b"<root/>", 1, |_, tag| {
    ///     opened += usize::from(tag.is_some());
    ///     Ok(())
    /// })?;
    /// assert_eq!(opened, 1);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn visit_document(
        cfg: XmlConfig,
        grammars: &'g Grammars<'g>,
        xml: &'g [u8],
        depth: u32,
        visit: impl FnMut(Name<'_>, Option<StartTag<'_>>) -> Result<()>,
    ) -> Result<()> {
        let mut r = Self::from_slice(cfg, grammars, xml);
        r.visit_elements(depth, visit).map(|_| ())
    }

    /// Reports complete element boundaries at `depth` (the root is 1).
    /// The callback receives `Some(tag)` on open and `None` on close, including
    /// both calls for an empty element. Descendants still undergo XML parsing.
    /// Refill after `NeedInput`. A callback error stops and poisons the reader.
    ///
    /// ```
    /// use exi::xml::{XmlConfig, XmlReader};
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let grammars = set.attach(&strings)?;
    /// let mut r = XmlReader::<64>::new(XmlConfig::new(), &grammars);
    /// r.feed(b"<stream><message to='a'><body/></message></stream>");
    /// r.end_input();
    /// let mut count = 0;
    /// r.visit_elements(2, |name, tag| {
    ///     assert!(name.is("", "message"));
    ///     if let Some(tag) = tag {
    ///         assert_eq!(tag.attributes().next().unwrap().1, "a");
    ///     }
    ///     count += 1;
    ///     Ok(())
    /// })?;
    /// assert_eq!(count, 2);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn visit_elements(
        &mut self,
        depth: u32,
        mut visit: impl FnMut(Name<'_>, Option<StartTag<'_>>) -> Result<()>,
    ) -> Result<crate::Status> {
        loop {
            if let Some(status) = self.prepare()? {
                return Ok(status);
            }
            let (id, prefix, open) = match self.pending {
                XEv::SE(id, p, empty) => {
                    let selected = self.field == 0 && self.meta.depth == depth;
                    self.finish_tag(id, p, empty);
                    if !selected {
                        continue;
                    }
                    (id, p, true)
                }
                XEv::EE(id, p)
                    if depth.checked_sub(1) == Some(self.meta.depth) =>
                {
                    self.events += 1;
                    self.pending = XEv::None;
                    (id, p, false)
                }
                _ => {
                    self.events += 1;
                    self.pending = XEv::None;
                    continue;
                }
            };
            let name =
                xname(&self.tables, id, &self.ev_buf[prefix.0..prefix.1]);
            if let Err(error) = visit(name, open.then(|| self.tag(name))) {
                self.poisoned = true;
                return Err(error);
            }
        }
    }

    /// Visits all available events with their positions, in [`Self::next`] order.
    /// The callback borrows each field directly from the resolved tag.
    /// Refill after `NeedInput`. A callback error stops and poisons the reader.
    ///
    /// ```
    /// use exi::{Event, Status, xml::{XmlConfig, XmlReader}};
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let g = set.attach(&strings)?;
    /// let mut r: XmlReader = XmlReader::new(XmlConfig::new(), &g);
    /// r.feed(b"<r a='1'/>");
    /// r.end_input();
    /// let mut count = 0;
    /// let status = r.visit(|event, meta| {
    ///     if let Event::Attribute(..) = event {
    ///         assert_eq!(meta.depth, 1);
    ///         count += 1;
    ///     }
    ///     Ok(())
    /// })?;
    /// assert_eq!((status, count), (Status::End, 1));
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn visit(
        &mut self,
        mut visit: impl FnMut(&Event<'_>, &EventMeta) -> Result<()>,
    ) -> Result<crate::Status> {
        // Events the whole-document reader delivered before it left
        // the document to this one, which gives the same events.
        let mut skip = 0;
        if let Some((s, bytes)) = self.whole_text() {
            let opts = whole::Options {
                ignore_blanks: false,
                comments: self.cfg.report_comments,
                pis: self.cfg.report_pis,
                split_text: true,
                limits: self.cfg.limits,
            };
            let mut t = whole::Events::new(s, bytes, &mut visit);
            let read = t.read(opts);
            if let Some(error) = t.error {
                self.poisoned = true;
                return Err(error);
            }
            if read.is_some() {
                self.started = true;
                self.phase = XPhase::Done;
                self.events = t.events;
                self.bytes = bytes;
                (self.line, self.col) = t.end();
                return Ok(crate::Status::End);
            }
            skip = t.delivered;
        }
        let mut visit = |ev: &Event<'_>, meta: &EventMeta| {
            if skip > 0 {
                skip -= 1;
                return Ok(());
            }
            visit(ev, meta)
        };
        loop {
            if let Some(status) = self.prepare()? {
                return Ok(status);
            }
            let meta = self.meta;
            let result = match self.pending {
                XEv::SE(id, p, empty) if self.field == 0 => {
                    self.finish_tag(id, p, empty);
                    let name = xname(&self.tables, id, &self.ev_buf[p.0..p.1]);
                    self.tag(name).visit(&meta, &mut visit)
                }
                _ => visit(&self.take_event(), &meta),
            };
            if let Err(error) = result {
                self.poisoned = true;
                return Err(error);
            }
        }
    }

    fn finish_tag(&mut self, id: Ids, prefix: Span, empty: bool) {
        self.events += (1 + self.ns_decls.len() + self.resolved_attrs.len()
            - self.field) as u64;
        self.field = 0;
        self.pending = if empty {
            self.meta.depth -= 1;
            XEv::EE(id, prefix)
        } else {
            XEv::None
        };
    }

    #[inline]
    fn tag<'a>(&'a self, name: Name<'a>) -> StartTag<'a> {
        StartTag {
            name,
            declarations: &self.ns_decls,
            attrs: &self.resolved_attrs,
            tables: &self.tables,
            text: &self.text,
            scratch: &self.ev_buf,
        }
    }

    #[inline]
    fn prepare(&mut self) -> Result<Option<crate::Status>> {
        if self.poisoned {
            return Err(Error::new(
                ErrorKind::State,
                "the reader is poisoned by an earlier error",
            ));
        }
        if !matches!(self.pending, XEv::None) {
            return Ok(None);
        }
        if self.chars_ready {
            self.chars.clear();
            self.chars_ready = false;
        }
        self.ev_buf.clear();
        if self.phase == XPhase::Done {
            return Ok(Some(crate::Status::End));
        }
        if !self.started {
            self.started = true;
            self.emit(XEv::SD, 0, self.pos_now());
            return Ok(None);
        }
        loop {
            if !self.ring.is_empty() || self.pending_cr {
                self.compact_text();
                self.decode_input();
            }
            return match self.produce() {
                Ok(true) => Ok(None),
                Ok(false) if !self.rest.is_empty() => {
                    // A `from_slice` document feeds itself.
                    let n = self.ring.feed(self.rest);
                    self.rest = &self.rest[n..];
                    self.ended = self.rest.is_empty();
                    continue;
                }
                Ok(false) => Ok(Some(crate::Status::NeedInput)),
                Err(e) => {
                    self.poisoned = true;
                    Err(if e.position() == Position::default() {
                        e.at(self.pos_now())
                    } else {
                        e
                    })
                }
            };
        }
    }

    pub(super) fn step(&mut self) -> Result<Step<'_>> {
        if let Some(status) = self.prepare()? {
            return Ok(match status {
                crate::Status::End => Step::End,
                crate::Status::NeedInput => Step::NeedInput,
            });
        }
        let meta = self.meta;
        Ok(Step::Event(self.take_event(), meta))
    }

    #[inline(always)]
    fn take_event(&mut self) -> Event<'_> {
        if let XEv::SE(id, prefix, empty) = self.pending {
            let i = self.field;
            let declarations = self.ns_decls.len();
            if i == declarations + self.resolved_attrs.len() {
                self.finish_tag(id, prefix, empty);
            } else {
                self.events += 1;
                self.field += 1;
            }
            if i > declarations {
                let (aid, p, v) = self.resolved_attrs[i - declarations - 1];
                let name = xname(&self.tables, aid, &self.ev_buf[p.0..p.1]);
                let value = match v {
                    ValSpan::Text(a, b) => &self.text[a..b],
                    ValSpan::Ev(a, b) => &self.ev_buf[a..b],
                };
                return Event::Attribute(name, Value::Str(value));
            }
            let name =
                xname(&self.tables, id, &self.ev_buf[prefix.0..prefix.1]);
            return if i == 0 {
                Event::StartElement(name)
            } else {
                Event::Namespace(
                    self.tag(name).namespace(self.ns_decls[i - 1]),
                )
            };
        }
        self.events += 1;
        let text = |s: Span| &self.ev_buf[s.0..s.1];
        let result = match self.pending {
            XEv::SD => Event::StartDocument,
            XEv::ED => Event::EndDocument,
            XEv::EE(id, p) => {
                Event::EndElement(xname(&self.tables, id, text(p)))
            }
            XEv::CH => Event::Characters(Value::Str(&self.chars)),
            XEv::Text((a, b)) => {
                Event::Characters(Value::Str(&self.text[a..b]))
            }
            XEv::CM(s) => Event::Comment(text(s)),
            XEv::PI(t, d) => {
                Event::ProcessingInstruction { target: text(t), data: text(d) }
            }
            XEv::DT(n, p, s, t) => Event::Doctype(Doctype {
                name: text(n),
                public_id: text(p),
                system_id: text(s),
                text: text(t),
            }),
            XEv::ER(n) => Event::EntityReference(text(n)),
            XEv::SE(..) | XEv::None => unreachable!(),
        };
        self.pending = XEv::None;
        result
    }
}
