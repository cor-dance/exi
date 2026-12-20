//! The C reader, EXI streams and XML text: `exi_reader_next` and the
//! handlers of `exi_reader_run` give the same events and the same end,
//! also after a reset. A handler that stops the run stops it there, and
//! `exi_reader_skip_element` leaves out the rest of the element and
//! nothing else.
#![no_main]

#[path = "support/c_api.rs"]
mod c_api;

use c_api::*;
use core::ffi::{c_int, c_void};
use core::ptr::{null, null_mut};
use exi::capi::*;
use libfuzzer_sys::fuzz_target;

/// What the handlers have seen, and how many events to accept.
struct Seen {
    events: Vec<Ev>,
    stop: usize,
}

unsafe fn see(user: *mut c_void, e: Ev) -> c_int {
    let s = unsafe { &mut *user.cast::<Seen>() };
    s.events.push(e);
    (s.events.len() > s.stop) as c_int
}

extern "C" fn sd(u: *mut c_void) -> c_int {
    unsafe { see(u, Ev::new(EXI_EV_SD)) }
}
extern "C" fn ed(u: *mut c_void) -> c_int {
    unsafe { see(u, Ev::new(EXI_EV_ED)) }
}
extern "C" fn se(u: *mut c_void, n: *const exi_name) -> c_int {
    unsafe { see(u, Ev::new(EXI_EV_SE).name(&*n)) }
}
extern "C" fn ee(u: *mut c_void, n: *const exi_name) -> c_int {
    unsafe { see(u, Ev::new(EXI_EV_EE).name(&*n)) }
}
extern "C" fn at(
    u: *mut c_void,
    n: *const exi_name,
    v: *const exi_value,
) -> c_int {
    unsafe { see(u, Ev::new(EXI_EV_AT).name(&*n).value(&*v)) }
}
extern "C" fn ch(u: *mut c_void, v: *const exi_value) -> c_int {
    unsafe { see(u, Ev::new(EXI_EV_CH).value(&*v)) }
}
extern "C" fn ns(u: *mut c_void, d: *const exi_nsdecl) -> c_int {
    unsafe { see(u, Ev::new(EXI_EV_NS).ns(d)) }
}
extern "C" fn cm(u: *mut c_void, t: exi_str) -> c_int {
    unsafe { see(u, Ev::new(EXI_EV_CM).text(t)) }
}
extern "C" fn pi(u: *mut c_void, t: exi_str, d: exi_str) -> c_int {
    unsafe { see(u, Ev::new(EXI_EV_PI).local(t).text(d)) }
}
extern "C" fn dt(
    u: *mut c_void,
    n: exi_str,
    public: exi_str,
    system: exi_str,
    t: exi_str,
) -> c_int {
    unsafe { see(u, Ev::new(EXI_EV_DT).local(n).text(t).ids(public, system)) }
}
extern "C" fn er(u: *mut c_void, n: exi_str) -> c_int {
    unsafe { see(u, Ev::new(EXI_EV_ER).local(n)) }
}
extern "C" fn sc(u: *mut c_void) -> c_int {
    unsafe { see(u, Ev::new(EXI_EV_SC)) }
}

fn handlers() -> exi_handlers {
    exi_handlers {
        size: size_of::<exi_handlers>() as u32,
        start_document: Some(sd),
        end_document: Some(ed),
        start_element: Some(se),
        end_element: Some(ee),
        attribute: Some(at),
        characters: Some(ch),
        namespace_decl: Some(ns),
        comment: Some(cm),
        processing_instruction: Some(pi),
        doctype: Some(dt),
        entity_reference: Some(er),
        self_contained: Some(sc),
    }
}

/// Every `m`th event is followed by `exi_reader_skip_element`: the
/// events of `all` that are left.
fn without(all: &[Ev], m: usize) -> Vec<Ev> {
    let mut out = Vec::new();
    let (mut depth, mut i) = (0, 0);
    while let Some(e) = all.get(i) {
        out.push(e.clone());
        depth = deeper(depth, e);
        i += 1;
        if out.len() % m == 0 && depth > 0 {
            let to = depth - 1;
            while depth > to {
                let Some(e) = all.get(i) else { return out };
                depth = deeper(depth, e);
                i += 1;
            }
        }
    }
    out
}

fn deeper(depth: usize, e: &Ev) -> usize {
    match e.kind {
        EXI_EV_SE => depth + 1,
        EXI_EV_EE => depth - 1,
        _ => depth,
    }
}

/// The reader's options, when it has read them, are valid ones.
unsafe fn check_options(r: *mut exi_reader) {
    unsafe {
        let o = exi_reader_options(r);
        if !o.is_null() {
            assert_eq!(exi_options_validate(o, null_mut()), EXI_OK);
            string((*o).schema_id);
        }
    }
}

/// The same status. An event can be both damaged and over a limit, and
/// how its input was cut decides which is found first.
fn same_end(a: exi_status, b: exi_status) -> bool {
    a == b || (a < 0 && b < 0 && (a == EXI_E_LIMIT || b == EXI_E_LIMIT))
}

/// After an error every call but reset and free is refused.
unsafe fn check_end(r: *mut exi_reader, s: exi_status) {
    unsafe {
        let mut e = core::mem::zeroed::<exi_event>();
        if s < 0 {
            assert_eq!(error(r), s);
            let mut n = 0;
            exi_reader_buffer(r, &mut n);
            assert_eq!(exi_reader_next(r, &mut e), EXI_E_STATE);
            assert_eq!(exi_reader_commit(r, 0), EXI_E_STATE);
            assert_eq!(exi_reader_skip_element(r), EXI_E_STATE);
            let f = exi_reader_feed(r, null(), 0, 0, null_mut());
            assert_eq!(f, EXI_E_STATE);
            assert_eq!(error(r), s);
        } else {
            assert_eq!(error(r), EXI_OK);
            assert_eq!(exi_reader_next(r, &mut e), s, "another end");
        }
        check_options(r);
    }
}

fuzz_target!(|data: &[u8]| {
    let mut inp = Input(data);
    let (a, b) = (inp.byte(), inp.byte());
    let (pieces, stop, every) =
        (inp.byte(), inp.byte() as usize, inp.byte() as usize);
    let xml = a & 1 != 0;
    unsafe {
        let mut cfg = core::mem::zeroed::<exi_reader_config>();
        cfg.size = size_of::<exi_reader_config>() as u32;
        cfg.format = if xml { EXI_FORMAT_XML } else { EXI_FORMAT_EXI };
        cfg.sequence = [0, 0, 1, 2][(a >> 1 & 3) as usize];
        cfg.input_buffer_size =
            [0, 64, 64, 64, 256, 1024, 16384, 65536][(b & 7) as usize];
        cfg.flags = u32::from(b >> 3 & 3) << 3;
        let (o, l);
        if a & 8 != 0 {
            o = options(&mut inp);
            cfg.options = &o;
            if exi_options_validate(&o, null_mut()) != EXI_OK {
                assert!(exi_reader_new(&cfg).is_null());
                return;
            }
        }
        if a & 0x10 != 0 {
            l = limits(&mut inp);
            cfg.limits = &l;
        }
        if a & 0x20 != 0 {
            cfg.strings = strings(&mut inp);
        }
        if a & 0x40 != 0 {
            cfg.grammars = complex();
        }
        run(&cfg, inp.0, pieces, stop, every + 1, a & 0x80 != 0);
        exi_grammar_set_release(cfg.grammars);
        exi_strings_free(cfg.strings);
    }
});

unsafe fn run(
    cfg: &exi_reader_config,
    data: &[u8],
    pieces: u8,
    stop: usize,
    every: usize,
    drop_handlers: bool,
) {
    let xml = cfg.format == EXI_FORMAT_XML;
    // Frames are given as a length and that many bytes.
    let framed = !xml && cfg.sequence == EXI_SEQ_FRAMES;
    let mut frames = Vec::new();
    if framed {
        let mut inp = Input(data);
        while !inp.0.is_empty() {
            let n = inp.byte() as usize;
            frames.push(inp.bytes(n));
        }
    }
    if frames.is_empty() {
        frames.push(data);
    }
    // At most about 64 pieces, as in the exi target.
    let least = data.len() / 64 + 1;
    let feed = |bits: u8| Feed {
        frames: &frames,
        framed,
        piece: ((bits & 7) as usize * 5 + 1).max(least),
        in_place: bits & 8 != 0,
    };
    unsafe {
        let r = exi_reader_new(cfg);
        if r.is_null() {
            return;
        }
        let mut all = Vec::new();
        let end = read(r, &feed(pieces), &mut |r| {
            let s = pull(r, &mut all);
            check_options(r);
            s
        });
        check_end(r, end);

        // The same reader after a reset, or another one.
        let again = |r: *mut exi_reader| {
            if exi_reader_reset(r) == EXI_OK {
                assert!(!xml);
                return r;
            }
            assert!(xml);
            let new = exi_reader_new(cfg);
            exi_reader_free(r);
            new
        };
        let r = again(r);
        let mut h = handlers();
        if drop_handlers {
            // A caller built before the last two existed, with no
            // handler for comments.
            h.size =
                core::mem::offset_of!(exi_handlers, entity_reference) as u32;
            h.comment = None;
            all.retain(|e| {
                ![EXI_EV_CM, EXI_EV_ER, EXI_EV_SC].contains(&e.kind)
            });
        }
        let mut seen = Seen { events: Vec::new(), stop: usize::MAX };
        let user = (&raw mut seen).cast::<c_void>();
        let s =
            read(r, &feed(pieces >> 4), &mut |r| exi_reader_run(r, &h, user));
        check_end(r, s);
        assert!(same_end(s, end), "run ends with {s}, not {end}");
        assert!((*user.cast::<Seen>()).events == all, "run differs");

        // Stopped by a handler.
        let r = again(r);
        let mut seen = Seen { events: Vec::new(), stop };
        let user = (&raw mut seen).cast::<c_void>();
        let s = read(r, &feed(pieces), &mut |r| exi_reader_run(r, &h, user));
        check_end(r, s);
        let n = all.len().min(stop + 1);
        if all.len() > stop {
            assert_eq!(s, EXI_E_ABORTED);
        } else {
            assert!(same_end(s, end), "stopped run ends with {s}, not {end}");
        }
        assert!((*user.cast::<Seen>()).events == all[..n], "stopped run");

        if xml || drop_handlers {
            exi_reader_free(r);
            return;
        }

        // Skipping.
        let r = again(r);
        let mut left = Vec::new();
        let mut depth = 0;
        let mut skipping = false;
        let s = read(r, &feed(pieces >> 4), &mut |r| {
            let mut e = core::mem::zeroed::<exi_event>();
            loop {
                if skipping {
                    match exi_reader_skip_element(r) {
                        EXI_OK => {
                            skipping = false;
                            depth -= 1;
                        }
                        s => return s,
                    }
                }
                match exi_reader_next(r, &mut e) {
                    EXI_OK => {}
                    s => return s,
                }
                let ev = Ev::of(&e);
                depth = deeper(depth, &ev);
                left.push(ev);
                if left.len() % every == 0 {
                    if depth > 0 {
                        skipping = true;
                    } else {
                        assert_eq!(exi_reader_skip_element(r), EXI_E_STATE);
                    }
                }
            }
        });
        check_end(r, s);
        assert!(same_end(s, end), "skipping ends with {s}, not {end}");
        assert!(left == without(&all, every), "skipping differs");
        exi_reader_free(r);
    }
}
