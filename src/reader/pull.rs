// src/reader/pull.rs
//
// Pulling events one at a time
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use super::Reader;
use crate::engine::err;
use crate::error::Position;
use crate::event::Event;
use crate::options::Options;
use crate::stream::{EventSink, EventSource, Status, Step};
use crate::{ErrorKind, Result};

impl<'g, const N: usize> Reader<'g, N> {
    /// The next event, `NeedInput`, or `End`.
    ///
    /// # Errors
    ///
    /// As the module documentation describes. After an error,
    /// `ErrorKind::State`.
    ///
    /// ```
    /// use exi::{Coding, ErrorKind, Event, Options, Reader, ReaderConfig, Step};
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let grammars = set.attach(&strings)?;
    /// let byte = Options::builder().coding(Coding::ByteAligned).build()?;
    /// let mut r: Reader = Reader::new(ReaderConfig::new(&grammars).options(byte))?;
    /// r.feed(&[0x80, 0x01, 0x02]);                             // <a> cut inside its name
    /// assert!(matches!(r.next()?, Step::Event(Event::StartDocument, _)));
    /// assert!(matches!(r.next()?, Step::NeedInput));           // more may come
    /// r.end_input();
    /// assert_eq!(r.next().unwrap_err().kind(), ErrorKind::Truncated);  // it will not
    /// assert_eq!(r.next().unwrap_err().kind(), ErrorKind::State);
    /// # Ok::<(), exi::Error>(())
    /// ```
    #[allow(clippy::should_implement_trait)] // events borrow the reader: not an Iterator
    pub fn next(&mut self) -> Result<Step<'_>> {
        self.skip_to = None;
        self.step()
    }

    /// The stream's options, once the header has been read.
    ///
    /// ```
    /// use exi::{Coding, Options, Reader, ReaderConfig};
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let grammars = set.attach(&strings)?;
    /// let mut r: Reader = Reader::new(ReaderConfig::new(&grammars))?;
    /// // Options in the header: byte-aligned.
    /// r.feed(&[0xA0, 0x00, 0x4A, 0x01, 0x02, b'a', 0x00]);
    /// r.end_input();
    /// assert_eq!(r.options(), None);
    /// r.next()?;
    /// let byte = Options::builder().coding(Coding::ByteAligned).build()?;
    /// assert_eq!(r.options(), Some(&byte));
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn options(&self) -> Option<&Options> {
        self.sess.as_ref().map(|s| &s.st.opts)
    }

    /// Where the next event starts.
    ///
    /// ```
    /// use exi::{Coding, Options, Reader, ReaderConfig};
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let grammars = set.attach(&strings)?;
    /// let byte = Options::builder().coding(Coding::ByteAligned).build()?;
    /// let mut r: Reader = Reader::new(ReaderConfig::new(&grammars).options(byte))?;
    /// r.feed(&[0x80, 0x01, 0x02, b'a', 0x00]);
    /// r.end_input();
    /// assert_eq!((r.position().byte, r.position().event), (0, 0));
    /// r.next()?;                                               // SD, after the header
    /// assert_eq!((r.position().byte, r.position().event), (1, 1));
    /// r.next()?;                                               // SE(a), 3 octets
    /// assert_eq!((r.position().byte, r.position().event), (4, 2));
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn position(&self) -> Position {
        self.position_now()
    }

    /// Open elements.
    ///
    /// ```
    /// use exi::{Coding, Options, Reader, ReaderConfig, Step};
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let grammars = set.attach(&strings)?;
    /// let byte = Options::builder().coding(Coding::ByteAligned).build()?;
    /// let mut r: Reader = Reader::new(ReaderConfig::new(&grammars).options(byte))?;
    /// // <r><a/></r>
    /// r.feed(&[0x80, 0x01, 0x02, b'r', 0x02, 0x01, 0x02, b'a', 0x00, 0x00]);
    /// r.end_input();
    /// let mut depths = Vec::new();
    /// while let Step::Event(..) = r.next()? { depths.push(r.depth()); }
    /// assert_eq!(depths, [0, 1, 2, 1, 0, 0]);                 // SD SE SE EE EE ED
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn depth(&self) -> u32 {
        self.depth_out
    }

    /// Decodes the rest of the current element without returning its
    /// events. Values are still decoded, to keep the string tables in
    /// step, so this saves conversion, not decoding.
    ///
    /// Returns `Status::End` once the element's EE has been read (or
    /// the stream ended), and `Status::NeedInput` when input runs out
    /// first: give more and call it again. Calling `next` instead gives
    /// up the skip.
    ///
    /// ```
    /// use exi::{Coding, Event, Options, Reader, ReaderConfig, Status, Step};
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// # let strings = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let grammars = set.attach(&strings)?;
    /// let options = Options::builder().coding(Coding::ByteAligned).build()?;
    /// let mut reader = Reader::<64>::new(ReaderConfig::new(&grammars).options(options))?;
    /// reader.feed(&[0x80, 0x01, 0x02, b'a']);
    /// assert!(matches!(reader.next()?, Step::Event(Event::StartDocument, _)));
    /// assert!(matches!(reader.next()?, Step::Event(Event::StartElement(_), _)));
    /// assert_eq!(reader.skip_element()?, Status::NeedInput);
    /// reader.feed(&[0x00]);
    /// reader.end_input();
    /// assert_eq!(reader.skip_element()?, Status::End);
    /// assert!(matches!(reader.next()?, Step::Event(Event::EndDocument, _)));
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn skip_element(&mut self) -> Result<Status> {
        // Returns `End` once the element is skipped (or the stream
        // ended), `NeedInput` to be called again after more input.
        let target = match self.skip_to {
            Some(t) => t,
            None => {
                let d = self.depth();
                if d == 0 {
                    return Err(err(
                        ErrorKind::State,
                        "skip_element outside an element",
                    ));
                }
                self.skip_to = Some(d - 1);
                d - 1
            }
        };
        loop {
            match self.step()? {
                Step::Event(Event::EndElement(_), _) => {
                    if self.depth() <= target {
                        self.skip_to = None;
                        return Ok(Status::End);
                    }
                }
                Step::Event(..) => {}
                Step::NeedInput => return Ok(Status::NeedInput),
                Step::End => {
                    self.skip_to = None;
                    return Ok(Status::End);
                }
            }
        }
    }
}

impl<const N: usize> EventSource for Reader<'_, N> {
    fn next(&mut self) -> Result<Step<'_>> {
        Reader::next(self)
    }
    fn drain(&mut self, sink: &mut dyn EventSink) -> Result<Status> {
        Reader::drain(self, sink)
    }
}
