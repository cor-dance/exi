// src/xml/reader/references.rs
//
// XML character references, entity expansion and attribute normalization
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use super::*;

/// Replaces character references in an entity value.
pub(super) fn expand_char_refs(s: &str, xml11: bool) -> Result<String> {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("&#") {
        out.push_str(&rest[..i]);
        let end = rest[i..]
            .find(';')
            .ok_or_else(|| xml_err("an unterminated character reference"))?;
        out.push(char_ref(&rest[i + 2..i + end], xml11)?);
        rest = &rest[i + end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// The character of a reference body: `123` or `x7B`.
fn char_ref(body: &str, xml11: bool) -> Result<char> {
    let v = match body.strip_prefix('x') {
        Some(h)
            if !h.is_empty() && h.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            u32::from_str_radix(h, 16).ok()
        }
        None if !body.is_empty()
            && body.bytes().all(|b| b.is_ascii_digit()) =>
        {
            body.parse().ok()
        }
        _ => None,
    };
    let is_char = if xml11 { is_char_1_1 } else { is_char };
    v.and_then(char::from_u32).filter(|c| is_char(*c)).ok_or_else(|| {
        xml_err("a character reference to something that is not a Char")
    })
}

pub(crate) fn reference_char(name: &str, xml11: bool) -> Result<Option<char>> {
    if let Some(num) = name.strip_prefix('#') {
        return char_ref(num, xml11).map(Some);
    }
    Ok(Some(match name {
        "lt" => '<',
        "gt" => '>',
        "amp" => '&',
        "apos" => '\'',
        "quot" => '"',
        _ => return Ok(None),
    }))
}

pub(crate) fn normalize_attribute<'a>(
    raw: &str,
    out: &'a mut String,
    limits: &Limits,
) -> Result<&'a str> {
    out.clear();
    normalize_into(
        &Dtd::default(),
        limits,
        &mut 0,
        raw,
        out,
        &mut Vec::new(),
    )?;
    Ok(out)
}

/// Attribute and content expansion count against the same byte limit.
fn check_expansion<'a>(
    name: &str,
    text: &str,
    mut open: impl ExactSizeIterator<Item = &'a str>,
    limits: &Limits,
    expanded: &mut u64,
) -> Result<()> {
    let depth = open.len();
    if open.any(|n| n == name) {
        return Err(xml_err("an entity that refers to itself"));
    }
    if depth >= limits.get_max_entity_depth() as usize {
        return Err(limit("entities nested deeper than max_entity_depth"));
    }
    *expanded += text.len() as u64;
    if *expanded > limits.get_max_expanded_bytes() {
        return Err(limit("entity expansion beyond max_expanded_bytes"));
    }
    Ok(())
}

/// Attribute value normalization (XML 1.0 §3.3.3), with references
/// expanded.
pub(super) fn normalize_into(
    dtd: &Dtd,
    limits: &Limits,
    expanded: &mut u64,
    raw: &str,
    out: &mut String,
    open: &mut Vec<String>,
) -> Result<()> {
    let mut rest = raw;
    while !rest.is_empty() {
        let i = scan::find_any(rest.as_bytes(), *b"&<\t\n\r");
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(c) = rest.chars().next() else { break };
        match c {
            '<' => return Err(xml_err("< in an attribute value")),
            '\t' | '\n' | '\r' => {
                out.push(' ');
                rest = &rest[1..];
            }
            _ => {
                let end = rest
                    .find(';')
                    .ok_or_else(|| xml_err("an unterminated reference"))?;
                let body = &rest[1..end];
                if let Some(c) = reference_char(body, dtd.xml11)? {
                    out.push(c);
                } else {
                    match dtd.entity(body) {
                        Some(Entity::Internal(text)) => {
                            check_expansion(
                                body,
                                text,
                                open.iter().map(String::as_str),
                                limits,
                                expanded,
                            )?;
                            open.push(body.into());
                            normalize_into(
                                dtd, limits, expanded, text, out, open,
                            )?;
                            open.pop();
                        }
                        Some(_) => {
                            return Err(xml_err(
                                "an external or unparsed entity in an attribute value",
                            ));
                        }
                        None => {
                            return Err(xml_err("an undeclared entity"));
                        }
                    }
                }
                rest = &rest[end + 1..];
            }
        }
    }
    Ok(())
}

impl<'g, const N: usize> XmlReader<'g, N> {
    /// Enters an internal entity, checking recursion and the expansion
    /// limits.
    fn enter_entity(&mut self, name: &str, text: String) -> Result<()> {
        check_expansion(
            name,
            &text,
            self.ents.iter().map(|e| e.name.as_str()),
            &self.cfg.limits,
            &mut self.expanded,
        )?;
        self.ents.push(Src {
            name: name.into(),
            text,
            pos: 0,
            depth: self.stack.len(),
        });
        Ok(())
    }

    pub(super) fn reference(&mut self) -> Result<P> {
        let pos = self.pos_now();
        let (s, _) = self.peek();
        let Some(end) = s.find(';') else {
            let (_, fin) = self.peek();
            if fin
                || s.len() > 1024
                || s[1..].contains(|c: char| !is_name_char(c) && c != '#')
            {
                return Err(xml_err("an unterminated reference").at(pos));
            }
            return Ok(P::Need);
        };
        let body = &s[1..end];
        let c = reference_char(body, self.dtd.xml11);
        if let Some(c) = c.map_err(|e| e.at(pos))? {
            self.brackets = 0;
            self.add_chars(parser::CharData::Reference(c))?;
            self.adv(end + 1);
            return Ok(P::Again);
        }
        let body = String::from(body);
        self.brackets = 0;
        if !is_name(&body) {
            return Err(xml_err("a reference that is not a name").at(pos));
        }
        match self.dtd.entity(&body).cloned() {
            Some(Entity::Internal(text)) => {
                self.adv(end + 1);
                self.enter_entity(&body, text).map_err(|e| e.at(pos))?;
                Ok(P::Again)
            }
            Some(Entity::Unparsed) => {
                Err(xml_err("a reference to an unparsed entity").at(pos))
            }
            Some(Entity::External) => self.entity_ref_event(&body, end, pos),
            None if self.dtd.has_external || self.dtd.unread_pe => {
                self.entity_ref_event(&body, end, pos)
            }
            None => Err(xml_err("an undeclared entity").at(pos)),
        }
    }

    fn entity_ref_event(
        &mut self,
        name: &str,
        end: usize,
        pos: Position,
    ) -> Result<P> {
        if !self.chars.is_empty() {
            self.flush_chars();
            return Ok(P::Produced);
        }
        self.adv(end + 1);
        let span = self.push_ev_str(name);
        self.emit(XEv::ER(span), self.stack.len() as u32, pos);
        Ok(P::Produced)
    }
}
