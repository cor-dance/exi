// src/writer/dynamic.rs
//
// A writer over any sink, compiled in this crate
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use alloc::boxed::Box;

use super::{Deviations, Writer, WriterConfig};
use crate::coding::Sink;
use crate::error::Position;
use crate::{Event, EventSink, Name, NsDecl, Result, Value};

/// A [`Writer`] over a boxed sink.
///
/// `Writer` is generic, so each crate that uses it compiles it again
/// for each kind of sink. This one is compiled here, once. It calls the
/// sink through a pointer.
///
/// ```
/// use exi::{Coding, DynWriter, EventSink, Header, Options, WriterConfig};
/// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
/// # let strings = GlobalStrings::new(GlobalConfig::new())?;
/// # let set = GrammarSet::schemaless();
/// # let grammars = set.attach(&strings)?;
/// let opts = Options::builder().coding(Coding::ByteAligned).build()?;
/// let cfg = WriterConfig::new(opts, &grammars).header(Header::Bare { cookie: false });
/// let mut out = Vec::new();
/// let mut w = DynWriter::new(Box::new(&mut out), cfg)?;
/// w.start_element("a")?;
/// w.end_element()?;
/// w.end_document()?;
/// drop(w);
/// assert_eq!(out, [0x80, 0x01, 0x02, b'a', 0x00]);
/// # Ok::<(), exi::Error>(())
/// ```
pub struct DynWriter<'g>(Writer<'g, Box<dyn Sink + 'g>>);

impl<'g> DynWriter<'g> {
    /// See [`Writer::new`].
    ///
    /// # Errors
    ///
    /// Those of [`Writer::new`].
    pub fn new(
        sink: Box<dyn Sink + 'g>,
        cfg: WriterConfig<'g>,
    ) -> Result<Self> {
        Writer::new(sink, cfg).map(DynWriter)
    }
    /// See [`Writer::reset`].
    pub fn reset(&mut self, sink: Box<dyn Sink + 'g>) -> Box<dyn Sink + 'g> {
        self.0.reset(sink)
    }
    /// See [`Writer::write_tag`].
    ///
    /// # Errors
    ///
    /// Those of [`Writer::write_tag`].
    pub fn write_tag(
        &mut self,
        name: Name<'_>,
        namespaces: &[NsDecl<'_>],
        attrs: &[(Name<'_>, Value<'_>)],
    ) -> Result<()> {
        self.0.write_tag(name, namespaces, attrs)
    }
    /// See [`Writer::flush`].
    ///
    /// # Errors
    ///
    /// Those of [`Writer::flush`].
    pub fn flush(&mut self) -> Result<u8> {
        self.0.flush()
    }
    /// See [`Writer::end_frame`].
    ///
    /// # Errors
    ///
    /// Those of [`Writer::end_frame`].
    pub fn end_frame(&mut self) -> Result<&[u8]> {
        self.0.end_frame()
    }
    /// See [`Writer::end_document`].
    ///
    /// # Errors
    ///
    /// Those of [`Writer::end_document`].
    pub fn end_document(&mut self) -> Result<()> {
        self.0.end_document()
    }
    /// See [`Writer::position`].
    pub fn position(&self) -> Position {
        self.0.position()
    }
    /// See [`Writer::deviations`].
    pub fn deviations(&self) -> Option<&Deviations> {
        self.0.deviations()
    }
}

impl EventSink for DynWriter<'_> {
    fn event(&mut self, ev: &Event<'_>) -> Result<()> {
        self.0.event(ev)
    }
}
