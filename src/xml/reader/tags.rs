// src/xml/reader/tags.rs
//
// Start and end tags, scoped namespaces and name interning
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use super::*;

/// The URI a name's prefix is bound to. XML 1.1 can take a binding
/// away.
#[inline]
fn bound_uri<'a>(ns: &'a [(String, String)], prefix: &str) -> Result<&'a str> {
    lookup_ns(ns, prefix)
        .filter(|uri| prefix.is_empty() || !uri.is_empty())
        .ok_or_else(|| xml_err("an undeclared prefix"))
}

#[inline]
fn lookup_uri_id(
    tables: &mut SessionTables<'_>,
    last_uri: &mut u32,
    uri: &str,
) -> Result<u32> {
    if uri.is_empty() {
        return Ok(0);
    }
    if *last_uri != 0 && tables.uri_str(*last_uri) == Some(uri) {
        return Ok(*last_uri);
    }
    let u = match tables.find_uri_str(uri) {
        Some(u) => u,
        None => tables.add_uri(uri)?,
    };
    *last_uri = u;
    Ok(u)
}

#[inline]
fn lookup_name_id(
    tables: &mut SessionTables<'_>,
    cache: &mut NameCache,
    owner: Option<NameId>,
    uri: u32,
    local: &str,
) -> Result<Ids> {
    if let Some(ids) = cache.find(tables, owner, uri, local) {
        return Ok(ids);
    }
    let id = NameId { uri, local: tables.add_local(uri, local)? };
    match (tables.uri_at(false, uri), tables.local_at(false, uri, id.local)) {
        (Some(uri), Some(local)) => Ok((id, GlobalName { uri, local })),
        _ => Err(Error::new(
            ErrorKind::Internal,
            "a name just added is missing",
        )),
    }
}

impl<'g, const N: usize> XmlReader<'g, N> {
    /// The end of a tag: the `>` outside quoted values.
    fn tag_end(&mut self) -> Result<core::result::Result<usize, P>> {
        let (mut i, mut quote) = self.partial_tag.take().unwrap_or((1, 0));
        let (s, fin) = self.peek();
        let bytes = s.as_bytes();
        while i < bytes.len() {
            i += if quote == 0 {
                scan::find_any(&bytes[i..], *b"<>\"'")
            } else {
                scan::find_any(&bytes[i..], [quote])
            };
            let Some(&b) = bytes.get(i) else { break };
            if quote != 0 {
                quote = 0;
            } else {
                match b {
                    b'>' => return Ok(Ok(i)),
                    b'<' => return Err(xml_err("< inside a tag")),
                    _ => quote = b,
                }
            }
            i += 1;
        }
        if fin {
            Err(xml_err("a tag that does not end"))
        } else {
            self.partial_tag = Some((i, quote));
            Ok(Err(P::Need))
        }
    }

    pub(super) fn start_tag(&mut self) -> Result<P> {
        let pos = self.pos_now();
        // A split tag resumes the delimiter scan until all its bytes arrive.
        if self.partial_tag.is_some() {
            if let Err(p) = self.tag_end().map_err(|e| e.at(pos))? {
                return Ok(p);
            }
        }
        let (input, start) = match self.ents.last() {
            Some(e) => (e.text.as_str(), e.pos),
            None => (self.text.as_ref(), self.cur),
        };
        let mut cursor = Cur { s: input, i: start + 1 };
        self.raw_attrs.clear();
        let limits = self.cfg.limits;
        let max = limits.get_max_attributes();
        let tag = cursor.start_tag(&mut self.raw_attrs, max);
        let (mut qname, empty) = match tag {
            Ok(tag) => tag,
            Err(error) => {
                return match self.tag_end().map_err(|e| e.at(pos))? {
                    Ok(_) => Err(error.at(pos)),
                    Err(p) => Ok(p),
                };
            }
        };
        let len = cursor.i - start;
        if self.stack.len() as u32 + 1 > limits.get_max_depth() {
            return Err(limit("elements nested deeper than max_depth").at(pos));
        }

        // Only tags with DTD defaults need space for additional names and values.
        let defs = self.dtd.attdefs(&input[qname.0..qname.1]);
        let tag = if defs.is_empty() {
            input
        } else {
            self.tag_buf.clear();
            self.tag_buf.push_str(&input[start..cursor.i]);
            qname = (qname.0 - start, qname.1 - start);
            for AttrSpan { name: n, value: v, .. } in &mut self.raw_attrs {
                *n = (n.0 - start, n.1 - start);
                *v = (v.0 - start, v.1 - start);
            }
            let given = self.raw_attrs.len();
            for d in defs {
                let Some(value) = &d.default else { continue };
                if self.raw_attrs[..given]
                    .iter()
                    .any(|a| self.tag_buf[a.name.0..a.name.1] == d.name)
                {
                    continue;
                }
                let a = self.tag_buf.len();
                self.tag_buf.push_str(&d.name);
                let b = self.tag_buf.len();
                self.tag_buf.push_str(value);
                self.raw_attrs.push(AttrSpan {
                    name: (a, b),
                    value: (b, self.tag_buf.len()),
                    clean: false,
                    declaration: d.name == "xmlns" || d.name.starts_with("xmlns:"),
                });
            }
            if self.raw_attrs.len() > max as usize {
                return Err(
                    limit("more attributes than max_attributes").at(pos)
                );
            }
            // Defaults some times the size of their tag are no harm.
            let added = self.tag_buf.len() - len;
            self.expanded += added.saturating_sub(16 * len) as u64;
            if self.expanded > limits.get_max_expanded_bytes() {
                return Err(limit(
                    "attribute defaults beyond max_expanded_bytes",
                )
                .at(pos));
            }
            self.tag_buf.as_str()
        };

        let max = limits.get_max_value_chars();
        let ns_mark = self.ns.len();
        self.ns_decls.clear();
        let mut value = |attr: &AttrSpan, buf: &mut String| {
            let AttrSpan { name: ns, value: vs, clean, .. } = *attr;
            let name_str = &tag[ns.0..ns.1];
            let raw = &tag[vs.0..vs.1];
            let (val_span, value) =
                if clean && defs.is_empty() && self.ents.is_empty() {
                    (ValSpan::Text(vs.0, vs.1), raw)
                } else {
                    let a = buf.len();
                    normalize_into(
                        &self.dtd,
                        &limits,
                        &mut self.expanded,
                        raw,
                        buf,
                        &mut self.norm_open,
                    )
                    .map_err(|e| e.at(pos))?;
                    if defs.iter().any(|d| !d.cdata && d.name == name_str) {
                        let collapsed = buf[a..]
                            .split(' ')
                            .filter(|x| !x.is_empty())
                            .collect::<Vec<_>>()
                            .join(" ");
                        buf.truncate(a);
                        buf.push_str(&collapsed);
                    }
                    (ValSpan::Ev(a, buf.len()), &buf[a..])
                };
            if value.len() as u64 > max && value.chars().count() as u64 > max {
                return Err(limit(
                    "an attribute value longer than max_value_chars",
                )
                .at(pos));
            }
            Ok(val_span)
        };
        // Declarations bind earlier attributes on the same tag.
        for attr in self.raw_attrs.iter().filter(|a| a.declaration) {
            let p = attr.declared_prefix(tag).map_err(|e| e.at(pos))?;
            if p == "xmlns" {
                return Err(
                    xml_err("the xmlns prefix cannot be declared").at(pos)
                );
            }
            let u_span = match value(attr, &mut self.ev_buf)? {
                ValSpan::Ev(a, b) => (a, b),
                ValSpan::Text(a, b) => {
                    let s = self.ev_buf.len();
                    self.ev_buf.push_str(&self.text[a..b]);
                    (s, self.ev_buf.len())
                }
            };
            let v = &self.ev_buf[u_span.0..u_span.1];
            if v == XMLNS_NS {
                return Err(
                    xml_err("the xmlns namespace cannot be bound").at(pos)
                );
            }
            if (p == "xml") != (v == XML_NS) {
                return Err(xml_err(
                    "the xml prefix and its namespace go only with each other",
                )
                .at(pos));
            }
            if !p.is_empty() && v.is_empty() && !self.dtd.xml11 {
                return Err(xml_err(
                    "a prefix cannot be bound to the empty URI",
                )
                .at(pos));
            }
            let p_span = if p.is_empty() {
                (0, 0)
            } else {
                let ps = self.ev_buf.len();
                self.ev_buf.push_str(p);
                (ps, self.ev_buf.len())
            };
            self.ns_decls.push((p_span, u_span));
        }
        for &(ps, us) in &self.ns_decls {
            let p = &self.ev_buf[ps.0..ps.1];
            let u = &self.ev_buf[us.0..us.1];
            self.ns.push((p.into(), u.into()));
        }

        let (eprefix_str, elocal_str) =
            split_qname(&tag[qname.0..qname.1]).map_err(|e| e.at(pos))?;
        let eprefix_span = if eprefix_str.is_empty() {
            (0, 0)
        } else {
            let s = self.ev_buf.len();
            self.ev_buf.push_str(eprefix_str);
            (s, self.ev_buf.len())
        };
        let uri = bound_uri(&self.ns, eprefix_str).map_err(|e| e.at(pos))?;
        let u = lookup_uri_id(&mut self.tables, &mut self.last_uri, uri)
            .map_err(|e| e.at(pos))?;
        let id = lookup_name_id(
            &mut self.tables,
            &mut self.name_cache,
            None,
            u,
            elocal_str,
        )
        .map_err(|e| e.at(pos))?;

        self.resolved_attrs.clear();
        // A clear bit proves this ID is new. Verify hits across URI
        // partitions and local IDs that share a bit.
        let mut seen = 0u64;
        for attr in self.raw_attrs.iter().filter(|a| !a.declaration) {
            let ns = attr.name;
            let vs = value(attr, &mut self.ev_buf)?;
            let (p, l) =
                split_qname(&tag[ns.0..ns.1]).map_err(|e| e.at(pos))?;
            let (p_span, au) = if p.is_empty() {
                ((0, 0), 0)
            } else {
                let ps = self.ev_buf.len();
                self.ev_buf.push_str(p);
                let p_span = (ps, self.ev_buf.len());
                let uri = bound_uri(&self.ns, p).map_err(|e| e.at(pos))?;
                let au =
                    lookup_uri_id(&mut self.tables, &mut self.last_uri, uri)
                        .map_err(|e| e.at(pos))?;
                (p_span, au)
            };
            let aid = lookup_name_id(
                &mut self.tables,
                &mut self.name_cache,
                Some(id.0),
                au,
                l,
            )
            .map_err(|e| e.at(pos))?;
            let bit = 1u64 << (aid.0.local & 63);
            if seen & bit != 0
                && self
                    .resolved_attrs
                    .iter()
                    .any(|&(other, _, _)| other == aid)
            {
                return Err(xml_err(
                    "two attributes with the same expanded name",
                )
                .at(pos));
            }
            seen |= bit;
            self.resolved_attrs.push((aid, p_span, vs));
        }

        self.adv(len);
        let depth = self.stack.len() as u32 + 1;
        self.emit(XEv::SE(id, eprefix_span, empty), depth, pos);
        if empty {
            self.ns.truncate(ns_mark);
        } else {
            let ep = &self.ev_buf[eprefix_span.0..eprefix_span.1];
            let prefix = (!ep.is_empty()).then(|| ep.into());
            self.stack.push(Open { id, prefix, ns_mark });
        }
        self.phase = if self.stack.is_empty() {
            XPhase::Epilog
        } else {
            XPhase::Content
        };
        Ok(P::Produced)
    }

    pub(super) fn end_tag(&mut self) -> Result<P> {
        let pos = self.pos_now();
        if self.partial_tag.is_some() {
            if let Err(p) = self.tag_end().map_err(|e| e.at(pos))? {
                return Ok(p);
            }
        }
        let open = self.stack.last().ok_or_else(|| {
            xml_err("an end tag with no element open").at(pos)
        })?;
        let local = self.tables.global_ref().locals().resolve(open.id.1.local);
        let (s, _) = self.peek();
        let spelling = &s[2..];
        let tail = match &open.prefix {
            None => Some(spelling),
            Some(p) => spelling
                .strip_prefix(p.as_ref())
                .and_then(|s| s.strip_prefix(':')),
        };
        let end = tail.and_then(|s| s.strip_prefix(local)).and_then(|tail| {
            let tail = tail.trim_start_matches(is_space);
            tail.starts_with('>').then(|| s.len() - tail.len())
        });
        let end = match end {
            Some(end) => {
                self.partial_tag = None;
                end
            }
            None => match self.tag_end().map_err(|e| e.at(pos))? {
                Ok(_) => {
                    return Err(xml_err(
                        "an end tag that does not match the start tag",
                    )
                    .at(pos));
                }
                Err(p) => return Ok(p),
            },
        };
        if let Some(e) = self.ents.last() {
            if self.stack.len() <= e.depth {
                return Err(xml_err(
                    "an entity's replacement text is not balanced",
                )
                .at(pos));
            }
        }
        self.adv(end + 1);
        let open = self.stack.pop().expect("checked above");
        self.ns.truncate(open.ns_mark);
        let p_span = match &open.prefix {
            Some(p) => self.push_ev_str(p),
            None => (0, 0),
        };
        self.emit(XEv::EE(open.id, p_span), self.stack.len() as u32, pos);
        if self.stack.is_empty() {
            self.phase = XPhase::Epilog;
        }
        Ok(P::Produced)
    }
}
