//! EXI 2 streams through the C API. Any stream gives the same events
//! and end in any pieces. Writer calls in any order, with good and bad
//! arguments: each document that is finished reads back with what was
//! accepted, also after others were refused or taken back.
#![no_main]

#[path = "support/c_api.rs"]
#[allow(dead_code)]
mod c_api;

use c_api::*;
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use exi::capi::{exi2::*, *};
use libfuzzer_sys::fuzz_target;
use std::sync::OnceLock;

const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
const XMLNS: &str = "http://www.w3.org/2000/xmlns/";
const STATES: &str = "http://jabber.org/protocol/chatstates";
const NAMES: &[(&str, &str)] = &[
    ("jabber:client", "message"),
    ("jabber:client", "body"),
    ("urn:xmpp:receipts", "request"),
    ("urn:xmpp:receipts", "received"),
    (STATES, "active"),
    ("urn:s", "reading"),
    ("urn:s", "temp"),
    ("", "a"),
    ("urn:other", "b"),
    ("", "id"),
    ("", "unit"),
];
const TEXTS: &[&str] = &["", "m1", " ", "C", "21", "é😀", "\u{8}", "a&b"];

/// The four grammars, loaded once.
fn grammars() -> [*const exi2_grammar; 4] {
    static FILES: OnceLock<[usize; 4]> = OnceLock::new();
    let files = FILES.get_or_init(|| {
        [
            &include_bytes!("../../fixtures/exi2-stream/client.exig")[..],
            include_bytes!("../../fixtures/exi2-stream/receipts.exig"),
            include_bytes!("../../fixtures/exi2-stream/states.exig"),
            include_bytes!("../../fixtures/exi2-stream/reading.exig"),
        ]
        .map(|f| {
            let mut g = null_mut();
            let s = unsafe { exi2_grammar_new(f.as_ptr(), f.len(), &mut g) };
            assert_eq!(s, EXI_OK);
            g as usize
        })
    });
    files.map(|g| g as *const exi2_grammar)
}

/// What a reader says of a document, and its events.
#[derive(Clone, PartialEq, Debug)]
struct Doc {
    grammar: u32,
    xml_1_1: u32,
    events: Vec<Ev>,
}

unsafe fn read_all(
    stream: &[u8],
    piece: usize,
    in_place: bool,
    skip: bool,
    limits: *const exi_limits,
) -> (Vec<Doc>, exi_status) {
    let known = grammars();
    let mut docs: Vec<Doc> = Vec::new();
    unsafe {
        let mut c = core::mem::zeroed::<exi2_reader_config>();
        c.size = size_of::<exi2_reader_config>() as u32;
        c.flags = if skip { EXI2_RD_SKIP_MISSING } else { 0 };
        c.limits = limits;
        c.grammars = known.as_ptr();
        // The last one is only known when nothing is skipped.
        c.grammar_count = 4 - usize::from(skip);
        c.max_grammar_bytes = 8192;
        let r = exi2_reader_new(&c);
        assert!(!r.is_null());
        let feed = Feed { frames: &[stream], framed: false, piece, in_place };
        let s = read(r, &feed, &mut |r| {
            let mut e = core::mem::zeroed::<exi_event>();
            loop {
                match exi_reader_next(r, &mut e) {
                    EXI_OK => {}
                    s => return s,
                }
                if e.r#type == EXI_EV_SD {
                    let (mut grammar, mut xml_1_1) = (0, 0);
                    let s =
                        exi2_reader_document(r, &mut grammar, &mut xml_1_1);
                    assert_eq!(s, EXI_OK);
                    assert!(!exi_reader_options(r).is_null());
                    docs.push(Doc { grammar, xml_1_1, events: Vec::new() });
                }
                docs.last_mut().unwrap().events.push(Ev::of(&e));
            }
        });
        if s != EXI_END {
            assert_eq!(error(r), s);
            assert_eq!(
                exi_reader_next(r, &mut core::mem::zeroed()),
                EXI_E_STATE
            );
        }
        assert!(s != EXI_E_INTERNAL && s != EXI_NEED_INPUT);
        exi_reader_free(r);
        (docs, s)
    }
}

/// Elements, attributes and text, whatever a grammar makes of them.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Item {
    Start(String, String),
    Attribute(String, String, String),
    Text(String),
    End,
}

#[derive(Clone, Default, Debug)]
struct Content {
    items: Vec<Item>,
    /// An attribute twice, a declaration or `xsi:` as an attribute:
    /// what is read then differs.
    loose: bool,
}

impl Content {
    fn attribute(&mut self, uri: &str, local: &str, text: &str) {
        self.loose |= uri == XSI
            || uri == XMLNS
            || local == "xmlns"
            || self
                .items
                .iter()
                .rev()
                .map_while(|i| match i {
                    Item::Attribute(u, l, _) => Some((u, l)),
                    _ => None,
                })
                .any(|(u, l)| (u.as_str(), l.as_str()) == (uri, local));
        self.items.push(Item::Attribute(
            uri.into(),
            local.into(),
            text.into(),
        ));
    }
    fn text(&mut self, t: &str) {
        match self.items.last_mut() {
            Some(Item::Text(s)) => s.push_str(t),
            _ if t.is_empty() => {}
            _ => self.items.push(Item::Text(t.into())),
        }
    }
    fn depth(&self) -> usize {
        self.items.iter().fold(0, |n, i| match i {
            Item::Start(..) => n + 1,
            Item::End => n - 1,
            _ => n,
        })
    }
    fn read(events: &[Ev]) -> Content {
        let mut c = Content::default();
        for e in events {
            match e.kind {
                EXI_EV_SE => {
                    c.items.push(Item::Start(e.uri.clone(), e.local.clone()))
                }
                EXI_EV_EE => c.items.push(Item::End),
                EXI_EV_AT => c.attribute(&e.uri, &e.local, &e.text),
                EXI_EV_CH => c.text(&e.text),
                _ => {}
            }
        }
        c
    }
    /// The items, attributes sorted. Without `text`, only the names: a
    /// grammar can drop white space and give values another form.
    fn essence(mut self, text: bool) -> Vec<Item> {
        if !text {
            self.items.retain(|i| !matches!(i, Item::Text(_)));
            for i in &mut self.items {
                if let Item::Attribute(_, _, t) = i {
                    t.clear();
                }
            }
        }
        for run in self.items.chunk_by_mut(|a, b| {
            matches!((a, b), (Item::Attribute(..), Item::Attribute(..)))
        }) {
            run.sort();
        }
        self.items
    }
}

/// A document the writer has open or has finished.
struct Written {
    grammar: u32,
    xml_1_1: u32,
    content: Content,
    /// Without a grammar, text is read as it was written.
    exact: bool,
    streamed: bool,
    /// After an error only taking it back works.
    failed: bool,
}

/// The `write` callback's output, which fails once it is `full`.
struct Out {
    bytes: Vec<u8>,
    full: usize,
}

extern "C" fn write(
    user: *mut c_void,
    data: *const u8,
    len: usize,
) -> exi_status {
    let o = unsafe { &mut *user.cast::<Out>() };
    if o.bytes.len() + len > o.full {
        return EXI_E_ABORTED;
    }
    o.bytes
        .extend_from_slice(unsafe { core::slice::from_raw_parts(data, len) });
    EXI_OK
}

/// The strings of one call, gone right after it.
#[derive(Default)]
struct Keep(Vec<Box<[u8]>>);

impl Keep {
    fn str(&mut self, s: &[u8]) -> exi_str {
        self.0.push(s.into());
        c_str(self.0.last().unwrap())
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
    fn name(&mut self, inp: &mut Input) -> (exi_str, exi_str) {
        let b = inp.byte();
        if b < 0xf0 {
            let (u, l) = NAMES[b as usize % NAMES.len()];
            return (self.str(u.as_bytes()), self.str(l.as_bytes()));
        }
        (self.text(inp), self.text(inp))
    }
}

/// The text of a string that was accepted, so it is UTF-8.
fn owned(s: exi_str) -> String {
    let b = unsafe { core::slice::from_raw_parts(s.ptr.cast::<u8>(), s.len) };
    core::str::from_utf8(b).expect("accepted, not UTF-8").into()
}

struct Calls {
    w: *mut exi_writer,
    out: *mut Out,
    /// The callback writes to `out`, or `exi_writer_take` does.
    callback: bool,
    grammars: u32,
    open: Option<Written>,
    done: Vec<Written>,
    /// The stream cannot go on.
    broken: bool,
}

impl Calls {
    /// Whether a call was accepted; checks what must follow an error.
    unsafe fn ok(&mut self, call: &str, s: exi_status) -> bool {
        if trace() {
            eprintln!("{call} {s}");
        }
        assert_ne!(s, EXI_E_INTERNAL, "{call}");
        if s != EXI_OK {
            let full = self.callback && s == EXI_E_ABORTED;
            assert!(!self.broken || s < 0);
            self.broken |= full;
            return false;
        }
        assert!(!self.broken, "{call} after the stream broke off");
        true
    }

    /// As `ok`, for a call that adds to the document.
    unsafe fn event(&mut self, call: &str, s: exi_status) -> bool {
        let ok = unsafe { self.ok(call, s) };
        match &mut self.open {
            None => assert!(!ok, "{call} without a document"),
            Some(d) => {
                assert!(!(ok && d.failed), "{call} after an error");
                d.failed |= !ok && s != EXI_E_ARG && s != EXI_E_UNENCODABLE;
            }
        }
        ok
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
            let b = core::slice::from_raw_parts(p, n);
            (*self.out).bytes.extend_from_slice(b);
        }
    }

    unsafe fn grammar(&mut self, inp: &mut Input) {
        let b = inp.byte();
        let g = match b & 7 {
            7 => null(),
            n => grammars()[(n & 3) as usize],
        };
        let flags = if b >= 0xf0 { 2 } else { u32::from(b >> 3 & 1) };
        let mut number = 0;
        unsafe {
            let s = exi2_writer_grammar(self.w, g, flags, &mut number);
            if self.ok("grammar", s) {
                assert!(self.open.is_none() && !g.is_null() && flags < 2);
                self.grammars += 1;
                assert_eq!(number, self.grammars);
            }
        }
    }

    unsafe fn start_document(&mut self, inp: &mut Input) {
        let b = inp.byte();
        let mut keep = Keep::default();
        let mut o = options(inp);
        // Some are refused: a schemaId, or a grammar not in the stream.
        let numbers = if b < 0xe0 {
            o.schema_id_kind = 0;
            self.grammars + 1
        } else {
            self.grammars + 2
        };
        let mut c = unsafe { core::mem::zeroed::<exi2_document_config>() };
        c.size = size_of::<exi2_document_config>() as u32;
        c.flags = u32::from(b & 3);
        c.grammar = u32::from(inp.byte()) % numbers;
        if b & 4 != 0 {
            c.options = &o;
        }
        let embed: Vec<exi2_embed> = (0..b >> 3 & 3)
            .map(|_| {
                let (uri, local) = keep.name(inp);
                let grammar = u32::from(inp.byte()) % numbers;
                exi2_embed { uri, local, grammar, _pad: 0 }
            })
            .collect();
        c.embed = embed.as_ptr();
        c.embed_count = embed.len();
        let cfg = if b >= 0xf0 { null() } else { &raw const c };
        unsafe {
            let s = exi2_writer_start_document(self.w, cfg);
            if !self.ok("document", s) {
                return;
            }
        }
        assert!(self.open.is_none(), "a document inside another");
        if cfg.is_null() {
            c = unsafe { core::mem::zeroed() };
        }
        self.open = Some(Written {
            grammar: c.grammar,
            xml_1_1: c.flags & EXI2_DOC_XML_1_1,
            content: Content::default(),
            exact: c.grammar == 0 && c.embed_count == 0,
            streamed: c.flags & EXI2_DOC_STREAMED != 0,
            failed: false,
        });
    }

    unsafe fn cancel(&mut self) {
        unsafe {
            let s = exi2_writer_cancel_document(self.w);
            let ok = self.ok("cancel", s);
            let open = self.open.take();
            assert_eq!(
                ok,
                !self.broken && open.as_ref().is_some_and(|d| !d.streamed)
            );
            self.broken |= open.is_some_and(|d| d.streamed);
        }
    }

    unsafe fn end_element(&mut self) -> bool {
        unsafe {
            let s = exi_writer_end_element(self.w);
            let ok = self.event("end", s);
            if ok {
                let c = &mut self.open.as_mut().unwrap().content;
                c.items.push(Item::End);
            }
            ok
        }
    }

    unsafe fn end_document(&mut self) {
        unsafe {
            let s = exi_writer_end_document(self.w);
            if self.event("end document", s) {
                self.done.extend(self.open.take());
            }
        }
    }

    /// Closes the open elements, then the document. Takes it back if
    /// that is refused.
    unsafe fn finish(&mut self) {
        unsafe {
            while self.open.as_ref().is_some_and(|d| d.content.depth() > 0)
                && self.end_element()
            {}
            self.end_document();
            if self.open.is_some() {
                self.cancel();
            }
        }
    }

    unsafe fn call(&mut self, inp: &mut Input) {
        let mut keep = Keep::default();
        let w = self.w;
        // From 0xe0 on, calls that may come at the wrong time.
        let b = inp.byte();
        unsafe {
            if b < 0xe0 && matches!(b % 16, 3..=13) && self.open.is_none() {
                self.start_document(inp);
            }
            if b < 0xe0 && b % 16 < 3 && self.open.is_some() {
                self.finish();
            }
            match b % 16 {
                0 => self.grammar(inp),
                1 | 2 => self.start_document(inp),
                3..=5 => {
                    let (u, l) = keep.name(inp);
                    let s = exi_writer_start_element(w, u, l);
                    if self.event("start", s) {
                        let item = Item::Start(owned(u), owned(l));
                        self.open.as_mut().unwrap().content.items.push(item);
                    }
                }
                6 | 7 => {
                    let (u, l) = keep.name(inp);
                    let t = keep.text(inp);
                    let s = exi_writer_attribute(w, u, l, t);
                    if self.event("attribute", s) {
                        let c = &mut self.open.as_mut().unwrap().content;
                        c.attribute(&owned(u), &owned(l), &owned(t));
                    }
                }
                8 | 9 => {
                    let t = keep.text(inp);
                    let s = exi_writer_text(w, t);
                    if self.event("text", s) {
                        self.open.as_mut().unwrap().content.text(&owned(t));
                    }
                }
                10 | 11 => _ = self.end_element(),
                12 if b < 0xe0 => self.finish(),
                12 => self.end_document(),
                13 => self.cancel(),
                14 => {
                    let s = exi2_writer_padding(w);
                    let ok = self.ok("padding", s);
                    assert!(!(ok && self.open.is_some()));
                }
                _ => {
                    self.take();
                    assert_eq!(exi_writer_reset(w), EXI_E_STATE);
                }
            }
        }
    }
}

fn trace() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("CEXI2_TRACE").is_some())
}

unsafe fn write_calls(inp: &mut Input) {
    let b = inp.byte();
    let callback = b & 1 != 0;
    let full =
        if b & 6 == 6 { usize::from(inp.byte()) * 4 } else { usize::MAX };
    let mut out = Out { bytes: Vec::new(), full };
    let out = &raw mut out;
    let small = limits(inp);
    unsafe {
        let mut c = core::mem::zeroed::<exi2_writer_config>();
        c.size = size_of::<exi2_writer_config>() as u32;
        if callback {
            c.write = Some(write);
            c.write_user = out.cast();
        }
        if b & 0x18 == 0x18 {
            c.limits = &small;
        }
        let w = exi2_writer_new(&c);
        if w.is_null() {
            assert!(callback && full == 0);
            return;
        }
        let mut calls = Calls {
            w,
            out,
            callback,
            grammars: 0,
            open: None,
            done: Vec::new(),
            broken: false,
        };
        while !inp.0.is_empty() && calls.grammars < 8 && !calls.broken {
            calls.call(inp);
        }
        if calls.open.is_some() {
            calls.finish();
        }
        calls.take();
        exi_writer_free(w);

        // The writer has no limit on integers.
        let mut l = core::mem::zeroed::<exi_limits>();
        exi_limits_init(&mut l);
        l.max_integer_octets = 1 << 20;
        let stream = &(*out).bytes;
        let (docs, end) = read_all(stream, usize::MAX, false, false, &l);
        if !calls.broken {
            assert_eq!(end, EXI_END);
            assert_eq!(docs.len(), calls.done.len());
        }
        assert!(docs.len() >= calls.done.len());
        for (got, want) in docs.iter().zip(calls.done) {
            assert_eq!(got.grammar, want.grammar);
            assert_eq!(got.xml_1_1, want.xml_1_1);
            assert_eq!(got.events.last().map(|e| e.kind), Some(EXI_EV_ED));
            if !want.content.loose {
                assert_eq!(
                    Content::read(&got.events).essence(want.exact),
                    want.content.essence(want.exact)
                );
            }
        }
        let piece = (stream.len() / 64).max(usize::from(b >> 5) + 1);
        let pieces = read_all(stream, piece, callback, false, &l);
        assert!(pieces == (docs, end), "other events in pieces");
    }
}

unsafe fn read_any(inp: &mut Input) {
    let b = inp.byte();
    let skip = b & 1 != 0;
    let small = limits(inp);
    let l = if b & 6 == 6 { &raw const small } else { null() };
    let stream = inp.0;
    let piece = (stream.len() / 64).max(usize::from(b >> 3) + 1);
    unsafe {
        let whole = read_all(stream, usize::MAX, false, skip, l);
        let pieces = read_all(stream, piece, b & 4 != 0, skip, l);
        assert!(whole.0 == pieces.0, "other events in pieces");
        // Which fault comes first can depend on the pieces.
        assert_eq!(whole.1 == EXI_END, pieces.1 == EXI_END);
    }
}

fuzz_target!(|data: &[u8]| {
    let mut inp = Input(data);
    unsafe {
        match inp.byte() & 1 {
            0 => write_calls(&mut inp),
            _ => read_any(&mut inp),
        }
    }
});
