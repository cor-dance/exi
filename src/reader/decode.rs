// src/reader/decode.rs
//
// Decoding EXI headers and body events
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

#[cfg(feature = "compression")]
use alloc::string::String;
use alloc::vec::Vec;

use super::input::input_view;
use super::{Phase, Reader, Sequence, Session};
#[cfg(feature = "compression")]
use crate::NameId;
use crate::coding::Decoder;
#[cfg(feature = "compression")]
use crate::coding::block::BlockRead;
use crate::coding::body::BodyDecoder;
use crate::coding::names::ReadTables;
use crate::engine::{
    self, Decoded, Probe, State, Top, TryTables, check_options, err,
};
#[cfg(feature = "compression")]
use crate::engine::{DVal, Slot};
use crate::grammar::Terminal;
use crate::header::parse_header_split;
use crate::tables::SessionTables;
use crate::{Coding, ErrorKind, Result};

/// Each attempt at an incomplete event starts at the same bit.
pub(super) struct BodyInput<'a> {
    first: &'a [u8],
    second: &'a [u8],
    bit: u8,
    complete: bool,
}

impl BodyInput<'_> {
    fn decoder(&self, coding: Coding) -> BodyDecoder<'_> {
        BodyDecoder::new(coding, self.first, self.second, self.bit)
    }

    fn decode<T: ReadTables>(
        &self,
        st: &State<'_>,
        tables: &mut T,
        dec: &mut Decoded,
        defer: bool,
    ) -> Result<u64> {
        let mut d = self.decoder(st.opts.coding());
        engine::decode(st, &mut d, tables, dec, defer)?;
        Ok(d.bit_position())
    }

    fn event(
        &mut self,
        sess: &mut Session<'_>,
        dec: &mut Decoded,
        defer: bool,
    ) -> Result<u64> {
        if !self.complete {
            // Hits and single values are safe on partial input. Before
            // changing name tables or adding several values, check that
            // the entire event is available with a read-only probe.
            let mut direct = TryTables::new(&mut sess.tables);
            let result = self.decode(&sess.st, &mut direct, dec, defer);
            if !direct.need_probe {
                return result;
            }
            let mut probe = Probe::new(&sess.tables);
            self.decode(&sess.st, &mut probe, dec, defer)?;
            // The committing pass may mutate the tables. Never retry it.
            self.complete = true;
        }
        self.decode(&sess.st, &mut sess.tables, dec, defer)
    }

    /// Reads one value of a channel into `text` or the value returned,
    /// trying partial input as [`event`](Self::event) does.
    #[cfg(feature = "compression")]
    pub(super) fn value(
        &mut self,
        sess: &mut Session<'_>,
        slot: Slot,
        name: NameId,
        text: &mut String,
    ) -> Result<(DVal, u64)> {
        if !self.complete {
            let mut direct = TryTables::new(&mut sess.tables);
            let result =
                self.decode_value(&sess.st, &mut direct, slot, name, text);
            if !direct.need_probe {
                return result;
            }
            let mut probe = Probe::new(&sess.tables);
            self.decode_value(&sess.st, &mut probe, slot, name, text)?;
            self.complete = true;
        }
        self.decode_value(&sess.st, &mut sess.tables, slot, name, text)
    }

    #[cfg(feature = "compression")]
    fn decode_value<T: ReadTables>(
        &self,
        st: &State<'_>,
        tables: &mut T,
        slot: Slot,
        name: NameId,
        text: &mut String,
    ) -> Result<(DVal, u64)> {
        // Values are byte-aligned in both compressed codings.
        let mut d = self.decoder(Coding::ByteAligned);
        text.clear();
        let v = engine::decode_value(st, &mut d, tables, slot, name, text)?;
        Ok((v, d.bit_position()))
    }
}

impl<'g, const N: usize> Reader<'g, N> {
    fn read_header(&mut self) -> Result<Option<()>> {
        #[cfg(feature = "exi2")]
        if let Some(opts) = self.exi2.as_mut().and_then(|x| x.given.take()) {
            return self.start_body(opts).map(Some);
        }
        let Some((n, final_input)) = self.limit() else {
            // A frame is held whole until `end_frame`.
            self.check_spill()?;
            self.spill_if_full();
            return Ok(None);
        };
        let (a, b) = input_view(&self.ring, &self.spill, self.spilling, n);
        let Some(h) = parse_header_split(a, b, &self.cfg.limits)? else {
            if final_input {
                return Err(err(
                    ErrorKind::Truncated,
                    "input ends inside the header",
                ));
            }
            self.spill_if_full();
            return Ok(None);
        };
        let Some(opts) = h.options.or_else(|| self.cfg.options.clone()) else {
            return Err(err(
                ErrorKind::Header,
                "no options in the header and none given",
            ));
        };
        self.cfg.sequence.check_options(&opts)?;
        check_options(&opts, self.cfg.grammars)?;
        self.consume((h.body_offset_bits / 8) as usize);
        // A bit-packed body starts inside the header's last octet.
        self.bit = (h.body_offset_bits % 8) as u8;
        self.start_body(opts).map(Some)
    }

    fn start_body(&mut self, opts: crate::Options) -> Result<()> {
        #[cfg(feature = "compression")]
        {
            self.block = match opts.coding() {
                Coding::PreCompression => {
                    Some(BlockRead::new(false, opts.block_size()))
                }
                Coding::Compression => {
                    Some(BlockRead::new(true, opts.block_size()))
                }
                _ => None,
            };
        }
        if let Some(mut old) = self.sess.take() {
            self.spare = old.tables.take_spare();
        }
        let (st, mut tables) = engine::new_session(
            opts,
            self.cfg.grammars,
            self.cfg.limits,
            SessionTables::new_for_reader,
        );
        tables.use_spare(core::mem::take(&mut self.spare));
        self.sess = Some(Session {
            st,
            tables,
            ns: Vec::new(),
            #[cfg(feature = "exi2")]
            grammars: Vec::new(),
            #[cfg(feature = "exi2")]
            change: Default::default(),
        });
        #[cfg(feature = "exi2")]
        self.allow_embedded();
        self.depth_out = 0;
        self.sc_collect = false;
        self.phase = Phase::Body;
        self.dec.clear();
        Ok(())
    }

    /// Consume the bits of one complete event or channel value. Leave
    /// partial input in place for the next call.
    pub(super) fn read_body<T>(
        &mut self,
        read: impl FnOnce(
            &mut BodyInput<'_>,
            &mut Session<'g>,
            &mut Decoded,
        ) -> Result<(T, u64)>,
    ) -> Result<Option<T>> {
        #[cfg(feature = "compression")]
        let inflated = self
            .block
            .as_ref()
            .filter(|b| b.deflate)
            .map(|b| &b.z.out[b.z.pos..]);
        #[cfg(not(feature = "compression"))]
        let inflated: Option<&[u8]> = None;
        let (first, second, final_input) = if let Some(bytes) = inflated {
            (bytes, &[][..], true)
        } else {
            let Some((n, end)) = self.limit() else {
                self.spill_if_full();
                return Ok(None);
            };
            let (a, b) = input_view(&self.ring, &self.spill, self.spilling, n);
            (a, b, end)
        };
        let mut input = BodyInput {
            first,
            second,
            bit: self.bit,
            complete: final_input,
        };
        let sess = self.sess.as_mut().expect("body has a session");
        match read(&mut input, sess, &mut self.dec) {
            Ok((value, used)) => {
                self.advance_input(used, inflated.is_some());
                Ok(Some(value))
            }
            Err(e) if !input.complete && e.kind() == ErrorKind::Truncated => {
                self.spill_if_full();
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    /// Decodes one body event into `self.dec`; `None` when more input
    /// is needed.
    fn read_event(&mut self) -> Result<Option<()>> {
        self.check_spill()?;
        let frames = self.cfg.sequence == Sequence::Frames;
        let sess = self.sess.as_ref().ok_or_else(|| {
            err(ErrorKind::Internal, "body without a session")
        })?;
        let at_top = sess.st.stack.is_empty();
        if frames
            && at_top
            && self.frame_ends.is_empty()
            && self.ended
            && self.available() == 0
        {
            // A libexi convention: a frame sequence may end without ED.
            self.phase = Phase::End;
            return Ok(None);
        }
        // Compression: the block's structure is in a DEFLATE stream,
        // inflated whole first.
        if self.inflated() && !self.inflate_stream()? {
            return Ok(None);
        }
        let defer = self.blocks();
        let frame_bounded = frames && !self.frame_ends.is_empty();
        #[cfg(feature = "exi2")]
        self.sess.as_mut().unwrap().change_grammar()?;
        let event = self.read_body(|input, sess, dec| {
            let used = input.event(sess, dec, defer)?;
            Ok(((), used))
        });
        match event {
            Ok(Some(())) => {}
            Ok(None) => return Ok(None),
            Err(e) if e.kind() == ErrorKind::Truncated && frame_bounded => {
                return Err(err(
                    ErrorKind::Grammar,
                    "a frame ends inside an element",
                ));
            }
            Err(e) => return Err(e),
        }
        self.note_deferred();
        let sess = self.sess.as_mut().unwrap();
        sess.apply(&mut self.dec)?;
        let term = self.dec.term.unwrap();
        if sess.st.opts.self_contained() {
            if (self.sc_se && !sess.repeats_sc_name(&self.dec))
                || (self.sc_ed && term != Terminal::ED)
            {
                return Err(err(
                    ErrorKind::Grammar,
                    "a self-contained element is not that element alone",
                ));
            }
            match term {
                Terminal::SC => {
                    if self.collecting {
                        self.sc_collect = true;
                    }
                    self.sc_se = true;
                }
                Terminal::SE(_) | Terminal::SeAny | Terminal::SeUri(_)
                    if self.sc_se =>
                {
                    self.sc_se = false;
                    self.suppress = true;
                }
                Terminal::EE
                    if sess.st.in_sc() && sess.st.stack.is_empty() =>
                {
                    self.sc_ed = true
                }
                Terminal::ED if self.sc_ed => {
                    self.suppress = true;
                    sess.tables.end_self_contained()?;
                    sess.st.end_sc()?;
                    // A nested self-contained element: the fragment
                    // around it ends with it.
                    self.sc_ed = sess.st.in_sc() && sess.st.stack.is_empty();
                }
                _ => {}
            }
        }
        #[cfg(feature = "exi2")]
        match term {
            Terminal::FR => {
                self.suppress = true;
                // Any namespaces of the element around it have come.
                self.collecting = false;
            }
            // The values of a block come after ED.
            Terminal::ED if !self.blocks() && !self.suppress => {
                self.end_exi2()?
            }
            _ => {}
        }
        // A self-contained element's fragment starts and ends on an
        // octet, and a stream ends with padding to one.
        if matches!(term, Terminal::SC | Terminal::ED) && self.bit != 0 {
            self.consume(1);
            self.bit = 0;
        }
        if frames {
            let sess = self.sess.as_ref().expect("checked above");
            // A self-contained element ends at the ED of its fragment.
            let ends = match term {
                Terminal::EE => !sess.st.in_sc(),
                Terminal::ED => self.suppress && !sess.st.in_sc(),
                _ => false,
            };
            if ends && sess.st.stack.is_empty() {
                match self.frame_ends.front() {
                    Some(&end) if end == self.pos => {
                        self.frame_ends.pop_front();
                    }
                    Some(_) => {
                        return Err(err(
                            ErrorKind::Grammar,
                            "octets after the element in a frame",
                        ));
                    }
                    None => {}
                }
            }
        }
        Ok(Some(()))
    }

    /// Advances to the next event; `Ok(false)` for need-input,
    /// `Ok(true)` with `self.dec` set, or `self.phase == End`.
    pub(super) fn advance(&mut self) -> Result<bool> {
        loop {
            match self.phase {
                Phase::End => return Ok(true),
                Phase::Header => {
                    if self.cfg.sequence == Sequence::Streams
                        && self.sess.is_some()
                        && self.ended
                        && self.available() == 0
                    {
                        self.phase = Phase::End;
                        continue;
                    }
                    return Ok(self.read_header()?.is_some());
                }
                Phase::Body => {
                    let done = self
                        .sess
                        .as_ref()
                        .is_some_and(|s| s.st.top == Top::Done);
                    if done {
                        match self.cfg.sequence {
                            Sequence::Streams => {
                                self.phase = Phase::Header;
                                continue;
                            }
                            _ => {
                                if self.ended {
                                    self.phase = Phase::End;
                                    continue;
                                }
                                // Bytes after the document are
                                // ignored. Drop them, so a full
                                // buffer still takes input until
                                // the end of input.
                                let n = self.available();
                                self.consume(n);
                                self.frame_ends.clear();
                                return Ok(false);
                            }
                        }
                    }
                    match self.read_event()? {
                        Some(()) => return Ok(true),
                        None if self.phase == Phase::End => continue,
                        None => return Ok(false),
                    }
                }
            }
        }
    }
}
