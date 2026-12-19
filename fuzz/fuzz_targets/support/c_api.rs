//! What the C API targets share: choices taken from the input, the
//! configs made from them, and events copied out of a reader as a C
//! program would copy them.

use core::ffi::{c_char, c_void};
use core::ptr::{null, null_mut};
use exi::capi::*;
use std::sync::OnceLock;

/// Choices from the input; zeros once it has ended.
pub struct Input<'a>(pub &'a [u8]);

impl<'a> Input<'a> {
    pub fn byte(&mut self) -> u8 {
        let Some((&b, rest)) = self.0.split_first() else { return 0 };
        self.0 = rest;
        b
    }
    pub fn bytes(&mut self, n: usize) -> &'a [u8] {
        let (s, rest) = self.0.split_at(n.min(self.0.len()));
        self.0 = rest;
        s
    }
}

pub fn c_str(s: &[u8]) -> exi_str {
    exi_str { ptr: s.as_ptr().cast(), len: s.len() }
}

pub const COMPLEX: &[u8] =
    include_bytes!("../../../fixtures/input/complex.exig");

/// The grammars of `fixtures/input/complex.xsd`, with a reference for
/// the caller.
pub unsafe fn load_complex() -> *mut exi_grammar_set {
    let mut g = null_mut();
    let s = unsafe {
        exi_grammar_set_from_exig(COMPLEX.as_ptr(), COMPLEX.len(), &mut g)
    };
    assert_eq!(s, EXI_OK);
    g
}

/// The same, loaded once: most inputs use these.
pub unsafe fn complex() -> *mut exi_grammar_set {
    static SET: OnceLock<usize> = OnceLock::new();
    let g = *SET.get_or_init(|| unsafe { load_complex() } as usize);
    unsafe { exi_grammar_set_retain(g as *mut exi_grammar_set) }
}

pub fn options(inp: &mut Input) -> exi_options {
    let mut o = unsafe { core::mem::zeroed::<exi_options>() };
    unsafe { exi_options_init(&mut o) };
    let a = inp.byte();
    o.coding = u32::from(a & 3);
    // Strict with anything preserved is refused, so it is one choice.
    match a >> 2 & 3 {
        0 => o.flags |= EXI_OPT_STRICT,
        1 => {}
        _ => o.preserve = u32::from(inp.byte() & 0x1f),
    }
    if a & 0x10 != 0 {
        o.flags |= EXI_OPT_FRAGMENT;
    }
    if a & 0xe0 == 0xe0 {
        o.flags |= EXI_OPT_SELF_CONTAINED;
    }
    let b = inp.byte();
    o.block_size = [0, 0, 1, 2, 5, 101, 1000, u64::MAX][(b & 7) as usize];
    let some = [EXI_ABSENT, EXI_ABSENT, 0, 1, 3, 20, 1000, 1 << 40];
    o.value_max_length = some[(b >> 3 & 7) as usize];
    if b & 0x40 != 0 {
        o.value_partition_capacity = some[(inp.byte() & 7) as usize];
    }
    if b & 0x80 != 0 {
        o.schema_id_kind = u32::from(inp.byte() % 5);
        o.schema_id = c_str("\u{10451}".as_bytes());
    }
    o
}

/// Small limits, so that inputs reach them.
pub fn limits(inp: &mut Input) -> exi_limits {
    let mut l = unsafe { core::mem::zeroed::<exi_limits>() };
    l.size = size_of::<exi_limits>() as u32;
    l.max_depth = u32::from(inp.byte() & 15);
    l.max_attributes = u32::from(inp.byte() & 7);
    l.max_names = u32::from(inp.byte());
    l.max_value_chars = u64::from(inp.byte());
    l.max_string_table_bytes = u64::from(inp.byte()) * 16;
    l.max_learned_productions = u64::from(inp.byte() & 63);
    l.max_expanded_bytes = u64::from(inp.byte()) * 64;
    l
}

pub unsafe fn strings(inp: &mut Input) -> *mut exi_strings {
    let mut c = unsafe { core::mem::zeroed::<exi_strings_config>() };
    c.size = size_of::<exi_strings_config>() as u32;
    let b = inp.byte();
    c.hash_bits = [0, 16, 32, 32][(b & 3) as usize];
    c.chunk_bytes = [0, 0, 64, 4096][(b >> 2 & 3) as usize];
    unsafe { exi_strings_new(&c) }
}

/// An event copied out of a reader. Every string is read to its end
/// and has its NUL, so a stale pointer is found.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Ev {
    pub kind: u32,
    pub uri: String,
    pub local: String,
    pub prefix: String,
    /// `EXI_V_*`, and the value: the text of a string, else every
    /// field.
    pub vt: u32,
    pub text: String,
    /// A DOCTYPE's ids, or a namespace declaration.
    pub more: Vec<String>,
}

pub unsafe fn string(s: exi_str) -> String {
    if s.ptr.is_null() {
        assert_eq!(s.len, 0, "a length without a string");
        return String::new();
    }
    let b =
        unsafe { core::slice::from_raw_parts(s.ptr.cast::<u8>(), s.len + 1) };
    assert_eq!(b[s.len], 0, "a string without its NUL");
    core::str::from_utf8(&b[..s.len]).expect("not UTF-8").into()
}

impl Ev {
    pub fn new(kind: u32) -> Ev {
        Ev { kind, ..Ev::default() }
    }
    pub unsafe fn name(mut self, n: &exi_name) -> Ev {
        unsafe {
            self.uri = string(n.uri);
            self.local = string(n.local);
            self.prefix = string(n.prefix);
        }
        self
    }
    pub unsafe fn value(mut self, v: &exi_value) -> Ev {
        self.vt = v.r#type;
        self.text = if v.r#type == EXI_V_STRING {
            unsafe { string(v.text) }
        } else {
            unsafe { typed(v) }
        };
        self
    }
    pub unsafe fn text(mut self, s: exi_str) -> Ev {
        self.vt = EXI_V_STRING;
        self.text = unsafe { string(s) };
        self
    }
    pub unsafe fn local(mut self, s: exi_str) -> Ev {
        self.local = unsafe { string(s) };
        self
    }
    pub unsafe fn ns(mut self, d: *const exi_nsdecl) -> Ev {
        let d = unsafe { &*d };
        let (p, u) = unsafe { (string(d.prefix), string(d.uri)) };
        self.more = vec![p, u, d.local_element_ns.to_string()];
        self
    }
    pub unsafe fn ids(mut self, public: exi_str, system: exi_str) -> Ev {
        self.more = unsafe { vec![string(public), string(system)] };
        self
    }

    pub unsafe fn of(e: &exi_event) -> Ev {
        let ev = Ev::new(e.r#type);
        unsafe {
            match e.r#type {
                EXI_EV_SE | EXI_EV_EE => ev.name(&e.name),
                EXI_EV_AT => ev.name(&e.name).value(&e.value),
                EXI_EV_CH => ev.value(&e.value),
                EXI_EV_NS => {
                    assert_eq!(e.ns_count, 1);
                    ev.ns(e.ns)
                }
                EXI_EV_CM => ev.text(e.value.text),
                EXI_EV_PI => ev.local(e.name.local).text(e.value.text),
                EXI_EV_DT => ev
                    .local(e.name.local)
                    .text(e.value.text)
                    .ids(e.pubid, e.sysid),
                EXI_EV_ER => ev.local(e.name.local),
                EXI_EV_SD | EXI_EV_ED | EXI_EV_SC => ev,
                t => panic!("event type {t}"),
            }
        }
    }
}

unsafe fn typed(v: &exi_value) -> String {
    let f = v.flags;
    unsafe {
        match v.r#type {
            EXI_V_STRING => format!("str {f} {:?}", string(v.text)),
            EXI_V_INT | EXI_V_DECIMAL if f & EXI_VF_TEXT_ONLY != 0 => {
                format!("big {f} {}", string(v.text))
            }
            EXI_V_BOOL => format!("bool {f} {}", v.u.boolean),
            EXI_V_INT => format!("int {f} {}", v.u.integer),
            EXI_V_DECIMAL => {
                let d = v.u.dec;
                format!(
                    "dec {f} {} {} {} {}",
                    d.negative, d.integral, d.fraction, d.fraction_digits
                )
            }
            EXI_V_FLOAT => {
                format!("float {f} {} {}", v.u.flt.mantissa, v.u.flt.exponent)
            }
            EXI_V_BINARY => {
                let b = v.u.binary;
                let b: &[u8] = if b.len == 0 {
                    &[]
                } else {
                    core::slice::from_raw_parts(b.ptr, b.len)
                };
                format!("bin {f} {b:?}")
            }
            EXI_V_DATETIME => {
                let d = v.u.datetime;
                format!(
                    "time {f} {} {}-{}-{} {}:{}:{} {} {} {} {} {}",
                    d.kind,
                    d.year,
                    d.month,
                    d.day,
                    d.hour,
                    d.minute,
                    d.second,
                    d.has_frac,
                    d.frac,
                    d.frac_digits,
                    d.has_tz,
                    d.tz_minutes
                )
            }
            EXI_V_QNAME => {
                let n = v.u.qname;
                format!("qname {f} {{{}}}{}", string(n.uri), string(n.local))
            }
            EXI_V_LIST => {
                let l = v.u.list;
                let items: &[exi_value] = if l.count == 0 {
                    &[]
                } else {
                    core::slice::from_raw_parts(l.items, l.count)
                };
                let items: Vec<_> = items.iter().map(|v| typed(v)).collect();
                format!("list {f} {items:?}")
            }
            EXI_V_ENUM => {
                format!("enum {f} {} {}", v.u.enum_ordinal, string(v.text))
            }
            t => panic!("value type {t}"),
        }
    }
}

/// How a stream is given to a reader.
pub struct Feed<'a> {
    /// One piece of input, or the frames of `EXI_SEQ_FRAMES`.
    pub frames: &'a [&'a [u8]],
    pub framed: bool,
    pub piece: usize,
    /// Through `exi_reader_buffer` and `exi_reader_commit`.
    pub in_place: bool,
}

/// Feeds `r`, calling `drain` after each piece, until that returns
/// something other than `EXI_NEED_INPUT` or the input has ended.
pub unsafe fn read(
    r: *mut exi_reader,
    feed: &Feed,
    drain: &mut dyn FnMut(*mut exi_reader) -> exi_status,
) -> exi_status {
    for (i, frame) in feed.frames.iter().enumerate() {
        let mut rest = *frame;
        loop {
            let piece = &rest[..rest.len().min(feed.piece)];
            let mut flags = 0;
            if piece.len() == rest.len() {
                if feed.framed {
                    flags |= EXI_FEED_END_FRAME;
                }
                if i + 1 == feed.frames.len() {
                    flags |= EXI_FEED_FINAL;
                }
            }
            let n = unsafe { give(r, piece, flags, feed.in_place) };
            let s = drain(r);
            if s != EXI_NEED_INPUT {
                return s;
            }
            if n == rest.len() {
                break;
            }
            assert!(n > 0, "the reader needs input and takes none");
            rest = &rest[n..];
        }
    }
    EXI_NEED_INPUT
}

unsafe fn give(
    r: *mut exi_reader,
    piece: &[u8],
    flags: u32,
    in_place: bool,
) -> usize {
    let mut n = 0;
    unsafe {
        if in_place {
            let to = exi_reader_buffer(r, &mut n);
            assert_eq!(exi_reader_commit(r, n + 1), EXI_E_ARG);
            n = n.min(piece.len());
            core::ptr::copy_nonoverlapping(piece.as_ptr(), to, n);
            assert_eq!(exi_reader_commit(r, n), EXI_OK);
            if n == piece.len() {
                let s = exi_reader_feed(r, null(), 0, flags, null_mut());
                assert_eq!(s, EXI_OK);
            }
        } else {
            // A copy that is gone before the events are read.
            let copy = piece.to_vec();
            let p = copy.as_ptr().cast::<c_void>();
            let s = exi_reader_feed(r, p, copy.len(), flags, &mut n);
            assert_eq!(s, EXI_OK);
        }
    }
    n
}

/// The events `exi_reader_next` gives until it returns something else.
pub unsafe fn pull(r: *mut exi_reader, out: &mut Vec<Ev>) -> exi_status {
    let mut e = unsafe { core::mem::zeroed::<exi_event>() };
    loop {
        match unsafe { exi_reader_next(r, &mut e) } {
            EXI_OK => out.push(unsafe { Ev::of(&e) }),
            s => return s,
        }
    }
}

/// The status `exi_reader_error` gives, its message read to the end.
pub unsafe fn error(r: *mut exi_reader) -> exi_status {
    let mut msg: *const c_char = null();
    let (mut byte, mut event) = (0, 0);
    let s = unsafe { exi_reader_error(r, &mut msg, &mut byte, &mut event) };
    if s != EXI_OK {
        unsafe { core::ffi::CStr::from_ptr(msg) }.to_str().unwrap();
    }
    s
}
