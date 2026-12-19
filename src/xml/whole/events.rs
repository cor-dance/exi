// src/xml/whole/events.rs
//
// Whole-document event delivery and borrowed values
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use super::*;
use crate::event::{Event, EventMeta, NsDecl};
use crate::name::Name;
use crate::value::{Value, ValueFlags};
use crate::{Error, Result};

/// Events as [`XmlReader::visit`](crate::xml::XmlReader::visit) gives them,
/// with the same positions. A start tag is held until it is read
/// whole, so an error never splits one.
pub(crate) struct Events<'s, F> {
    s: &'s str,
    visit: F,
    /// Events handed to `visit`.
    pub(crate) delivered: u64,
    /// The `event` of positions, counted as `XmlReader` counts it: the
    /// events of a start tag share one position.
    pub(crate) events: u64,
    /// The `byte` of positions: all of the input, read at once.
    byte: u64,
    lines: Lines,
    depth: u32,
    /// Names of open elements, for their end tags.
    open: Vec<Name<'s>>,
    /// The start tag being read: where, its prefix and local name, its
    /// URI, declarations and attributes.
    tag_at: usize,
    tag: (&'s str, &'s str),
    tag_uri: &'s str,
    decls: Vec<(&'s str, &'s str)>,
    attrs: Vec<(Name<'s>, Val<'s>)>,
    /// Attribute values that are not in the text as they are.
    vals: String,
    /// What `visit` returned, when it failed.
    pub(crate) error: Option<Error>,
}

/// An attribute value: in the text, or a span of `vals`.
#[derive(Clone, Copy)]
enum Val<'s> {
    In(&'s str),
    Own(usize, usize),
}

fn xname<'s>(prefix: &'s str, local: &'s str, uri: &'s str) -> Name<'s> {
    let n = Name::new(uri, local);
    if prefix.is_empty() { n } else { n.with_prefix(prefix) }
}

impl<'s, F: FnMut(&Event<'_>, &EventMeta) -> Result<()>> Events<'s, F> {
    /// Events of the text `s` of an input of `byte` bytes.
    pub(crate) fn new(s: &'s str, byte: u64, visit: F) -> Self {
        Events {
            s,
            visit,
            delivered: 0,
            events: 0,
            byte,
            lines: Lines::new(),
            depth: 0,
            open: Vec::new(),
            tag_at: 0,
            tag: ("", ""),
            tag_uri: "",
            decls: Vec::new(),
            attrs: Vec::new(),
            vals: String::new(),
            error: None,
        }
    }

    /// Reads all of `s`, from the start of the document to its end.
    /// The line and column after the last character, as `XmlReader`
    /// reports them at the end.
    pub(crate) fn end(&mut self) -> (u32, u32) {
        self.lines.line_column(self.s, self.s.len())
    }

    pub(crate) fn read(&mut self, opts: Options) -> Option<()> {
        self.one(&Event::StartDocument, 0, 0)?;
        read(self.s, opts, self)?;
        self.one(&Event::EndDocument, self.s.len(), 0)
    }

    fn meta(&mut self, at: usize, depth: u32) -> EventMeta {
        let (line, column) = self.lines.line_column(self.s, at);
        EventMeta {
            depth,
            position: Position {
                byte: self.byte,
                bit: 0,
                event: self.events,
                line,
                column,
            },
            flags: ValueFlags::empty(),
        }
    }

    fn send(&mut self, ev: &Event<'_>, meta: &EventMeta) -> Option<()> {
        match (self.visit)(ev, meta) {
            Ok(()) => {
                self.delivered += 1;
                Some(())
            }
            Err(e) => {
                self.error = Some(e);
                None
            }
        }
    }

    /// An event with a position of its own.
    fn one(&mut self, ev: &Event<'_>, at: usize, depth: u32) -> Option<()> {
        let meta = self.meta(at, depth);
        self.send(ev, &meta)?;
        self.events += 1;
        Some(())
    }

    /// `v` as a slice of the text, if it is one.
    fn within(&self, v: &str) -> Option<&'s str> {
        if v.is_empty() {
            return Some("");
        }
        let at = (v.as_ptr() as usize).checked_sub(self.s.as_ptr() as usize)?;
        self.s.get(at..at + v.len()).filter(|t| t.as_ptr() == v.as_ptr())
    }
}

impl<'s, F: FnMut(&Event<'_>, &EventMeta) -> Result<()>> Target<'s>
    for Events<'s, F>
{
    type Name = ();
    type El = ();
    /// The URI.
    type Ns = &'s str;
    /// URI and local name.
    type Key = (&'s str, &'s str);

    fn name(&mut self, _: &'s str, _: &'s str) -> Option<()> {
        Some(())
    }

    fn element(
        &mut self,
        _: Option<()>,
        name: &Qname<'s, ()>,
        at: usize,
    ) -> Option<()> {
        self.tag_at = at;
        self.tag = (name.prefix, name.local);
        self.decls.clear();
        self.attrs.clear();
        self.vals.clear();
        Some(())
    }

    fn declare(
        &mut self,
        _: (),
        prefix: &'s str,
        uri: &str,
    ) -> Option<&'s str> {
        // A URI with references is rare: leave it to `XmlReader`.
        let uri = self.within(uri)?;
        self.decls.push((prefix, uri));
        Some(uri)
    }

    fn element_ns(&mut self, _: (), ns: Option<&'s str>) {
        self.tag_uri = ns.unwrap_or("");
    }

    fn xml_ns(&mut self) -> Option<&'s str> {
        Some(XML_NS)
    }

    fn key(&self, name: &Qname<'s, ()>, ns: Option<&'s str>) -> Self::Key {
        (ns.unwrap_or(""), name.local)
    }

    fn attribute(
        &mut self,
        _: (),
        name: &Qname<'s, ()>,
        ns: Option<&'s str>,
        value: &str,
    ) -> Option<()> {
        let v = match self.within(value) {
            Some(v) => Val::In(v),
            None => {
                let a = self.vals.len();
                self.vals.push_str(value);
                Val::Own(a, self.vals.len())
            }
        };
        let name = xname(name.prefix, name.local, ns.unwrap_or(""));
        self.attrs.push((name, v));
        Some(())
    }

    fn tag_done(&mut self, _: (), empty: bool) -> Option<()> {
        self.depth += 1;
        let meta = self.meta(self.tag_at, self.depth);
        let (prefix, local) = self.tag;
        let name = xname(prefix, local, self.tag_uri);
        self.send(&Event::StartElement(name), &meta)?;
        let decls = core::mem::take(&mut self.decls);
        let attrs = core::mem::take(&mut self.attrs);
        let vals = core::mem::take(&mut self.vals);
        let sent = (|| {
            for &(p, uri) in &decls {
                let local_element_ns = p == prefix && uri == self.tag_uri;
                let d = NsDecl { prefix: p, uri, local_element_ns };
                self.send(&Event::Namespace(d), &meta)?;
            }
            for &(n, v) in &attrs {
                let v = match v {
                    Val::In(v) => v,
                    Val::Own(a, b) => &vals[a..b],
                };
                self.send(&Event::Attribute(n, Value::Str(v)), &meta)?;
            }
            Some(())
        })();
        self.events += 1 + (decls.len() + attrs.len()) as u64;
        (self.decls, self.attrs, self.vals) = (decls, attrs, vals);
        sent?;
        if empty {
            // As `XmlReader`: the end shares the start's position.
            self.depth -= 1;
            let meta = EventMeta { depth: self.depth, ..meta };
            self.send(&Event::EndElement(name), &meta)?;
            self.events += 1;
        } else {
            self.open.push(name);
        }
        Some(())
    }

    fn text(&mut self, _: (), text: &str, at: usize) -> Option<()> {
        self.one(&Event::Characters(Value::Str(text)), at, self.depth)
    }

    fn end(&mut self, _: (), at: usize) -> Option<()> {
        let name = self.open.pop()?;
        self.depth -= 1;
        self.one(&Event::EndElement(name), at, self.depth)
    }

    fn comment(&mut self, _: Option<()>, text: &str, at: usize) -> Option<()> {
        self.one(&Event::Comment(text), at, self.depth)
    }

    fn pi(
        &mut self,
        _: Option<()>,
        target: &str,
        data: &str,
        at: usize,
    ) -> Option<()> {
        self.one(
            &Event::ProcessingInstruction { target, data },
            at,
            self.depth,
        )
    }
}
