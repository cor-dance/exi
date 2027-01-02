// src/writer/wire.rs
//
// Matching productions and writing event codes, names and values
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use super::Writer;
#[cfg(feature = "compression")]
use crate::coding::body::BodyEncoder;
use crate::coding::{Encoder, Sink, names};
use crate::engine::{self, Prepared, WriteCode};
use crate::grammar::Terminal;
use crate::grammar::informed::IProd;
use crate::{Name, NameId, Result};

impl<'g, S: Sink> Writer<'g, S> {
    /// Writes the value of an AT or CH event, the last part of the
    /// event. With pre-compression and compression the value waits for
    /// the end of its block, and the block closes when it holds
    /// `blockSize` values (EXI §9.1).
    pub(super) fn value(
        &mut self,
        name: NameId,
        v: Prepared,
        prefixes: bool,
    ) -> Result<()> {
        let v = match v {
            _ if self.cfg.canonical => {
                crate::canonical::value(v, self.cfg.utc_time)
            }
            v => v,
        };
        match &mut self.enc {
            #[cfg(feature = "compression")]
            BodyEncoder::Block(b) => {
                if b.defer(name, v, prefixes) {
                    b.close(&mut self.tables)?;
                }
                Ok(())
            }
            _ => engine::emit_value(
                &mut self.enc,
                &mut self.tables,
                name,
                &v,
                prefixes,
            ),
        }
    }

    pub(super) fn write_code(&mut self, matched: WriteCode) -> Result<()> {
        for (&part, width) in matched.code.parts().iter().zip(matched.widths) {
            self.enc.nbit(crate::coding::Channel::Structure, part, width)?;
        }
        Ok(())
    }

    pub(super) fn find(&self, t: Terminal) -> Result<Option<WriteCode<'g>>> {
        if let Some(c) = self.st.declared().and_then(|d| d.matched(t)) {
            return Ok(Some(c));
        }
        let table = self.st.table()?;
        Ok(table.matched(t))
    }

    /// The numbers of a name of the schema. `None` also where finding
    /// them that way is not fast.
    #[inline]
    pub(super) fn schema_name(
        &self,
        uri: &str,
        local: &str,
    ) -> Option<NameId> {
        #[cfg(feature = "std")]
        {
            self.st.schema?;
            self.st.grammars.set().name_id(uri, local)
        }
        #[cfg(not(feature = "std"))]
        {
            let _ = (uri, local);
            None
        }
    }

    /// The text of a name of the schema.
    #[inline]
    pub(super) fn name_of(&self, id: NameId) -> Name<'_> {
        #[cfg(feature = "std")]
        let (uri, local) = self.st.grammars.set().name_strings(id);
        #[cfg(not(feature = "std"))]
        let (uri, local) = (
            self.tables.uri_str(id.uri).unwrap_or(""),
            self.tables.local_str(id.uri, id.local).unwrap_or(""),
        );
        Name::new(uri, local)
    }

    /// The place among `prods` of the one that declares an element with
    /// `se`, else an attribute. Comparing a few names is faster than
    /// hashing one.
    #[inline]
    pub(super) fn declared_name(
        &self,
        prods: &[IProd],
        uri: &str,
        local: &str,
        se: bool,
    ) -> Option<usize> {
        let id = |p: &IProd| match p.term {
            Terminal::SE(id) if se => Some(id),
            Terminal::AT(id) if !se => Some(id),
            _ => None,
        };
        if prods.len() <= 16 {
            let is_name = |id| self.name_of(id).is(uri, local);
            return prods.iter().position(|p| id(p).is_some_and(is_name));
        }
        let name = self.schema_name(uri, local)?;
        prods.iter().position(|p| id(p) == Some(name))
    }

    /// The production for a name: SE or AT with the name, then its URI,
    /// then any name.
    pub(super) fn match_name(
        &mut self,
        uri: &str,
        local: &str,
        se: bool,
    ) -> Result<Option<(Terminal, WriteCode<'g>)>> {
        if let Some(d) = self.st.declared() {
            if let Some(i) = self.declared_name(d.prods, uri, local, se) {
                return Ok(Some((d.prods[i].term, d.code(i))));
            }
        }
        let table = self.st.table()?;
        let any = if se { Terminal::SeAny } else { Terminal::AtAny };
        // Nothing to look the name up for.
        if self.st.schema.is_none() && !table.learned_name(se) {
            return Ok(table.matched(any).map(|c| (any, c)));
        }
        let id = self.schema_name(uri, local);
        let u = id.map(|n| n.uri).or_else(|| self.tables.find_uri_str(uri));
        if let Some(id) = id.or_else(|| {
            let owner =
                if se { None } else { self.st.stack.last().map(|f| f.name) };
            self.name_cache.find(&self.tables, owner, u?, local).map(|n| n.0)
        }) {
            let t = if se { Terminal::SE(id) } else { Terminal::AT(id) };
            if let Some(c) = table.matched(t) {
                return Ok(Some((t, c)));
            }
        }
        if let Some(u) = u {
            let t = if se { Terminal::SeUri(u) } else { Terminal::AtUri(u) };
            if let Some(c) = table.matched(t) {
                return Ok(Some((t, c)));
            }
        }
        Ok(table.matched(any).map(|c| (any, c)))
    }

    /// Writes the name part of an SE or AT event; returns its numbers.
    pub(super) fn write_name(
        &mut self,
        t: Terminal,
        n: Name<'_>,
    ) -> Result<(NameId, Option<u32>)> {
        let prefixes = self.st.prefixes();
        let id = match t {
            Terminal::SE(id) | Terminal::AT(id) => id,
            Terminal::SeUri(uri) | Terminal::AtUri(uri) => NameId {
                uri,
                local: names::write_local(
                    &mut self.enc,
                    &mut self.tables,
                    uri,
                    n.local_name(),
                )?,
            },
            _ => names::write_name(&mut self.enc, &mut self.tables, n, false)?,
        };
        let p = if prefixes {
            names::write_prefix(
                &mut self.enc,
                &self.tables,
                id.uri,
                n.prefix(),
            )?;
            n.prefix().and_then(|p| {
                (0..self.tables.prefix_count(id.uri))
                    .find(|i| self.tables.prefix_str(id.uri, *i) == Some(p))
            })
        } else {
            None
        };
        Ok((id, p))
    }

    /// The added production with terminal `t` and a code of `len`
    /// parts, in the current state (non-strict informed states).
    pub(super) fn find_added(
        &self,
        t: Terminal,
        len: u8,
    ) -> Result<Option<WriteCode<'g>>> {
        let table = self.st.table()?;
        Ok(table.matched_with_len(t, len))
    }
}
