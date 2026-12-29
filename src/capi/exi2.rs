// src/capi/exi2.rs
//
// C API for EXI 2 streams (preview)
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! EXI 2 streams from C (feature `exi2`), declared by the hand-written
//! `include/exi2.h`.
//!
//! **The format is a draft, and so is this API.** Both change without a
//! new ABI version.
//!
//! [`exi2_reader_new`] and [`exi2_writer_new`] make an `exi_reader` and
//! an `exi_writer`. The functions of `exi.h` work on them, except:
//!
//! | Function | With an EXI 2 stream |
//! |---|---|
//! | `exi_reader_reset`, `exi_writer_reset`, `exi_writer_end_frame` | `EXI_E_STATE` |
//! | `exi_reader_feed` with `EXI_FEED_END_FRAME` | the flag does nothing |
//! | `exi_writer_flush` | does nothing: output is whole octets |
//! | `exi_reader_next` | returns `EXI_EV_SD` to `EXI_EV_ED` for each document, and `EXI_END` after the last |
//!
//! An error ends a reader, as in EXI 1. A writer can go on: after an
//! error in a document, [`exi2_writer_cancel_document`] takes it back.
//!
//! The stream itself is described in [`crate::exi2`].

use super::*;
use crate::exi2::{
    DocumentConfig, GrammarFile, StreamConfig, StreamReader, StreamWriter,
};
use crate::{Error, ErrorKind, OwnedName, Result};

const MAGIC_GRAMMAR: u32 = 0x4558_4932; // "EXI2"

/// [`exi2_reader_config`]: skip documents that have a length and use a
/// grammar the reader does not have.
pub const EXI2_RD_SKIP_MISSING: u32 = 1 << 0;
/// [`exi2_writer_grammar`]: send the digest, not the grammar.
pub const EXI2_BY_DIGEST: u32 = 1 << 0;
/// [`exi2_document_config`]: the document is XML 1.1.
pub const EXI2_DOC_XML_1_1: u32 = 1 << 0;
/// [`exi2_document_config`]: send the document as it is written,
/// without its length. It cannot be cancelled.
pub const EXI2_DOC_STREAMED: u32 = 1 << 1;

/// Opaque: an `.exig` file and the grammars in it. Any number of
/// readers and writers, on any threads, can use one.
#[repr(C)]
pub struct exi2_grammar {
    _private: [u8; 0],
}

struct GrammarObj {
    magic: u32,
    file: GrammarFile,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct exi2_reader_config {
    pub size: u32,
    pub flags: u32,
    pub limits: *const exi_limits,
    /// Grammars the stream may name by digest.
    pub grammars: *const *const exi2_grammar,
    pub grammar_count: usize,
    /// All grammars in the stream: 0 = the default.
    pub max_grammar_bytes: u64,
    pub max_grammars: u32,
    pub _pad: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct exi2_writer_config {
    pub size: u32,
    pub _pad: u32,
    /// NULL: accumulate; see `exi_writer_take`.
    pub write: exi_write_fn,
    pub write_user: *mut c_void,
    pub limits: *const exi_limits,
}

/// Elements of this name use another grammar of the stream, where a
/// wildcard allows them.
#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct exi2_embed {
    pub uri: exi_str,
    pub local: exi_str,
    pub grammar: u32,
    pub _pad: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct exi2_document_config {
    pub size: u32,
    pub flags: u32,
    /// A number from [`exi2_writer_grammar`], or 0 for no schema.
    pub grammar: u32,
    pub _pad: u32,
    /// NULL: the defaults. It may not have a schema id.
    pub options: *const exi_options,
    pub embed: *const exi2_embed,
    pub embed_count: usize,
}

// SAFETY: `size` first, then integers, raw pointers and an
// `Option<fn>`.
unsafe impl Config for exi2_reader_config {}
unsafe impl Config for exi2_writer_config {}
unsafe impl Config for exi2_document_config {}

/// # Safety
///
/// `g` is NULL or a live grammar.
unsafe fn grammar<'a>(g: *const exi2_grammar) -> Option<&'a GrammarObj> {
    // SAFETY: the caller guarantees the pointer.
    let o = unsafe { g.cast::<GrammarObj>().as_ref() }?;
    (o.magic == MAGIC_GRAMMAR).then_some(o)
}

/// `None` for NULL with a length.
///
/// # Safety
///
/// `p` is NULL or valid for `len` items.
unsafe fn items<'a, T>(p: *const T, len: usize) -> Option<&'a [T]> {
    match (p.is_null(), len) {
        (_, 0) => Some(&[]),
        (true, _) => None,
        // SAFETY: the caller guarantees `len` items.
        _ => Some(unsafe { core::slice::from_raw_parts(p, len) }),
    }
}

/// Reads an `.exig` file into `*out`.
///
/// # Safety
///
/// `data` is valid for `len` bytes; `out` is writable.
///
/// ```
/// use exi::capi::{EXI_E_ARG, EXI_OK, exi2::*};
/// use core::ptr::null_mut;
/// let file = include_bytes!("../../fixtures/exi2-stream/reading.exig");
/// unsafe {
///     let mut g = null_mut();
///     assert_eq!(exi2_grammar_new(file.as_ptr(), file.len(), &mut g), EXI_OK);
///     exi2_grammar_free(g);
///     assert_ne!(exi2_grammar_new(file.as_ptr(), 9, &mut g), EXI_OK);   // cut short
///     assert!(g.is_null());
///     assert_eq!(exi2_grammar_new(file.as_ptr(), 9, null_mut()), EXI_E_ARG);
/// }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exi2_grammar_new(
    data: *const u8,
    len: usize,
    out: *mut *mut exi2_grammar,
) -> exi_status {
    if out.is_null() {
        return EXI_E_ARG;
    }
    // SAFETY: the caller guarantees `out` is writable.
    unsafe { out.write(core::ptr::null_mut()) };
    guard(EXI_E_INTERNAL, || {
        // SAFETY: the caller guarantees `data` for `len` bytes.
        let Some(octets) = (unsafe { items(data, len) }) else {
            return EXI_E_ARG;
        };
        match GrammarFile::new(octets) {
            Ok(file) => {
                let o = GrammarObj { magic: MAGIC_GRAMMAR, file };
                // SAFETY: as above.
                unsafe { out.write(Box::into_raw(Box::new(o)).cast()) };
                EXI_OK
            }
            Err(e) => status_of(e.kind()),
        }
    })
}

/// Frees a grammar. Readers and writers that use it keep what they
/// need. NULL is a no-op.
///
/// # Safety
///
/// `g` is NULL or a live grammar.
///
/// ```
/// use exi::capi::exi2::*;
/// unsafe { exi2_grammar_free(core::ptr::null_mut()) };
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exi2_grammar_free(g: *mut exi2_grammar) {
    // SAFETY: the caller guarantees NULL or a live grammar.
    if unsafe { grammar(g) }.is_some() {
        guard((), || {
            let o = g.cast::<GrammarObj>();
            // SAFETY: from Box::into_raw in `exi2_grammar_new`.
            unsafe {
                (*o).magic = 0;
                drop(Box::from_raw(o));
            }
        });
    }
}

/// A new reader of an EXI 2 stream; NULL on a bad config. Use it with
/// the `exi_reader_*` functions.
///
/// # Safety
///
/// `cfg` points to an `exi2_reader_config` of at least `cfg->size`
/// bytes. Its pointers are NULL or valid during the call.
///
/// ```
/// use exi::capi::{*, exi2::*};
/// use core::ptr::null_mut;
/// // <a/>, twice.
/// let stream = [0x91u8, 0x12, 0x03, 0x40, 0x98, 0x40, 0x12, 0x03, 0x40, 0x98, 0x40];
/// unsafe {
///     let mut cfg = core::mem::zeroed::<exi2_reader_config>();
///     assert!(exi2_reader_new(&cfg).is_null());                // size not set
///     cfg.size = size_of::<exi2_reader_config>() as u32;
///     let r = exi2_reader_new(&cfg);
///     exi_reader_feed(r, stream.as_ptr().cast(), stream.len(), EXI_FEED_FINAL, null_mut());
///     let mut ev = core::mem::zeroed::<exi_event>();
///     let mut types = Vec::new();
///     while exi_reader_next(r, &mut ev) == EXI_OK { types.push(ev.r#type); }
///     assert_eq!(types, [EXI_EV_SD, EXI_EV_SE, EXI_EV_EE, EXI_EV_ED].repeat(2));
///     exi_reader_free(r);
/// }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exi2_reader_new(
    cfg: *const exi2_reader_config,
) -> *mut exi_reader {
    // SAFETY: the caller guarantees the config and its pointers.
    unsafe { new_block(cfg, reader_new) }.cast()
}

/// # Safety
///
/// As [`exi2_reader_new`].
unsafe fn reader_new(c: &exi2_reader_config) -> Option<ReaderObj> {
    if c.flags & !EXI2_RD_SKIP_MISSING != 0 {
        return None;
    }
    // SAFETY: the caller guarantees the pointers.
    let mut limits = unsafe { read_limits(c.limits) }?;
    if c.max_grammars != 0 {
        limits = limits.max_grammars(c.max_grammars);
    }
    if c.max_grammar_bytes != 0 {
        limits = limits.max_grammar_bytes(c.max_grammar_bytes);
    }
    let mut cfg = StreamConfig::new()
        .limits(limits)
        .skip_missing(c.flags & EXI2_RD_SKIP_MISSING != 0);
    // SAFETY: as above.
    for g in unsafe { items(c.grammars, c.grammar_count) }? {
        // SAFETY: as above.
        cfg = cfg.known(unsafe { grammar(*g) }?.file.clone());
    }
    let r = AnyReader::Exi2(Box::new(StreamReader::new(cfg).ok()?));
    Some(ReaderObj::new(r, None))
}

/// The grammar number of the current document, or of the last one, and
/// whether it is XML 1.1. `exi_reader_options` has its options.
///
/// Returns `EXI_E_STATE` before the first document, and `EXI_E_ARG` for
/// a reader that is not EXI 2.
///
/// # Safety
///
/// `r` is live; `grammar` and `xml_1_1` are NULL or writable.
///
/// ```
/// use exi::capi::{*, exi2::*};
/// use core::ptr::null_mut;
/// let stream = [0x91u8, 0x12, 0x03, 0x40, 0x98, 0x40];
/// unsafe {
///     let mut cfg = core::mem::zeroed::<exi2_reader_config>();
///     cfg.size = size_of::<exi2_reader_config>() as u32;
///     let r = exi2_reader_new(&cfg);
///     exi_reader_feed(r, stream.as_ptr().cast(), stream.len(), EXI_FEED_FINAL, null_mut());
///     let (mut number, mut xml_1_1) = (9, 9);
///     assert_eq!(exi2_reader_document(r, &mut number, &mut xml_1_1), EXI_E_STATE);
///     let mut ev = core::mem::zeroed::<exi_event>();
///     exi_reader_next(r, &mut ev);                             // SD
///     assert_eq!(exi2_reader_document(r, &mut number, &mut xml_1_1), EXI_OK);
///     assert_eq!((number, xml_1_1), (0, 0));
///     assert_eq!((*exi_reader_options(r)).coding, EXI_CODING_BIT_PACKED);
///     exi_reader_free(r);
/// }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exi2_reader_document(
    r: *mut exi_reader,
    grammar: *mut u32,
    xml_1_1: *mut u32,
) -> exi_status {
    on_reader(r, |o| {
        let AnyReader::Exi2(r) = &*o.reader else { return EXI_E_ARG };
        let Some(number) = r.grammar() else { return EXI_E_STATE };
        // SAFETY: the caller guarantees NULL or writable outputs.
        unsafe {
            if !grammar.is_null() {
                grammar.write(number);
            }
            if !xml_1_1.is_null() {
                xml_1_1.write(r.is_xml_1_1().into());
            }
        }
        EXI_OK
    })
}

/// A new writer of an EXI 2 stream; NULL on a bad config, or when the
/// callback refuses the first octet. Start each document with
/// [`exi2_writer_start_document`], then use the `exi_writer_*`
/// functions.
///
/// # Safety
///
/// `cfg` points to an `exi2_writer_config` of at least `cfg->size`
/// bytes. `write` and `write_user` are valid for the writer's life.
///
/// ```
/// use exi::capi::{*, exi2::*};
/// # use core::ptr::null;
/// unsafe {
///     let mut cfg = core::mem::zeroed::<exi2_writer_config>();
///     cfg.size = size_of::<exi2_writer_config>() as u32;
///     let w = exi2_writer_new(&cfg);
///     let (mut data, mut len) = (null(), 0);
///     assert_eq!(exi_writer_take(w, &mut data, &mut len), EXI_OK);
///     assert_eq!(core::slice::from_raw_parts(data, len), [0x91]);
///     exi_writer_free(w);
/// }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exi2_writer_new(
    cfg: *const exi2_writer_config,
) -> *mut exi_writer {
    // SAFETY: the caller guarantees the config and its pointers.
    unsafe { new_block(cfg, writer_new) }.cast()
}

/// # Safety
///
/// As [`exi2_writer_new`].
unsafe fn writer_new(c: &exi2_writer_config) -> Option<WriterObj> {
    // SAFETY: the caller guarantees the pointers.
    let limits = unsafe { read_limits(c.limits) }?;
    let w = StreamWriter::new(CSink::new(c.write, c.write_user)).ok()?;
    Some(WriterObj::new(AnyWriter::Exi2(w.limits(limits)), None))
}

/// Runs `f` on an EXI 2 writer; `EXI_E_ARG` for any other.
fn on_stream(
    w: *mut exi_writer,
    f: impl FnOnce(&mut StreamWriter<CSink>) -> Result<()>,
) -> exi_status {
    on_writer(w, |o| {
        if !matches!(*o.writer, AnyWriter::Exi2(_)) {
            return EXI_E_ARG;
        }
        o.run(|w| match w {
            AnyWriter::Exi2(w) => f(w),
            _ => Ok(()),
        })
    })
}

fn bad(detail: &'static str) -> Error {
    Error::new(ErrorKind::Arg, detail)
}

/// Adds a grammar to the stream, between documents, and stores its
/// number in `*number`. `flags` is 0 or [`EXI2_BY_DIGEST`], for a peer
/// known to have the grammar.
///
/// # Safety
///
/// `w` and `g` are live; `number` is NULL or writable.
///
/// ```
/// use exi::capi::{*, exi2::*};
/// use core::ptr::{null, null_mut};
/// let file = include_bytes!("../../fixtures/exi2-stream/reading.exig");
/// unsafe {
///     let mut g = null_mut();
///     exi2_grammar_new(file.as_ptr(), file.len(), &mut g);
///     let mut cfg = core::mem::zeroed::<exi2_writer_config>();
///     cfg.size = size_of::<exi2_writer_config>() as u32;
///     let w = exi2_writer_new(&cfg);
///     let mut number = 0;
///     assert_eq!(exi2_writer_grammar(w, g, EXI2_BY_DIGEST, &mut number), EXI_OK);
///     assert_eq!(number, 1);
///     assert_eq!(exi2_writer_grammar(w, g, 0, &mut number), EXI_OK);
///     assert_eq!(number, 2);
///     assert_eq!(exi2_writer_grammar(w, null(), 0, &mut number), EXI_E_ARG);
///     exi2_grammar_free(g);                                    // the writer goes on
///     let (mut data, mut len) = (null(), 0);
///     exi_writer_take(w, &mut data, &mut len);
///     assert_eq!(len, 1 + 33 + 2 + file.len());
///     exi_writer_free(w);
/// }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exi2_writer_grammar(
    w: *mut exi_writer,
    g: *const exi2_grammar,
    flags: u32,
    number: *mut u32,
) -> exi_status {
    on_stream(w, |w| {
        // SAFETY: the caller guarantees a live grammar.
        let file = &unsafe { grammar(g) }.ok_or(bad("no grammar"))?.file;
        let n = match flags {
            0 => w.grammar(file)?,
            EXI2_BY_DIGEST => w.grammar_by_digest(file)?,
            _ => return Err(bad("unknown flag bits")),
        };
        if !number.is_null() {
            // SAFETY: the caller guarantees `number` is writable.
            unsafe { number.write(n) };
        }
        Ok(())
    })
}

/// Writes one octet of padding between documents: a keepalive.
///
/// # Safety
///
/// `w` is live.
///
/// ```
/// use exi::capi::{*, exi2::*};
/// unsafe {
///     let mut cfg = core::mem::zeroed::<exi2_writer_config>();
///     cfg.size = size_of::<exi2_writer_config>() as u32;
///     let w = exi2_writer_new(&cfg);
///     assert_eq!(exi2_writer_padding(w), EXI_OK);
///     exi_writer_free(w);
///     assert_eq!(exi2_writer_padding(core::ptr::null_mut()), EXI_E_ARG);
/// }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exi2_writer_padding(
    w: *mut exi_writer,
) -> exi_status {
    on_stream(w, |w| w.padding())
}

/// Starts a document. End it with `exi_writer_end_document`. NULL for
/// `cfg`: the defaults, without a schema.
///
/// # Safety
///
/// `w` is live; `cfg` is NULL or points to an `exi2_document_config` of
/// at least `cfg->size` bytes. Its pointers are NULL or valid during
/// the call.
///
/// ```
/// use exi::capi::{*, exi2::*};
/// # #[allow(dead_code, unused_imports)] mod fixture { include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/doctest/c_api.rs")); } use fixture::*;
/// unsafe {
///     let mut cfg = core::mem::zeroed::<exi2_writer_config>();
///     cfg.size = size_of::<exi2_writer_config>() as u32;
///     let w = exi2_writer_new(&cfg);
///     let mut doc = core::mem::zeroed::<exi2_document_config>();
///     doc.size = size_of::<exi2_document_config>() as u32;
///     doc.grammar = 1;
///     assert_eq!(exi2_writer_start_document(w, &doc), EXI_E_ARG);      // no such grammar
///     doc.grammar = 0;
///     assert_eq!(exi2_writer_start_document(w, &doc), EXI_OK);
///     assert_eq!(exi_writer_start_element(w, s(""), s("a")), EXI_OK);
///     assert_eq!(exi_writer_end_element(w), EXI_OK);
///     assert_eq!(exi_writer_end_document(w), EXI_OK);
///     let (mut data, mut len) = (null(), 0);
///     exi_writer_take(w, &mut data, &mut len);
///     assert_eq!(core::slice::from_raw_parts(data, len), [0x91, 0x12, 0x03, 0x40, 0x98, 0x40]);
///     exi_writer_free(w);
/// }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exi2_writer_start_document(
    w: *mut exi_writer,
    cfg: *const exi2_document_config,
) -> exi_status {
    on_stream(w, |w| {
        // SAFETY: the caller guarantees the config and its pointers.
        w.start_document(unsafe { document(cfg) }?)
    })
}

/// # Safety
///
/// As [`exi2_writer_start_document`].
unsafe fn document(
    cfg: *const exi2_document_config,
) -> Result<DocumentConfig> {
    const SIZE: &str = "a config without its size";
    // SAFETY: the caller guarantees the config.
    let Some(c) = (unsafe { read_optional(cfg) }).ok_or(bad(SIZE))? else {
        return Ok(DocumentConfig::new(crate::Options::default()));
    };
    if c.flags & !(EXI2_DOC_XML_1_1 | EXI2_DOC_STREAMED) != 0 {
        return Err(bad("unknown flag bits"));
    }
    // SAFETY: the caller guarantees the pointers.
    let options = unsafe { read_optional(c.options) }
        .ok_or(bad(SIZE))?
        .unwrap_or_else(default_options);
    // SAFETY: as above.
    let options = unsafe { options_from(&options) }
        .map_err(|why| bad(why.to_str().unwrap_or_default()))?;
    let mut doc = DocumentConfig::new(options)
        .grammar(c.grammar)
        .xml_1_1(c.flags & EXI2_DOC_XML_1_1 != 0);
    if c.flags & EXI2_DOC_STREAMED != 0 {
        doc = doc.streamed();
    }
    // SAFETY: as above.
    let embed = unsafe { items(c.embed, c.embed_count) };
    for e in embed.ok_or(bad("no list to embed"))? {
        // SAFETY: as above.
        let (uri, local) = unsafe { (str_of(e.uri), str_of(e.local)) };
        let name = uri.zip(local).ok_or(bad("a name that is not UTF-8"))?;
        doc = doc.embed(OwnedName::new(name.0, name.1), e.grammar);
    }
    Ok(doc)
}

/// Takes back the document that is open, for example after
/// `EXI_E_UNENCODABLE`. None of it is sent. `EXI_E_STATE` when none is
/// open, or for a streamed one: that stream cannot go on.
///
/// # Safety
///
/// `w` is live.
///
/// ```
/// use exi::capi::{*, exi2::*};
/// # use core::ptr::null;
/// unsafe {
///     let mut cfg = core::mem::zeroed::<exi2_writer_config>();
///     cfg.size = size_of::<exi2_writer_config>() as u32;
///     let w = exi2_writer_new(&cfg);
///     assert_eq!(exi2_writer_cancel_document(w), EXI_E_STATE);
///     assert_eq!(exi2_writer_start_document(w, null()), EXI_OK);
///     assert_eq!(exi_writer_end_element(w), EXI_E_STATE);      // none is open
///     assert_eq!(exi2_writer_cancel_document(w), EXI_OK);
///     assert_eq!(exi2_writer_start_document(w, null()), EXI_OK);
///     exi_writer_free(w);
/// }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exi2_writer_cancel_document(
    w: *mut exi_writer,
) -> exi_status {
    on_stream(w, |w| w.cancel_document())
}
