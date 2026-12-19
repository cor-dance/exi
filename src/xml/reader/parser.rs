// src/xml/reader/parser.rs
//
// Streaming XML parser and content handling
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use super::*;

pub(super) enum CharData {
    Input(usize, usize),
    Reference(char),
}

impl<'g, const N: usize> XmlReader<'g, N> {
    pub(super) fn flush_chars(&mut self) {
        if !self.chars.is_empty() {
            let pos = self.chars_pos;
            self.chars_len = 0;
            self.chars_ready = true;
            self.emit(XEv::CH, self.stack.len() as u32, pos);
        }
    }

    /// Append a character reference or a slice of the active input
    /// without first copying it out of the reader.
    pub(super) fn add_chars(&mut self, data: CharData) -> Result<()> {
        if self.chars.is_empty() {
            self.chars_pos = self.pos_now();
        }
        let mut buf = [0; 4];
        let s: &str = match data {
            CharData::Reference(c) => c.encode_utf8(&mut buf),
            CharData::Input(from, to) => match self.ents.last() {
                Some(e) => &e.text[e.pos + from..e.pos + to],
                None => &self.text[self.cur + from..self.cur + to],
            },
        };
        self.chars_len += s.chars().count() as u64;
        if self.chars_len > self.cfg.limits.get_max_value_chars() {
            return Err(limit("character data longer than max_value_chars"));
        }
        self.chars.push_str(s);
        Ok(())
    }

    // ----- The parser -----

    pub(super) fn produce(&mut self) -> Result<bool> {
        loop {
            if let Some(e) = self.ents.last() {
                if e.pos >= e.text.len() {
                    if self.stack.len() != e.depth {
                        return Err(xml_err(
                            "an entity's replacement text is not balanced",
                        ));
                    }
                    self.ents.pop();
                    continue;
                }
            }
            let (s, fin) = self.peek();
            if s.is_empty() {
                if !fin {
                    if self.text.len() - self.cur > self.token_cap() {
                        return Err(limit(
                            "a token longer than the limits allow",
                        ));
                    }
                    return Ok(false);
                }
                if let Some(e) = self.decode_err.take() {
                    return Err(e.at(self.pos_now()));
                }
                return match self.phase {
                    XPhase::Prolog => Err(xml_err("no document element")),
                    XPhase::Content => Err(xml_err(
                        "the input ends inside the document element",
                    )),
                    XPhase::Epilog => {
                        let pos = self.pos_now();
                        self.emit(XEv::ED, 0, pos);
                        self.phase = XPhase::Done;
                        Ok(true)
                    }
                    XPhase::Done => Ok(true),
                };
            }
            let r = match self.phase {
                XPhase::Prolog | XPhase::Epilog => self.misc_step()?,
                XPhase::Content => self.content_step()?,
                XPhase::Done => return Ok(true),
            };
            match r {
                P::Again => continue,
                P::Produced => return Ok(true),
                P::Need => {
                    if self.text.len() - self.cur > self.token_cap() {
                        return Err(limit(
                            "a token longer than the limits allow",
                        ));
                    }
                    return Ok(false);
                }
            }
        }
    }

    pub(super) fn token_cap(&self) -> usize {
        let l = &self.cfg.limits;
        (l.get_max_value_chars() as usize)
            .saturating_mul(4)
            .saturating_add(l.get_max_expanded_bytes() as usize)
            .saturating_add(1 << 16)
    }

    /// Finds `lit` after `from` in the current text; `Err(P::Need)`
    /// when it may still come.
    fn find(
        &mut self,
        lit: &str,
        from: usize,
    ) -> Result<core::result::Result<usize, P>> {
        let fin = self.peek().1;
        match self.search(lit, from) {
            Some(i) => Ok(Ok(i)),
            None if fin => Err(xml_err("markup that does not end")),
            None => Ok(Err(P::Need)),
        }
    }

    /// Finds the ASCII `lit` at or after `from`, resuming where an
    /// earlier search for this token stopped.
    fn search(&mut self, lit: &str, from: usize) -> Option<usize> {
        let (s, _) = self.peek();
        let mut start = from.max(self.searched.saturating_sub(lit.len() - 1));
        while !s.is_char_boundary(start) {
            start -= 1;
        }
        let found = s.get(start..)?.find(lit).map(|i| start + i);
        if found.is_none() {
            self.searched = s.len();
        }
        found
    }

    fn misc_step(&mut self) -> Result<P> {
        let (s, fin) = self.peek();
        let c = s.chars().next().expect("not empty");
        if is_space(c) {
            let n = s.len() - s.trim_start_matches(is_space).len();
            self.at_start = false;
            self.adv(n);
            return Ok(P::Again);
        }
        if c != '<' {
            return Err(xml_err(if self.phase == XPhase::Epilog {
                "text after the document element"
            } else {
                "text before the document element"
            })
            .at(self.pos_now()));
        }
        if s.len() < 9
            && !fin
            && ["<!DOCTYPE", "<!--", "<?"]
                .iter()
                .any(|m| m.starts_with(s) && s.len() < m.len())
        {
            return Ok(P::Need);
        }
        if s.starts_with("<?") {
            return self.pi();
        }
        if s.starts_with("<!--") {
            return self.comment();
        }
        if s.starts_with("<!DOCTYPE") {
            if self.phase != XPhase::Prolog || self.seen_doctype {
                return Err(xml_err(
                    "a DOCTYPE after the document element or a second one",
                )
                .at(self.pos_now()));
            }
            return self.doctype();
        }
        if s.starts_with("<!") || s.starts_with("</") {
            return Err(xml_err(
                "markup not allowed outside the document element",
            )
            .at(self.pos_now()));
        }
        if self.phase == XPhase::Epilog {
            return Err(
                xml_err("a second document element").at(self.pos_now())
            );
        }
        self.at_start = false;
        self.start_tag()
    }

    fn content_step(&mut self) -> Result<P> {
        // Markup ends a run of ]: a ]]> must be one piece of text.
        if self.peek().0.starts_with('<') {
            self.brackets = 0;
        }
        let (s, fin) = self.peek();
        let b0 = s.as_bytes()[0];
        if b0 == b'<' {
            const CDATA: &str = "<![CDATA[";
            if s.len() >= 2 && s.as_bytes()[1] == b'!' {
                if s.starts_with(CDATA) {
                    let end = match self.find("]]>", CDATA.len())? {
                        Ok(e) => e,
                        Err(p) => return Ok(p),
                    };
                    self.add_chars(CharData::Input(CDATA.len(), end))?;
                    self.brackets = 0;
                    self.adv(end + 3);
                    return Ok(P::Again);
                }
                if !fin && s.len() < CDATA.len() && CDATA.starts_with(s) {
                    return Ok(P::Need);
                }
                if !self.chars.is_empty() {
                    self.flush_chars();
                    return Ok(P::Produced);
                }
                if !fin && s.len() < 4 && "<!--".starts_with(s) {
                    return Ok(P::Need);
                }
                if s.starts_with("<!--") {
                    return self.comment();
                }
                return Err(xml_err("markup not allowed in content")
                    .at(self.pos_now()));
            }
            if !fin && s.len() == 1 {
                return Ok(P::Need);
            }
            if !self.chars.is_empty() {
                self.flush_chars();
                return Ok(P::Produced);
            }
            if s.len() >= 2 {
                let b1 = s.as_bytes()[1];
                if b1 == b'/' {
                    return self.end_tag();
                }
                if b1 == b'?' {
                    return self.pi();
                }
            }
            return self.start_tag();
        }
        if b0 == b'&' {
            return self.reference();
        }
        // A run of text up to markup or a reference.
        let bytes = s.as_bytes();
        let mut brackets = self.brackets;
        let mut n = 0;
        loop {
            let run = scan::find_any(&bytes[n..], *b"<&]");
            if run > 0 {
                if brackets >= 2 && bytes[n] == b'>' {
                    return Err(
                        xml_err("]]> in character data").at(self.pos_now())
                    );
                }
                brackets = 0;
                n += run;
            }
            if bytes.get(n) != Some(&b']') {
                break;
            }
            while bytes.get(n) == Some(&b']') {
                brackets = brackets.saturating_add(1);
                n += 1;
            }
        }

        // Zero-copy fast path: single text run directly followed by a non-CDATA
        // tag (`<tag`, `</tag`, `<?pi`), outside entities and with `chars` empty.
        let flush_now = n < bytes.len()
            && bytes[n] == b'<'
            && ((n + 1 < bytes.len() && bytes[n + 1] != b'!')
                || (fin && !s[n..].starts_with("<![CDATA[")));
        if flush_now && self.chars.is_empty() && self.ents.is_empty() {
            let max = self.cfg.limits.get_max_value_chars();
            if n as u64 > max && s[..n].chars().count() as u64 > max {
                return Err(limit(
                    "character data longer than max_value_chars",
                ));
            }
            let pos = self.pos_now();
            let span = (self.cur, self.cur + n);
            self.brackets = 0;
            self.adv(n);
            self.emit(XEv::Text(span), self.stack.len() as u32, pos);
            return Ok(P::Produced);
        }
        self.brackets = brackets;
        self.add_chars(CharData::Input(0, n))?;
        self.adv(n);
        if flush_now {
            self.brackets = 0;
            self.flush_chars();
            return Ok(P::Produced);
        }
        Ok(P::Again)
    }

    fn comment(&mut self) -> Result<P> {
        let pos = self.pos_now();
        let fin = self.peek().1;
        let i = match self.search("--", 4) {
            Some(i) => i,
            None if fin => {
                return Err(xml_err("a comment that does not end").at(pos));
            }
            None => return Ok(P::Need),
        };
        let (s, fin) = self.peek();
        match s.as_bytes().get(i + 2) {
            Some(b'>') => {}
            Some(_) => return Err(xml_err("-- inside a comment").at(pos)),
            None if fin => {
                return Err(xml_err("a comment that does not end").at(pos));
            }
            None => return Ok(P::Need),
        }
        let span = if self.cfg.report_comments {
            let start = self.ev_buf.len();
            match self.ents.last() {
                Some(e) => self.ev_buf.push_str(&e.text[e.pos + 4..e.pos + i]),
                None => self
                    .ev_buf
                    .push_str(&self.text[self.cur + 4..self.cur + i]),
            }
            Some((start, self.ev_buf.len()))
        } else {
            None
        };
        self.at_start = false;
        self.adv(i + 3);
        if let Some(span) = span {
            self.emit(XEv::CM(span), self.stack.len() as u32, pos);
            return Ok(P::Produced);
        }
        Ok(P::Again)
    }

    fn pi(&mut self) -> Result<P> {
        let pos = self.pos_now();
        let end = match self.find("?>", 2)? {
            Ok(e) => e,
            Err(p) => return Ok(p),
        };
        let (s, _) = self.peek();
        let body: String = s[2..end].into();
        let tn = body.find(is_space).unwrap_or(body.len());
        let target = &body[..tn];
        let data = body[tn..].trim_start_matches(is_space);
        if tn < body.len() && tn == 0
            || !is_name(target)
            || target.contains(':')
        {
            return Err(xml_err("a PI target that is not a name").at(pos));
        }
        if target.eq_ignore_ascii_case("xml") {
            if target == "xml" && self.at_start && self.phase == XPhase::Prolog
            {
                self.standalone = xml_decl(
                    data,
                    matches!(self.enc, Enc::Utf16Le | Enc::Utf16Be),
                )
                .map_err(|e| e.at(pos))?;
                self.at_start = false;
                self.adv(end + 2);
                return Ok(P::Again);
            }
            return Err(xml_err("a PI with the target xml").at(pos));
        }
        let spans = if self.cfg.report_pis {
            let ts = self.push_ev_str(target);
            let ds = self.push_ev_str(data);
            Some((ts, ds))
        } else {
            None
        };
        self.at_start = false;
        self.adv(end + 2);
        if let Some((ts, ds)) = spans {
            self.emit(XEv::PI(ts, ds), self.stack.len() as u32, pos);
            return Ok(P::Produced);
        }
        Ok(P::Again)
    }
}
