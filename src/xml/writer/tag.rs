// src/xml/writer/tag.rs
//
// XML start tags, prefix selection and namespace declarations
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use super::*;
use crate::name::XSD_NS;

impl<S: Sink> XmlWriter<S> {
    fn lookup(&self, prefix: &str) -> Option<&str> {
        lookup_ns(&self.bindings, prefix)
    }

    /// Writes the buffered start tag, ending it with `>` or, when
    /// `empty`, `/>`.
    pub(super) fn close_tag(&mut self, empty: bool) -> Result<()> {
        let Some(tag) = self.open.take() else { return Ok(()) };
        let mark = self.bindings.len();
        let from_events = self.cfg.prefixes == PrefixPolicy::FromEvents;
        self.bindings.extend(tag.ns);
        // The element's name.
        let uri = &*tag.name.uri;
        let mut ename = None;
        if from_events {
            let p = tag.name.prefix.as_deref().unwrap_or("");
            if self.lookup(p) == Some(uri) && (p.is_empty() || !uri.is_empty())
            {
                ename = Some(if p.is_empty() {
                    tag.name.local.to_string()
                } else {
                    format!("{p}:{}", tag.name.local)
                });
            }
        }
        let ename = match ename {
            Some(n) => n,
            None => {
                if uri == XML_NS {
                    format!("xml:{}", tag.name.local)
                } else {
                    if self.lookup("") != Some(uri) {
                        self.bindings.push((String::new(), uri.into()));
                    }
                    tag.name.local.to_string()
                }
            }
        };
        let prefixes: Vec<_> = tag
            .attrs
            .iter()
            .map(|(name, value)| {
                let name_p = self.name_prefix(name, None, from_events);
                let val_p = match value {
                    AttrValue::Text(_) => None,
                    AttrValue::QName(q) => {
                        let fallback = (&*q.uri == XSD_NS).then_some("xs");
                        self.name_prefix(q, fallback, from_events)
                    }
                };
                (name_p, val_p)
            })
            .collect();
        let mut out = String::new();
        out.push('<');
        out.push_str(&ename);
        for (p, u) in &self.bindings[mark..] {
            if p.is_empty() {
                out.push_str(" xmlns=\"");
            } else {
                out.push_str(" xmlns:");
                out.push_str(p);
                out.push_str("=\"");
            }
            out.push_str(&escape_1_1(escape_attribute(u), self.cfg.xml11));
            out.push('"');
        }
        for ((name, value), (prefix, val_prefix)) in
            tag.attrs.iter().zip(prefixes)
        {
            out.push(' ');
            if let Some(i) = prefix {
                out.push_str(&self.bindings[i].0);
                out.push(':');
            } else if &*name.uri == XML_NS {
                out.push_str("xml:");
            }
            out.push_str(&name.local);
            out.push_str("=\"");
            match value {
                AttrValue::Text(text) => out.push_str(&escape_1_1(
                    escape_attribute(text),
                    self.cfg.xml11,
                )),
                AttrValue::QName(q) => {
                    if let Some(i) = val_prefix {
                        out.push_str(&self.bindings[i].0);
                        out.push(':');
                    } else if &*q.uri == XML_NS {
                        out.push_str("xml:");
                    }
                    out.push_str(&q.local);
                }
            }
            out.push('"');
        }
        if empty {
            out.push_str("/>");
            self.bindings.truncate(mark);
        } else {
            out.push('>');
            self.stack.push((ename, mark));
        }
        self.put(&out)
    }

    fn name_prefix(
        &mut self,
        name: &OwnedName,
        fallback: Option<&str>,
        from_events: bool,
    ) -> Option<usize> {
        let uri = &*name.uri;
        if uri.is_empty() || uri == XML_NS {
            return None;
        }
        let own = name.prefix.as_deref().filter(|p| !p.is_empty());
        if from_events {
            if let Some(p) = own.filter(|p| *p != "xml") {
                if let Some(i) =
                    self.bindings.iter().rposition(|(prefix, _)| prefix == p)
                {
                    if self.bindings[i].1 == uri {
                        return Some(i);
                    }
                }
            }
        }
        if let Some(i) = self
            .bindings
            .iter()
            .rposition(|(p, _)| !p.is_empty() && self.lookup(p) == Some(uri))
        {
            return Some(i);
        }
        let prefix = match own.or(fallback) {
            Some(p) if p != "xmlns" && self.lookup(p).is_none() => p.into(),
            _ => {
                let mut k = 1;
                loop {
                    let p = format!("ns{k}");
                    if self.lookup(&p).is_none() {
                        break p;
                    }
                    k += 1;
                }
            }
        };
        self.bindings.push((prefix, uri.into()));
        Some(self.bindings.len() - 1)
    }
}
