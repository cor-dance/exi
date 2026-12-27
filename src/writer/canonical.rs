// src/writer/canonical.rs
//
// Canonical EXI text and xml:space handling
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use alloc::borrow::Cow;
use alloc::string::String;

use super::Writer;
use crate::coding::Sink;
use crate::engine::{self, Prepared, Slot};
use crate::{Event, Preserve, Result, Value};

pub(super) struct CanonicalElement {
    has_child: bool,
    preserve_space: bool,
}

/// Canonical EXI: character data waiting for the next event. One value
/// stays as given (a typed value keeps all it holds); runs that merge
/// are text.
pub(super) enum CText {
    Text(String),
    Value(crate::OwnedValue),
}

impl<'g, S: Sink> Writer<'g, S> {
    pub(super) fn handle(&mut self, ev: &Event<'_>) -> Result<()> {
        if !self.cfg.canonical {
            return self.handle_event(ev);
        }
        // Canonical EXI: text waits, so that runs merge and whitespace
        // can be judged.
        match ev {
            Event::Characters(v) => {
                self.ctext = Some(match self.ctext.take() {
                    None if matches!(v, Value::Str(_)) => {
                        CText::Text(engine::lexical_string(v)?)
                    }
                    None => CText::Value(v.to_owned()),
                    Some(CText::Text(mut s)) => {
                        s.push_str(&engine::lexical_string(v)?);
                        CText::Text(s)
                    }
                    Some(CText::Value(o)) => {
                        let mut s = engine::lexical_string(&o.as_value())?;
                        s.push_str(&engine::lexical_string(v)?);
                        CText::Text(s)
                    }
                });
                return Ok(());
            }
            // An event the options leave out is not there: text around
            // it is one.
            _ if self.leaves_out(ev) => return Ok(()),
            _ => self.flush_text(ev)?,
        }
        match ev {
            Event::StartElement(_) => {
                let preserve_space =
                    self.canonical_elements.last_mut().is_some_and(|parent| {
                        parent.has_child = true;
                        parent.preserve_space
                    });
                self.handle_event(ev)?;
                self.canonical_elements.push(CanonicalElement {
                    has_child: false,
                    preserve_space,
                });
                Ok(())
            }
            Event::Attribute(n, v)
                if n.is("http://www.w3.org/XML/1998/namespace", "space") =>
            {
                let preserve = engine::lexical_string(v)? == "preserve";
                self.handle_event(ev)?;
                if let Some(element) = self.canonical_elements.last_mut() {
                    element.preserve_space = preserve;
                }
                Ok(())
            }
            Event::EndElement(_) => {
                self.handle_event(ev)?;
                self.canonical_elements.pop();
                Ok(())
            }
            _ => self.handle_event(ev),
        }
    }

    /// Canonical EXI: a String in the form the `whiteSpace` facet of its
    /// type gives it (C14N §4.5.6).
    pub(super) fn white_space<'a>(
        &self,
        slot: Slot,
        p: Prepared<'a>,
    ) -> Prepared<'a> {
        match (p, self.st.schema, slot) {
            (Prepared::Str(s, set), Some(schema), Slot::Typed(ty)) => {
                let ws = schema.white_space(ty);
                let s = match s {
                    Cow::Borrowed(s) => ws.apply(s),
                    Cow::Owned(s) => ws.apply(&s).into_owned().into(),
                };
                Prepared::Str(s, set)
            }
            (p, ..) => p,
        }
    }

    /// Whether the options keep no events of this kind.
    fn leaves_out(&self, ev: &Event<'_>) -> bool {
        let o = &self.cfg.options;
        let flag = match ev {
            Event::Comment(_) => Preserve::COMMENTS,
            Event::ProcessingInstruction { .. } => Preserve::PIS,
            Event::Doctype(_) | Event::EntityReference(_) => Preserve::DTD,
            Event::SelfContained => return !o.self_contained(),
            _ => return false,
        };
        !o.preserve().contains(flag)
    }

    /// Canonical EXI: writes the waiting text before `next`, unless it
    /// is empty, or only whitespace in element content (C14N §4.3).
    pub(super) fn flush_text(&mut self, next: &Event<'_>) -> Result<()> {
        let t = match self.ctext.take() {
            None => return Ok(()),
            Some(CText::Value(o)) => {
                // Other values can be empty text too.
                let v = o.as_value();
                let empty = match v {
                    Value::List(_) => engine::lexical_string(&v)?.is_empty(),
                    Value::Binary(octets, _) => octets.is_empty(),
                    _ => v.as_str() == Some(""),
                };
                if empty {
                    return Ok(());
                }
                return self.handle_event(&Event::Characters(v));
            }
            Some(CText::Text(t)) => t,
        };
        if t.is_empty() {
            return Ok(());
        }
        let blank = t.chars().all(|c| matches!(c, ' ' | '\t' | '\n' | '\r'));
        let element = self.canonical_elements.last();
        if blank && !element.is_some_and(|e| e.preserve_space) {
            let element_content =
                matches!(next, Event::StartElement(_))
                    || element.is_some_and(|e| e.has_child);
            if element_content {
                return Ok(());
            }
        }
        self.handle_event(&Event::Characters(Value::Str(&t)))
    }
}
