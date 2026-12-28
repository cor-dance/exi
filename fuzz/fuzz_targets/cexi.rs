//! The C writer: calls chosen by the input, in any order, with good and
//! bad arguments. A fatal error stops the writer until it is reset. A
//! document it finishes reads back with the elements, attributes and
//! text it accepted, and the events read, given to a second writer as
//! they are, make a stream with the same events.
#![no_main]

#[path = "support/c_api.rs"]
mod c_api;

use c_api::*;
use core::ffi::{CStr, c_void};
use core::ptr::{null, null_mut};
use exi::capi::*;
use libfuzzer_sys::fuzz_target;
use std::sync::OnceLock;

const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
const XML: &str = "http://www.w3.org/XML/1998/namespace";
const XMLNS: &str = "http://www.w3.org/2000/xmlns/";
/// Elements: those of `complex.xsd` and some others.
const ELEMENTS: &[(&str, &str)] = &[
    ("urn:c", "doc"),
    ("urn:c", "shape"),
    ("urn:c", "circle"),
    ("urn:c", "box"),
    ("urn:c", "note"),
    ("urn:c", "k"),
    ("urn:c", "v"),
    ("urn:c", "m"),
    ("urn:c", "any"),
    ("urn:c", "b"),
    ("urn:c", "all"),
    ("urn:c", "x"),
    ("urn:c", "y"),
    ("urn:c", "z"),
    ("urn:c", "nums"),
    ("urn:c", "p"),
    ("urn:c", "g"),
    ("urn:c", "typed"),
    ("urn:c", "empty"),
    ("urn:c", "name"),
    ("urn:c", "extra"),
    ("urn:other", "o"),
    ("", "a"),
    ("", ""),
    ("", "a b"),
    (XML, "x"),
];
const ATTRIBUTES: &[(&str, &str)] = &[
    ("", "version"),
    ("", "id"),
    ("", "zlast"),
    ("urn:other", "flag"),
    ("", "unit"),
    ("", "kind"),
    (XSI, "type"),
    (XSI, "nil"),
    (XML, "space"),
    (XML, "lang"),
    (XMLNS, "p"),
    ("", "xmlns"),
    ("", "a"),
    ("urn:x", "a"),
    ("", "1"),
];
const TEXTS: &[&str] = &[
    "",
    "text",
    " ",
    "\r\n\t",
    "a&b<c>\"'",
    "]]>",
    "é😀",
    "1.0",
    "42",
    "true",
    "low",
    "low high",
    "A0-FF",
    "Derived",
    "p:Base",
    "false",
    "preserve",
    "-7",
    "a--b-",
    "p",
    "urn:c",
    "\u{10451}\u{10473}\u{10452}",
    "99999999999999999999",
];

/// The strings of one call: gone right after it, so that a pointer the
/// writer kept is found.
#[derive(Default)]
struct Keep {
    bytes: Vec<Box<[u8]>>,
    lists: Vec<Box<[exi_value]>>,
    ns: Option<Box<exi_nsdecl>>,
}

impl Keep {
    fn str(&mut self, s: &[u8]) -> exi_str {
        if s.is_empty() {
            return exi_str { ptr: null(), len: 0 };
        }
        self.bytes.push(s.into());
        c_str(self.bytes.last().unwrap())
    }
    /// A word, or some bytes of the input, UTF-8 or not.
    fn text(&mut self, inp: &mut Input) -> exi_str {
        let b = inp.byte();
        if b < 0xc0 {
            return self.str(TEXTS[b as usize % TEXTS.len()].as_bytes());
        }
        let s = inp.bytes((b & 0x3f) as usize);
        self.str(s)
    }
    fn name(
        &mut self,
        inp: &mut Input,
        names: &[(&str, &str)],
    ) -> (exi_str, exi_str) {
        let b = inp.byte();
        if b < 0xf0 {
            let (u, l) = names[b as usize % names.len()];
            return (self.str(u.as_bytes()), self.str(l.as_bytes()));
        }
        (self.text(inp), self.text(inp))
    }

    fn value(&mut self, inp: &mut Input, deep: bool) -> exi_value {
        let mut v = unsafe { core::mem::zeroed::<exi_value>() };
        let b = inp.byte();
        v.r#type = u32::from(b % 12);
        v.flags = u32::from(inp.byte() & 0x1f);
        let mut int = || {
            let n = inp.byte();
            i64::from_le_bytes(core::array::from_fn(|i| {
                if i < (n & 15) as usize { inp.byte() } else { 0 }
            })) ^ if n & 0x80 != 0 { -1 } else { 0 }
        };
        match v.r#type {
            EXI_V_BOOL => v.u.boolean = int() as i32,
            EXI_V_INT => v.u.integer = int(),
            EXI_V_DECIMAL => {
                v.u.dec = exi_decimal {
                    negative: (b >> 4 & 1) as u32,
                    integral: int() as u64,
                    fraction: int() as u64,
                    fraction_digits: int() as u32,
                }
            }
            EXI_V_FLOAT => {
                v.u.flt = exi_float {
                    mantissa: int(),
                    exponent: int() as i32,
                    _pad: 0,
                }
            }
            EXI_V_DATETIME => {
                v.u.datetime = exi_datetime {
                    kind: int() as u32,
                    tz_minutes: int() as i32,
                    year: int(),
                    month: int() as u8,
                    day: int() as u8,
                    hour: int() as u8,
                    minute: int() as u8,
                    second: int() as u8,
                    has_tz: b >> 4 & 1,
                    has_frac: b >> 5 & 1,
                    _pad: 0,
                    frac_digits: int() as u32,
                    frac: int() as u64,
                }
            }
            EXI_V_BINARY => {
                let s = self.text(inp);
                v.u.binary = exi_bytes { ptr: s.ptr.cast(), len: s.len };
            }
            EXI_V_QNAME => {
                let (uri, local) = self.name(inp, ELEMENTS);
                v.u.qname = c_name(uri, local, self.text(inp));
            }
            EXI_V_LIST if deep => {
                let n = inp.byte() & 7;
                let l: Box<[exi_value]> =
                    (0..n).map(|_| self.value(inp, false)).collect();
                v.u.list = exi_list { items: l.as_ptr(), count: l.len() };
                self.lists.push(l);
            }
            EXI_V_ENUM => v.u.enum_ordinal = int() as u32,
            _ => {}
        }
        v.text = self.text(inp);
        v
    }
}

fn c_name(uri: exi_str, local: exi_str, prefix: exi_str) -> exi_name {
    exi_name {
        uri,
        local,
        prefix,
        uri_id: EXI_NO_ID,
        local_id: EXI_NO_ID,
        global_uri: EXI_NO_ID,
        global_local: EXI_NO_ID,
    }
}

/// What a document holds, whatever the options keep: elements,
/// attributes and text.
#[derive(Clone, PartialEq, Debug)]
enum Item {
    Start(String, String),
    Attribute(String, String, String),
    Text(String),
    End,
}

#[derive(Clone, Default)]
struct Content {
    items: Vec<Item>,
    /// The names of the attributes of the last start tag.
    tag: Vec<(String, String)>,
    /// A typed value was written: the text it becomes is not compared.
    typed: bool,
    /// An attribute twice, a declaration as an attribute, or a URI or
    /// prefix XML cannot hold; in XML text also an entity reference or
    /// a DOCTYPE. The XML writer writes them as given, so its text need
    /// not read back.
    loose: bool,
    /// An event was refused. Canonical EXI has then written the text
    /// before it, so text after it stands apart.
    refused: bool,
    /// A flush inside a start tag, or an event the writer refused
    /// there, wrote what the tag had so far. A copy has all its
    /// declarations first, sorted if canonical, so its names can get
    /// other prefixes from the string tables, and its values other
    /// types from a schema.
    split: bool,
}

impl Content {
    fn start(&mut self, uri: String, local: String) {
        self.tag.clear();
        self.loose |= uri == XMLNS || !xml_text(&uri);
        self.items.push(Item::Start(uri, local));
    }
    /// The start tag so far is written (writer rule 7).
    fn tag_written(&mut self) {
        self.split |= matches!(
            self.items.last(),
            Some(Item::Start(..) | Item::Attribute(..))
        );
    }
    fn text(&mut self, t: &str) {
        match self.items.last_mut() {
            Some(Item::Text(s)) => s.push_str(t),
            _ if t.is_empty() => {}
            _ => self.items.push(Item::Text(t.into())),
        }
    }
    fn attribute(&mut self, uri: &str, local: &str, text: &str) {
        // Declarations become NS events, and the writer puts xsi:type
        // and xsi:nil in a form of its own.
        let declares = uri == XMLNS || (uri.is_empty() && local == "xmlns");
        let name = (uri.to_string(), local.to_string());
        self.loose |= declares || self.tag.contains(&name) || !xml_text(uri);
        self.tag.push(name);
        if !declares && uri != XSI {
            self.items.push(Item::Attribute(
                uri.into(),
                local.into(),
                text.into(),
            ));
        }
    }
    fn read(events: &[Ev]) -> Content {
        let mut c = Content::default();
        for e in events {
            match e.kind {
                EXI_EV_SE => c.start(e.uri.clone(), e.local.clone()),
                EXI_EV_EE => c.items.push(Item::End),
                EXI_EV_AT => c.attribute(&e.uri, &e.local, &e.text),
                EXI_EV_CH => c.text(&e.text),
                _ => {}
            }
        }
        c
    }
    /// The items, attributes sorted, with or without their text.
    fn essence(&self, text: bool) -> Vec<Item> {
        let mut out: Vec<Item> = self
            .items
            .iter()
            .filter(|i| text || !matches!(i, Item::Text(_)))
            .cloned()
            .collect();
        for run in out.chunk_by_mut(|a, b| {
            matches!((a, b), (Item::Attribute(..), Item::Attribute(..)))
        }) {
            for i in run.iter_mut() {
                if let (Item::Attribute(_, _, t), false) = (i, text) {
                    t.clear();
                }
            }
            run.sort_by(|a, b| match (a, b) {
                (Item::Attribute(u, l, t), Item::Attribute(v, m, s)) => {
                    (u, l, t).cmp(&(v, m, s))
                }
                _ => core::cmp::Ordering::Equal,
            });
        }
        out
    }
}

/// The `write` callback's output; once `fail_at` octets are there it
/// returns `status`.
struct Out {
    bytes: Vec<u8>,
    fail_at: usize,
    status: exi_status,
}

extern "C" fn write(
    user: *mut c_void,
    data: *const u8,
    len: usize,
) -> exi_status {
    let o = unsafe { &mut *user.cast::<Out>() };
    if o.bytes.len() + len > o.fail_at {
        return o.status;
    }
    if len > 0 {
        o.bytes.extend_from_slice(unsafe {
            core::slice::from_raw_parts(data, len)
        });
    }
    EXI_OK
}

struct Calls {
    w: *mut exi_writer,
    out: *mut Out,
    callback: bool,
    content: Content,
    frames: Vec<Vec<u8>>,
    /// Top-level elements since the last frame. The reader takes frames
    /// of one element; the writer does not count them.
    in_frame: usize,
    bad_frames: bool,
    open: usize,
    /// After a fatal error, until a reset.
    dead: bool,
    /// Finished documents.
    done: Vec<(Vec<u8>, Content)>,
}

impl Calls {
    /// A refused event still wrote the start tag before it, as the
    /// writer matches each event against the whole tag. Attributes and
    /// declarations are refused before that.
    fn refused(&mut self, s: exi_status) {
        if s == EXI_E_UNENCODABLE && !self.dead {
            self.content.tag_written();
        }
    }

    /// Whether the call was accepted; checks what must follow an error.
    unsafe fn ok(&mut self, s: exi_status) -> bool {
        if trace() {
            eprintln!("  {s}");
        }
        if self.dead {
            assert!(s == EXI_E_STATE || s == EXI_E_ARG, "{s} after an error");
            return false;
        }
        assert_ne!(s, EXI_E_INTERNAL);
        if s == EXI_OK {
            return true;
        }
        if s != EXI_E_ARG {
            let mut msg = null();
            unsafe {
                assert_eq!(
                    status(exi_writer_error(self.w, &mut msg)),
                    status(s)
                );
                CStr::from_ptr(msg).to_str().unwrap();
            }
            self.dead = s != EXI_E_UNENCODABLE;
            self.content.refused = true;
        }
        false
    }

    unsafe fn take(&mut self) {
        let (mut p, mut n) = (null(), 0);
        unsafe {
            let s = exi_writer_take(self.w, &mut p, &mut n);
            if self.callback {
                assert_eq!(s, EXI_E_STATE);
                return;
            }
            assert_eq!(s, EXI_OK);
            if n > 0 {
                let b = core::slice::from_raw_parts(p, n);
                (*self.out).bytes.extend_from_slice(b);
            }
        }
    }

    unsafe fn end_element(&mut self) -> bool {
        if trace() {
            eprint!("end");
        }
        let s = unsafe { exi_writer_end_element(self.w) };
        let ok = unsafe { self.ok(s) };
        self.refused(s);
        if ok {
            self.content.items.push(Item::End);
            self.open -= 1;
            self.in_frame += usize::from(self.open == 0);
        }
        ok
    }

    unsafe fn end_document(&mut self) -> bool {
        unsafe {
            if trace() {
                eprint!("end document");
            }
            let s = exi_writer_end_document(self.w);
            if !self.ok(s) {
                return false;
            }
            self.take();
            let bytes = core::mem::take(&mut (*self.out).bytes);
            let content = core::mem::take(&mut self.content);
            self.done.push((bytes, content));
        }
        true
    }

    unsafe fn reset(&mut self, xml: bool) -> bool {
        let s = unsafe { exi_writer_reset(self.w) };
        if xml {
            assert_eq!(s, EXI_E_STATE);
            return false;
        }
        assert_eq!(s, EXI_OK);
        unsafe { (*self.out).bytes.clear() };
        self.content = Content::default();
        self.frames.clear();
        self.in_frame = 0;
        self.bad_frames = false;
        self.open = 0;
        self.dead = false;
        true
    }

    /// One event through `exi_writer_event`.
    unsafe fn event(&mut self, inp: &mut Input, cfg: &exi_writer_config) {
        let xml = cfg.format == EXI_FORMAT_XML;
        let mut k = Keep::default();
        let mut e = unsafe { core::mem::zeroed::<exi_event>() };
        e.r#type = u32::from(inp.byte() % 14);
        match e.r#type {
            EXI_EV_SE => {
                let (u, l) = k.name(inp, ELEMENTS);
                e.name = c_name(u, l, k.text(inp));
            }
            EXI_EV_AT => {
                let (u, l) = k.name(inp, ATTRIBUTES);
                e.name = c_name(u, l, k.text(inp));
                e.value = k.value(inp, true);
            }
            EXI_EV_CH => e.value = k.value(inp, true),
            EXI_EV_NS => {
                let d = Box::new(exi_nsdecl {
                    prefix: k.text(inp),
                    uri: k.text(inp),
                    local_element_ns: u32::from(inp.byte() & 1),
                    _pad: 0,
                });
                e.ns = &*d;
                e.ns_count = usize::from(inp.byte() != 0);
                k.ns = Some(d);
            }
            // End tags and ends of documents are calls of their own.
            EXI_EV_EE | EXI_EV_ED => return,
            _ => {
                e.name.local = k.text(inp);
                e.value.text = k.text(inp);
                e.pubid = k.text(inp);
                e.sysid = k.text(inp);
            }
        }
        unsafe {
            if trace() {
                eprint!(
                    "event {} {:?} {:?} value {} {:?}",
                    e.r#type,
                    show(e.name.uri),
                    show(e.name.local),
                    e.value.r#type,
                    show(e.value.text)
                );
            }
            let s = exi_writer_event(self.w, &e);
            if ![EXI_EV_AT, EXI_EV_NS].contains(&e.r#type) {
                self.refused(s);
            }
            let bad = e.r#type == 0
                || e.r#type > EXI_EV_SC
                || (e.r#type == EXI_EV_NS && e.ns_count != 1);
            assert!(!bad || s == EXI_E_ARG);
            if !self.ok(s) {
                return;
            }
            let name = |s: exi_str| lossless(s);
            match e.r#type {
                EXI_EV_SE => {
                    self.open += 1;
                    self.content.start(name(e.name.uri), name(e.name.local));
                }
                EXI_EV_AT | EXI_EV_CH => {
                    if e.r#type == EXI_EV_AT {
                        let p = name(e.name.prefix);
                        self.content.loose |= p == "xml" || p == "xmlns";
                    }
                    let plain = e.value.r#type <= EXI_V_STRING;
                    self.content.typed |= !plain;
                    let t =
                        if plain { name(e.value.text) } else { String::new() };
                    if e.r#type == EXI_EV_AT {
                        self.content.attribute(
                            &name(e.name.uri),
                            &name(e.name.local),
                            &t,
                        );
                    } else {
                        self.content.text(&t);
                    }
                }
                EXI_EV_DT | EXI_EV_ER => self.content.loose |= xml,
                _ => {}
            }
        }
    }

    unsafe fn call(
        &mut self,
        inp: &mut Input,
        cfg: &exi_writer_config,
    ) -> bool {
        let xml = cfg.format == EXI_FORMAT_XML;
        let mut k = Keep::default();
        unsafe {
            match inp.byte() % 20 {
                0..4 => {
                    let (u, l) = k.name(inp, ELEMENTS);
                    if trace() {
                        eprint!("start {:?} {:?}", show(u), show(l));
                    }
                    let s = exi_writer_start_element(self.w, u, l);
                    self.refused(s);
                    if self.ok(s) {
                        self.open += 1;
                        self.content.start(lossless(u), lossless(l));
                    }
                }
                4..7 => {
                    let (u, l) = k.name(inp, ATTRIBUTES);
                    let t = k.text(inp);
                    if trace() {
                        eprint!(
                            "attribute {:?} {:?} {:?}",
                            show(u),
                            show(l),
                            show(t)
                        );
                    }
                    let s = exi_writer_attribute(self.w, u, l, t);
                    if self.ok(s) {
                        self.content.attribute(
                            &lossless(u),
                            &lossless(l),
                            &lossless(t),
                        );
                    }
                }
                7..9 => {
                    let t = k.text(inp);
                    if trace() {
                        eprint!("text {:?}", show(t));
                    }
                    let s = exi_writer_text(self.w, t);
                    self.refused(s);
                    if self.ok(s) {
                        self.content.text(&lossless(t));
                    }
                }
                9..13 => {
                    // With nothing open this is a fatal error: rarely.
                    if self.open > 0 || inp.byte() == 0 {
                        self.end_element();
                    }
                }
                13..16 => self.event(inp, cfg),
                16 => {
                    let mut bits = 99;
                    let s = exi_writer_flush(self.w, &mut bits);
                    self.ok(s);
                    self.content.tag_written();
                    assert!(bits < 8);
                }
                17 => self.take(),
                18 => {
                    let frames = !xml && cfg.sequence == EXI_SEQ_FRAMES;
                    if !frames || self.open > 0 {
                        if inp.byte() != 0 {
                            return true;
                        }
                    }
                    let (mut p, mut n) = (null(), 0);
                    let s = exi_writer_end_frame(self.w, &mut p, &mut n);
                    if self.ok(s) {
                        assert!(n > 0);
                        self.bad_frames |= self.in_frame != 1;
                        self.in_frame = 0;
                        self.frames
                            .push(core::slice::from_raw_parts(p, n).to_vec());
                    }
                }
                _ => {
                    if self.open > 0 && inp.byte() != 0 {
                        return true;
                    }
                    self.end_document();
                    return self.reset(xml);
                }
            }
        }
        true
    }
}

/// A callback may return any status; 1 and 2 are not errors of ours.
fn status(s: exi_status) -> exi_status {
    if s > 0 || s == CALLBACK { EXI_E_IO } else { s }
}

const CALLBACK: exi_status = -77;

/// `CEXI_TRACE=1` prints the calls and their statuses when replaying.
fn trace() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("CEXI_TRACE").is_some())
}

unsafe fn show(s: exi_str) -> String {
    if s.len == 0 {
        return String::new();
    }
    let b = unsafe { core::slice::from_raw_parts(s.ptr.cast::<u8>(), s.len) };
    String::from_utf8_lossy(b).into()
}

/// The text of a string the writer accepted: it was UTF-8.
unsafe fn lossless(s: exi_str) -> String {
    if s.len == 0 {
        return String::new();
    }
    let b = unsafe { core::slice::from_raw_parts(s.ptr.cast::<u8>(), s.len) };
    core::str::from_utf8(b).expect("accepted, not UTF-8").into()
}

/// A reader for what a writer with `cfg` writes.
unsafe fn reader(cfg: &exi_writer_config, sequence: u32) -> *mut exi_reader {
    let mut rc = unsafe { core::mem::zeroed::<exi_reader_config>() };
    rc.size = size_of::<exi_reader_config>() as u32;
    rc.format = cfg.format;
    rc.sequence = sequence;
    if cfg.format == EXI_FORMAT_EXI {
        rc.options = cfg.options;
    }
    rc.grammars = cfg.grammars;
    rc.strings = cfg.strings;
    rc.input_buffer_size = 256;
    // The writer takes deeper elements, more attributes and longer
    // integers than a reader does by default.
    let mut l = unsafe { core::mem::zeroed::<exi_limits>() };
    l.size = size_of::<exi_limits>() as u32;
    l.max_depth = 1 << 20;
    l.max_attributes = 1 << 20;
    l.max_integer_octets = 1 << 20;
    rc.limits = &l;
    let r = unsafe { exi_reader_new(&rc) };
    assert!(!r.is_null(), "no reader for what was written");
    r
}

unsafe fn read_all(
    cfg: &exi_writer_config,
    sequence: u32,
    frames: &[&[u8]],
) -> Vec<Ev> {
    let feed = Feed {
        frames,
        framed: sequence == EXI_SEQ_FRAMES,
        piece: usize::MAX,
        in_place: false,
    };
    let mut events = Vec::new();
    unsafe {
        let r = reader(cfg, sequence);
        let s = read(r, &feed, &mut |r| pull(r, &mut events));
        assert_eq!(
            (s, error(r)),
            (EXI_END, EXI_OK),
            "cannot be read back: {events:?}\n{}",
            frames
                .iter()
                .map(|f| f.escape_ascii().to_string() + "\n")
                .collect::<String>()
        );
        exi_reader_free(r);
    }
    events
}

/// Gives the events of a stream to a second writer as the reader
/// returns them.
unsafe fn copy(cfg: &exi_writer_config, stream: &[u8]) -> Vec<u8> {
    let mut cfg = *cfg;
    cfg.write = None;
    cfg.write_user = null_mut();
    unsafe {
        let (r, w) = (reader(&cfg, EXI_SEQ_SINGLE), exi_writer_new(&cfg));
        let feed = Feed {
            frames: &[stream],
            framed: false,
            piece: usize::MAX,
            in_place: true,
        };
        let s = read(r, &feed, &mut |r| {
            let mut e = core::mem::zeroed::<exi_event>();
            loop {
                match exi_reader_next(r, &mut e) {
                    EXI_OK => {}
                    s => return s,
                }
                let s = exi_writer_event(w, &e);
                assert_eq!(s, EXI_OK, "refused {:?}", Ev::of(&e));
            }
        });
        assert_eq!(s, EXI_END);
        let (mut p, mut n) = (null(), 0);
        assert_eq!(exi_writer_take(w, &mut p, &mut n), EXI_OK);
        let out = core::slice::from_raw_parts(p, n).to_vec();
        exi_reader_free(r);
        exi_writer_free(w);
        out
    }
}

fuzz_target!(|data: &[u8]| {
    let mut inp = Input(data);
    let (a, b) = (inp.byte(), inp.byte());
    unsafe {
        let mut cfg = core::mem::zeroed::<exi_writer_config>();
        cfg.size = size_of::<exi_writer_config>() as u32;
        cfg.format = if a & 7 == 7 { EXI_FORMAT_XML } else { EXI_FORMAT_EXI };
        cfg.sequence = u32::from(a >> 3 & 3) % 3;
        cfg.header = u32::from(a >> 5 & 3);
        cfg.flags = u32::from(b & 7) << 3;
        let mut o = options(&mut inp);
        if cfg.sequence == EXI_SEQ_FRAMES {
            o.flags |= EXI_OPT_FRAGMENT;
            o.coding = EXI_CODING_BYTE_ALIGNED;
        }
        cfg.options = &o;
        let l;
        if b & 8 != 0 {
            l = limits(&mut inp);
            cfg.limits = &l;
        }
        if b & 0x10 != 0 {
            cfg.strings = strings(&mut inp);
        }
        let mut out =
            Out { bytes: Vec::new(), fail_at: usize::MAX, status: EXI_E_IO };
        if b & 0x20 != 0 {
            let f = inp.byte();
            if f & 1 != 0 {
                out.fail_at = (f >> 1) as usize * 4;
                out.status = [EXI_E_IO, 1, 2, CALLBACK][(f >> 6) as usize];
            }
            cfg.write = Some(write);
            cfg.write_user = (&raw mut out).cast();
        }
        cfg.grammars = match b >> 6 {
            0 => null_mut(),
            1 => exi_grammar_set_schemaless(),
            2 => complex(),
            _ if inp.byte() == 0 => own_grammars(),
            _ => complex(),
        };
        let valid = exi_options_validate(&o, null_mut()) == EXI_OK;
        let w = exi_writer_new(&cfg);
        if trace() {
            eprintln!(
                "format {} sequence {} flags {:#x} coding {} options {:#x} preserve {:#x} schema {}",
                cfg.format,
                cfg.sequence,
                cfg.flags,
                o.coding,
                o.flags,
                o.preserve,
                b >> 6
            );
        }
        let xml = cfg.format == EXI_FORMAT_XML;
        assert!(valid || xml || w.is_null());
        if !w.is_null() {
            let mut c = Calls {
                w,
                out: cfg.write.map_or(&raw mut out, |_| cfg.write_user.cast()),
                callback: cfg.write.is_some(),
                content: Content::default(),
                frames: Vec::new(),
                in_frame: 0,
                bad_frames: false,
                open: 0,
                dead: false,
                done: Vec::new(),
            };
            while !inp.0.is_empty() && c.call(&mut inp, &cfg) {}
            // Close what is open, unless the schema forbids it.
            while c.open > 0 && c.end_element() {}
            let mut frames = core::mem::take(&mut c.frames);
            if c.bad_frames {
                frames.clear();
            }
            let framed = c.content.clone();
            let ended = c.done.is_empty() || !xml;
            if ended && c.open == 0 && !c.dead {
                c.end_document();
            }
            exi_writer_free(w);
            let done = core::mem::take(&mut c.done);
            drop(c);
            check(&cfg, &done, &frames, &framed);
        }
        exi_grammar_set_release(cfg.grammars);
        exi_strings_free(cfg.strings);
    }
});

/// Grammars only this run uses, freed by the last of their users.
unsafe fn own_grammars() -> *mut exi_grammar_set {
    unsafe {
        let g = load_complex();
        let mut d = [0; EXI_DIGEST_LEN];
        assert_eq!(exi_grammar_set_digest(g, d.as_mut_ptr()), EXI_OK);
        assert_eq!(
            CStr::from_ptr(d.as_ptr()).to_bytes().len(),
            EXI_DIGEST_LEN - 1
        );
        let mut out =
            Out { bytes: Vec::new(), fail_at: usize::MAX, status: EXI_E_IO };
        let s = exi_grammar_set_to_exig(g, Some(write), (&raw mut out).cast());
        assert_eq!(s, EXI_OK);
        assert!(out.bytes == COMPLEX);
        let (mut u, mut l) = (0, 0);
        for &(uri, local) in ELEMENTS {
            exi_grammar_set_name_id(
                g,
                c_str(uri.as_bytes()),
                c_str(local.as_bytes()),
                &mut u,
                &mut l,
            );
        }
        g
    }
}

/// Sorts attributes, and declarations by prefix if `ns`.
fn sort_tags(events: &mut [Ev], ns: bool) {
    let in_tag = |e: &Ev| [EXI_EV_AT, EXI_EV_NS].contains(&e.kind);
    for tag in events.chunk_by_mut(|a, b| in_tag(a) && in_tag(b)) {
        tag.sort_by(|a, b| {
            (a.kind, &a.uri, &a.local).cmp(&(b.kind, &b.uri, &b.local))
        });
        if ns {
            let n = tag.partition_point(|e| e.kind == EXI_EV_AT);
            tag[n..].sort_by(|a, b| a.more[0].cmp(&b.more[0]));
        }
    }
}

/// The writer marks the NS event that declares its element's prefix. An
/// element started without a prefix can get one from the string tables
/// when read, so only a copy of it has the mark. `all` marks go where
/// the prefixes are not compared.
fn unmark_prefix(events: &mut [Ev], all: bool) {
    let mut name = (String::new(), String::new());
    for e in events {
        if e.kind == EXI_EV_SE {
            name = (e.prefix.clone(), e.uri.clone());
        } else if e.kind == EXI_EV_NS
            && (all || (&e.more[0], &e.more[1]) == (&name.0, &name.1))
        {
            e.more[2].clear();
        }
    }
}

fn join_text(events: &mut Vec<Ev>) {
    events.dedup_by(|b, a| {
        let text = |e: &Ev| (e.kind, e.vt) == (EXI_EV_CH, EXI_V_STRING);
        let join = text(a) && text(b);
        if join {
            a.text.push_str(&b.text);
        }
        join
    });
}

/// Only characters XML 1.0 can hold.
fn xml_text(s: &str) -> bool {
    !s.contains(|c: char| {
        (c < ' ' && !"\t\r\n".contains(c))
            || c == '\u{fffe}'
            || c == '\u{ffff}'
    })
}

/// White space, or a list without items: what empty text becomes where
/// the schema has a list.
fn blank(e: &Ev) -> bool {
    e.kind == EXI_EV_CH
        && match e.vt {
            EXI_V_STRING => e.text.bytes().all(|b| b" \t\r\n".contains(&b)),
            EXI_V_LIST => e.more.is_empty() && e.text == "list 0 []",
            _ => false,
        }
}

unsafe fn check(
    cfg: &exi_writer_config,
    done: &[(Vec<u8>, Content)],
    frames: &[Vec<u8>],
    framed: &Content,
) {
    let xml = cfg.format == EXI_FORMAT_XML;
    let o = unsafe { &*cfg.options };
    let schema = !xml
        && !cfg.grammars.is_null()
        && cfg.grammars != exi_grammar_set_schemaless();
    let canonical = !xml && cfg.flags & EXI_WR_CANONICAL != 0;
    let mut joined = Vec::new();
    let mut every = Vec::new();
    unsafe {
        for (bytes, content) in done {
            // XML text with any number of elements is not a document.
            // The XML writer also ends one without an element.
            let one =
                o.flags & EXI_OPT_FRAGMENT == 0 && !content.items.is_empty();
            if xml && (!one || content.loose) {
                continue;
            }
            let events = read_all(cfg, EXI_SEQ_SINGLE, &[bytes]);
            // The schema and canonical EXI change text.
            let text = !schema && !canonical && !content.typed;
            let (want, got) =
                (content.essence(text), Content::read(&events).essence(text));
            assert!(want == got, "{want:?}\nread back as\n{got:?}");
            if !xml {
                let again = copy(cfg, bytes);
                let mut copied = read_all(cfg, EXI_SEQ_SINGLE, &[&again]);
                let mut first = events.clone();
                if canonical && content.refused {
                    join_text(&mut first);
                    join_text(&mut copied);
                }
                if schema || canonical {
                    // White space is dropped where the schema has no
                    // text, and by canonical EXI; a typed value may
                    // have put it there.
                    first.retain(|e| !blank(e));
                    copied.retain(|e| !blank(e));
                }
                // An xsi:type after a flush is written as text, and a
                // copy of it as a QName.
                for e in first.iter_mut().chain(&mut copied) {
                    if e.kind == EXI_EV_AT && e.uri == XSI {
                        (e.vt, e.text) = (0, String::new());
                    }
                }
                // A typed value its type cannot hold is written as
                // text: a list with a blank item, say. The type can
                // take that text when it is copied.
                if schema && content.typed {
                    for (a, b) in first.iter_mut().zip(&copied) {
                        if a.vt <= EXI_V_STRING && b.vt > EXI_V_STRING {
                            (a.vt, a.text) = (b.vt, b.text.clone());
                        }
                    }
                }
                for events in [&mut first, &mut copied] {
                    if content.split {
                        events.iter_mut().for_each(|e| e.prefix.clear());
                    }
                    unmark_prefix(events, content.split);
                    sort_tags(events, canonical && content.split);
                }
                let same = if schema && content.split {
                    Content::read(&first).essence(false)
                        == Content::read(&copied).essence(false)
                } else {
                    first == copied
                };
                assert!(
                    content.loose || same,
                    "{first:?}\ncopied as\n{copied:?}"
                );
                joined.extend_from_slice(bytes);
                every.extend(events);
            }
        }
        if !xml && cfg.sequence == EXI_SEQ_STREAMS && !done.is_empty() {
            let events = read_all(cfg, EXI_SEQ_STREAMS, &[&joined]);
            assert!(events == every, "streams back to back");
        }
        if !frames.is_empty() {
            let f: Vec<&[u8]> = frames.iter().map(|f| &f[..]).collect();
            let events = read_all(cfg, EXI_SEQ_FRAMES, &f);
            let got = Content::read(&events).essence(false);
            let want = framed.essence(false);
            assert!(want.starts_with(&got), "{want:?}\nframes {got:?}");
        }
    }
}
