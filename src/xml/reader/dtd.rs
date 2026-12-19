// src/xml/reader/dtd.rs
//
// DOCTYPE and internal subset parsing
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use super::*;

impl<'g, const N: usize> XmlReader<'g, N> {
    pub(super) fn doctype(&mut self) -> Result<P> {
        let pos = self.pos_now();
        let (s, fin) = self.peek();
        // Find the closing '>' past quotes, the internal subset, and
        // comments and PIs in it.
        // A scan that stopped for input resumes where it stopped, and
        // a quote, comment or PI it was in resumes its search too.
        let b = s.as_bytes();
        let (stop, in_subset) = self.doctype_at;
        let mut i = stop;
        let mut subset = in_subset;
        let mut end = None;
        // The last point the scan saw four bytes ahead of: resuming
        // there decides `<!--` and `<?` as a scan of the whole would.
        let mut safe = (stop, subset);
        let seen = self.searched;
        let resume = |i: usize, skip: usize, lit: &str| {
            let mut from = i + skip;
            if i == stop {
                from = from.max(seen.saturating_sub(lit.len() - 1));
                while !s.is_char_boundary(from) {
                    from -= 1;
                }
            }
            s[from..].find(lit).map(|j| from + j + lit.len())
        };
        while i < b.len() {
            if i + 4 <= b.len() {
                safe = (i, subset);
            }
            match b[i] {
                q @ (b'"' | b'\'') => {
                    let q = if q == b'"' { "\"" } else { "'" };
                    match resume(i, 1, q) {
                        Some(j) => i = j,
                        None => break,
                    }
                }
                b'<' if subset && s[i..].starts_with("<!--") => {
                    match resume(i, 0, "-->") {
                        Some(j) => i = j,
                        None => break,
                    }
                }
                b'<' if subset && s[i..].starts_with("<?") => {
                    match resume(i, 0, "?>") {
                        Some(j) => i = j,
                        None => break,
                    }
                }
                b'[' if !subset => {
                    subset = true;
                    i += 1;
                }
                b']' if subset => {
                    subset = false;
                    i += 1;
                }
                b'>' if !subset => {
                    end = Some(i);
                    break;
                }
                _ => i += 1,
            }
        }
        let Some(end) = end else {
            if fin {
                return Err(xml_err("a DOCTYPE that does not end").at(pos));
            }
            // Stopped in a quote, comment or PI: that search resumes.
            let len = s.len();
            if i < len {
                self.doctype_at = (i, subset);
                self.searched = len;
            } else {
                self.doctype_at = safe;
                self.searched = 0;
            }
            return Ok(P::Need);
        };
        let token: String = s[9..end].into();
        self.adv(end + 1);
        self.seen_doctype = true;
        self.at_start = false;
        let mut c = Cur { s: &token, i: 0 };
        let bad = || xml_err("a malformed DOCTYPE").at(pos);
        if !c.ws() {
            return Err(bad());
        }
        let name = c.name().ok_or_else(bad)?.to_string();
        c.ws();
        let (mut public, mut system) = (String::new(), String::new());
        if c.eat("SYSTEM") {
            c.ws();
            system = c.quoted().ok_or_else(bad)?.into();
            self.dtd.has_external = true;
        } else if c.eat("PUBLIC") {
            c.ws();
            public = c.quoted().ok_or_else(bad)?.into();
            c.ws();
            system = c.quoted().ok_or_else(bad)?.into();
            self.dtd.has_external = true;
        }
        c.ws();
        let mut text = String::new();
        if c.eat("[") {
            let r = c.rest();
            let close = r.rfind(']').ok_or_else(bad)?;
            text = r[..close].into();
            c.i += close + 1;
            c.ws();
        }
        if !c.done() {
            return Err(bad());
        }
        self.subset(&text, 0).map_err(|e| {
            if e.position() == Position::default() { e.at(pos) } else { e }
        })?;
        if self.cfg.report_doctype {
            let ns = self.push_ev_str(&name);
            let ps = self.push_ev_str(&public);
            let ss = self.push_ev_str(&system);
            let ts = self.push_ev_str(&text);
            self.emit(XEv::DT(ns, ps, ss, ts), 0, pos);
            return Ok(P::Produced);
        }
        Ok(P::Again)
    }

    fn subset(&mut self, text: &str, depth: u32) -> Result<()> {
        let mut c = Cur { s: text, i: 0 };
        let bad = || xml_err("a malformed declaration in the internal subset");
        loop {
            c.ws();
            if c.done() {
                return Ok(());
            }
            if c.eat("%") {
                let name = c.name().ok_or_else(bad)?.to_string();
                if !c.eat(";") {
                    return Err(bad());
                }
                match self
                    .dtd
                    .pes
                    .iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, e)| e.clone())
                {
                    Some(Entity::Internal(t)) => {
                        if depth + 1 > self.cfg.limits.get_max_entity_depth() {
                            return Err(limit(
                                "entities nested deeper than max_entity_depth",
                            ));
                        }
                        self.expanded += t.len() as u64;
                        if self.expanded
                            > self.cfg.limits.get_max_expanded_bytes()
                        {
                            return Err(limit(
                                "entity expansion beyond max_expanded_bytes",
                            ));
                        }
                        self.subset(&t, depth + 1)?;
                    }
                    _ => self.dtd.unread_pe = true,
                }
            } else if c.eat("<!--") {
                let text = c.until("-->").ok_or_else(bad)?;
                if text.contains("--") || text.ends_with('-') {
                    return Err(xml_err("-- inside a comment"));
                }
            } else if c.eat("<?") {
                c.until("?>").ok_or_else(bad)?;
            } else if c.eat("<!ENTITY") {
                if self.cfg.entities == EntityPolicy::PredefinedOnly {
                    return Err(xml_err(
                        "an entity declaration under EntityPolicy::PredefinedOnly",
                    ));
                }
                if !c.ws() {
                    return Err(bad());
                }
                let pe = c.eat("%");
                if pe && !c.ws() {
                    return Err(bad());
                }
                let name = c.name().ok_or_else(bad)?.to_string();
                c.ws();
                let ent = if let Some(v) = c.quoted() {
                    Entity::Internal(expand_char_refs(v)?)
                } else {
                    if c.eat("SYSTEM") {
                        c.ws();
                        c.quoted().ok_or_else(bad)?;
                    } else if c.eat("PUBLIC") {
                        c.ws();
                        c.quoted().ok_or_else(bad)?;
                        c.ws();
                        c.quoted().ok_or_else(bad)?;
                    } else {
                        return Err(bad());
                    }
                    c.ws();
                    if c.eat("NDATA") {
                        c.ws();
                        c.name().ok_or_else(bad)?;
                        Entity::Unparsed
                    } else {
                        Entity::External
                    }
                };
                c.ws();
                if !c.eat(">") {
                    return Err(bad());
                }
                let ignore = self.dtd.unread_pe && !self.standalone;
                if !ignore {
                    let list = if pe {
                        &mut self.dtd.pes
                    } else {
                        &mut self.dtd.entities
                    };
                    if !list.iter().any(|(n, _)| *n == name) {
                        list.push((name, ent));
                    }
                }
            } else if c.eat("<!ATTLIST") {
                if !c.ws() {
                    return Err(bad());
                }
                let element = c.name().ok_or_else(bad)?.to_string();
                let mut defs = Vec::new();
                loop {
                    c.ws();
                    if c.eat(">") {
                        break;
                    }
                    let name = c.name().ok_or_else(bad)?.to_string();
                    c.ws();
                    let cdata = c.eat("CDATA");
                    if !cdata {
                        if c.eat("NOTATION") {
                            c.ws();
                        }
                        if c.eat("(") {
                            c.until(")").ok_or_else(bad)?;
                        } else {
                            c.name().ok_or_else(bad)?;
                        }
                    }
                    c.ws();
                    let default = if c.eat("#REQUIRED") || c.eat("#IMPLIED") {
                        None
                    } else {
                        if c.eat("#FIXED") {
                            c.ws();
                        }
                        Some(c.quoted().ok_or_else(bad)?.to_string())
                    };
                    defs.push(AttDef { name, cdata, default });
                }
                let ignore = self.dtd.unread_pe && !self.standalone;
                if !ignore {
                    match self
                        .dtd
                        .attlists
                        .iter_mut()
                        .find(|(n, _)| *n == element)
                    {
                        Some((_, list)) => {
                            for d in defs {
                                if !list.iter().any(|x| x.name == d.name) {
                                    list.push(d);
                                }
                            }
                        }
                        None => self.dtd.attlists.push((element, defs)),
                    }
                }
            } else if c.eat("<!ELEMENT") || c.eat("<!NOTATION") {
                c.skip_decl().ok_or_else(bad)?;
            } else {
                return Err(bad());
            }
        }
    }
}
