// tests/exi2.rs
//
// EXI2 / W3C EXI test suite integration tests (github.com/exi-ng/exi2-testsuite)
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Dynamically discovers and runs tests from `exi-ng/exi2-testsuite`.
//!
//! Point at any local checkout with `EXI2_TESTSUITE_DIR`, or run
//! `sh fixtures/fetch-exi2.sh` to populate `fixtures/exi2`. Without the
//! directory, tests are skipped unless `EXI_REQUIRE_EXI2=1` is set.
//!
//! As `exi2-testsuite` grows, re-run `sh fixtures/fetch-exi2.sh` (or
//! pull in your fork): new files under `encodings/canonical/`,
//! `data/JSON/`, `data/interop-canonical/`, `encodings/EfficientXML5.0/`,
//! and `encodings/Canon/` are picked up automatically.

#![allow(dead_code)]

use std::collections::BTreeMap;
#[cfg(all(feature = "xml", feature = "xsd"))]
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const DEFAULT_ROOT: &str = "fixtures/exi2";
const KNOWN_FILE: &str = "tests/exi2-known.tsv";

fn suite_root() -> Option<PathBuf> {
    let dir = std::env::var_os("EXI2_TESTSUITE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_ROOT));
    if dir.is_dir() {
        return Some(dir);
    }
    if std::env::var_os("EXI_REQUIRE_EXI2").is_some() {
        panic!(
            "EXI_REQUIRE_EXI2 is set, but {} does not exist (run sh fixtures/fetch-exi2.sh or set EXI2_TESTSUITE_DIR)",
            dir.display()
        );
    }
    eprintln!(
        "skipping exi2 test: {} not found (run sh fixtures/fetch-exi2.sh or set EXI2_TESTSUITE_DIR)",
        dir.display()
    );
    None
}

fn walk_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let p = entry.path();
        if p.is_dir() {
            walk_files(&p, out);
        } else if p.is_file() {
            out.push(p);
        }
    }
}

fn load_known(suite: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let Ok(text) = std::fs::read_to_string(KNOWN_FILE) else {
        return map;
    };
    for line in text.lines() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let mut cols = line.splitn(3, '\t');
        let (Some(s), Some(path), Some(reason)) =
            (cols.next(), cols.next(), cols.next())
        else {
            continue;
        };
        if s == suite {
            map.insert(path.to_string(), reason.to_string());
        }
    }
    map
}

fn check_known(
    suite: &str,
    unexpected: &[(String, String)],
    now_passing: &[String],
) {
    if unexpected.is_empty() && now_passing.is_empty() {
        return;
    }
    let mut msg = String::new();
    if !unexpected.is_empty() {
        msg.push_str(&format!(
            "\n{suite}: {} unexpected failure(s):\n",
            unexpected.len()
        ));
        for (p, err) in unexpected.iter().take(40) {
            msg.push_str(&format!("  FAIL {p}: {err}\n"));
        }
        if unexpected.len() > 40 {
            msg.push_str(&format!("  ... and {} more\n", unexpected.len() - 40));
        }
    }
    if !now_passing.is_empty() {
        msg.push_str(&format!(
            "\n{suite}: {} listed known failure(s) now PASS (remove from {KNOWN_FILE}):\n",
            now_passing.len()
        ));
        for p in now_passing.iter().take(40) {
            msg.push_str(&format!("  PASS {p}\n"));
        }
    }
    panic!("{msg}");
}

/// Resolves a relative path case-insensitively on Linux (e.g.
/// `contentHandling.xsd` -> `ContentHandling.xsd`).
fn resolve_ci(root: &Path, rel: &str) -> Option<PathBuf> {
    let exact = root.join(rel);
    if exact.exists() {
        return Some(exact);
    }
    let mut cur = root.to_path_buf();
    for part in rel.split('/') {
        if part.is_empty() {
            continue;
        }
        let next = cur.join(part);
        if next.exists() {
            cur = next;
            continue;
        }
        let lower = part.to_ascii_lowercase();
        let mut found = None;
        for entry in std::fs::read_dir(&cur).ok()? {
            let entry = entry.ok()?;
            if entry
                .file_name()
                .to_string_lossy()
                .to_ascii_lowercase()
                == lower
            {
                found = Some(entry.path());
                break;
            }
        }
        cur = found?;
    }
    Some(cur)
}

#[cfg(all(feature = "xml", feature = "xsd"))]
mod exi_cases {
    use super::*;
    use std::rc::Rc;

    use exi::grammar::{GrammarSet, Grammars};
    use exi::strings::{GlobalConfig, GlobalStrings};
    use exi::xml::{XmlConfig, XmlReader};
    use exi::{
        Coding, Header, Options, OwnedEvent, Preserve, Reader, ReaderConfig,
        Result, Status, Writer, WriterConfig,
    };

    #[derive(Debug)]
    pub struct Case {
        pub key: String,
        pub path: PathBuf,
        pub input: PathBuf,
        pub preserve: String,
        pub flags: String,
        pub vpc: Option<u32>,
        pub vml: Option<u32>,
        pub block: Option<u32>,
        pub profile: String,
        pub schema: Option<String>,
    }

    impl Case {
        /// Parses either the 7-field (EfficientXML 5.0 / Canon) or
        /// 8-field (EXIficient / Canonical) `%`-encoded filename.
        pub fn parse(root: &Path, base: &Path, path: &Path, label: &str) -> Option<Self> {
            let rel = path.strip_prefix(base).ok()?;
            let rel_str = rel.to_string_lossy();
            if !rel_str.contains(".exi%") {
                return None;
            }
            let parts: Vec<&str> = rel_str.split('%').collect();
            let (input_exi, preserve, flags, vpc, vml, block, profile, schema) =
                match parts.as_slice() {
                    [i, pr, fl, vpc, vml, blk, prof, sch] => {
                        (*i, *pr, *fl, *vpc, *vml, *blk, *prof, *sch)
                    }
                    [i, pr, fl, vpc, vml, blk, sch] => {
                        (*i, *pr, *fl, *vpc, *vml, *blk, "", *sch)
                    }
                    _ => return None,
                };
            let input_xml = input_exi.strip_suffix(".exi")?;
            let input = resolve_ci(root, &format!("{input_xml}.xml"))?;
            let parse_opt = |s: &str| {
                if s.is_empty() {
                    None
                } else {
                    s.parse::<u32>().ok()
                }
            };
            let schema = (!schema.is_empty()).then(|| schema.replace('@', "/"));
            Some(Case {
                key: format!("{label}/{rel_str}"),
                path: path.to_path_buf(),
                input,
                preserve: preserve.to_string(),
                flags: flags.to_string(),
                vpc: parse_opt(vpc),
                vml: parse_opt(vml),
                block: parse_opt(block),
                profile: profile.to_string(),
                schema,
            })
        }

        pub fn has(&self, c: char) -> bool {
            self.flags.contains(c)
        }

        pub fn coding(&self) -> Coding {
            if self.has('c') {
                Coding::Compression
            } else if self.has('p') {
                Coding::PreCompression
            } else if self.has('a') {
                Coding::ByteAligned
            } else {
                Coding::BitPacked
            }
        }

        pub fn options(&self) -> Options {
            let mut p = Preserve::empty();
            for (c, flag) in [
                ('c', Preserve::COMMENTS),
                ('d', Preserve::DTD),
                ('l', Preserve::LEXICAL_VALUES),
                ('p', Preserve::PIS),
                ('x', Preserve::PREFIXES),
            ] {
                if self.preserve.contains(c) {
                    p |= flag;
                }
            }
            let mut b = Options::builder()
                .coding(self.coding())
                .strict(self.has('v'))
                .fragment(self.has('f'))
                .self_contained(self.has('r'))
                .preserve(p)
                .value_max_length(self.vml)
                .value_partition_capacity(self.vpc);
            if let Some(n) = self.block {
                b = b.block_size(n);
            }
            b.build().unwrap()
        }

        pub fn header(&self) -> Header {
            let cookie = self.has('m');
            if self.has('o') || self.has('s') {
                Header::WithOptions { cookie }
            } else {
                Header::Bare { cookie }
            }
        }
    }

    pub fn load_schema(
        root: &Path,
        schema_rel: Option<&str>,
        cache: &mut HashMap<String, Option<Rc<GrammarSet>>>,
    ) -> Option<Rc<GrammarSet>> {
        let Some(rel) = schema_rel else {
            return Some(Rc::new(GrammarSet::schemaless()));
        };
        if let Some(cached) = cache.get(rel) {
            return cached.clone();
        }
        let Some(xsd_path) = resolve_ci(root, rel) else {
            cache.insert(rel.to_string(), None);
            return None;
        };
        let mut docs: Vec<(String, Vec<u8>)> = Vec::new();
        let base_dir = xsd_path.parent().unwrap_or(root);
        if let Ok(rd) = std::fs::read_dir(base_dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) == Some("xsd") {
                    if let Ok(b) = std::fs::read(&p) {
                        docs.push((
                            p.file_name().unwrap().to_string_lossy().to_string(),
                            b,
                        ));
                    }
                }
            }
        }
        let main_name =
            xsd_path.file_name().unwrap().to_string_lossy().to_string();
        let mut c = exi::xsd::XsdCompiler::new();
        for (name, bytes) in &docs {
            c = c.document(name, bytes);
        }
        let built = c.compile(&main_name).ok().map(Rc::new);
        cache.insert(rel.to_string(), built.clone());
        built
    }

    pub fn encode_xml(
        xml: &[u8],
        opts: &Options,
        header: Header,
        canonical: bool,
        utc_time: bool,
        g: &Grammars<'_>,
    ) -> Result<Vec<u8>> {
        let p = opts.preserve();
        let cfg = XmlConfig::new()
            .report_comments(p.contains(Preserve::COMMENTS))
            .report_pis(p.contains(Preserve::PIS))
            .report_doctype(p.contains(Preserve::DTD));
        let mut r: XmlReader = XmlReader::new(cfg, g);
        let mut w = Writer::new(
            Vec::new(),
            WriterConfig::new(opts.clone(), g)
                .header(header)
                .canonical(canonical)
                .utc_time(utc_time),
        )?;
        let mut at = 0;
        loop {
            if at < xml.len() {
                at += r.feed(&xml[at..]);
            }
            if at == xml.len() {
                r.end_input();
            }
            match exi::transcode(&mut r, &mut w)? {
                Status::End => break,
                Status::NeedInput => {}
            }
        }
        Ok(w.into_sink())
    }

    pub fn decode_exi(
        bytes: &[u8],
        opts: Option<&Options>,
        g: &Grammars<'_>,
    ) -> Result<Vec<OwnedEvent>> {
        let mut cfg = ReaderConfig::new(g);
        if let Some(o) = opts {
            cfg = cfg.options(o.clone());
        }
        let mut r: Reader = Reader::new(cfg)?;
        r.feed(bytes);
        r.end_input();
        let mut out = Vec::new();
        exi::transcode(&mut r, &mut out)?;
        Ok(out)
    }

    /// Normalizes decoded events for semantic comparison across encoders
    /// (coalesces adjacent Characters and drops empty Characters).
    pub fn normalize(events: &[OwnedEvent], keep_prefixes: bool) -> Vec<OwnedEvent> {
        let mut out: Vec<OwnedEvent> = Vec::with_capacity(events.len());
        for ev in events {
            match ev {
                OwnedEvent::Namespace { .. } if !keep_prefixes => continue,
                OwnedEvent::Characters(v) => {
                    let mut buf = vec![0u8; 4096];
                    let s = match v.as_value().write_lexical(&mut buf) {
                        Ok(s) => s.to_string(),
                        Err(_) => {
                            let mut big = vec![0u8; 1024 * 1024];
                            v.as_value()
                                .write_lexical(&mut big)
                                .map(|s| s.to_string())
                                .unwrap_or_default()
                        }
                    };
                    if s.is_empty() {
                        continue;
                    }
                    if let Some(OwnedEvent::Characters(exi::OwnedValue::Str(prev))) =
                        out.last_mut()
                    {
                        let mut merged = String::with_capacity(prev.len() + s.len());
                        merged.push_str(prev);
                        merged.push_str(&s);
                        *prev = merged.into_boxed_str();
                    } else {
                        out.push(OwnedEvent::Characters(exi::OwnedValue::Str(
                            s.into_boxed_str(),
                        )));
                    }
                }
                other => out.push(other.clone()),
            }
        }
        out
    }

    pub fn run_one(
        case: &Case,
        set: &GrammarSet,
        canonical: bool,
    ) -> std::result::Result<bool, String> {
        let opts = case.options();
        let header = case.header();
        let strings = GlobalStrings::new(GlobalConfig::new())
            .map_err(|e| format!("strings: {e}"))?;
        let g = set.attach(&strings).map_err(|e| format!("attach: {e}"))?;

        let ref_bytes = std::fs::read(&case.path)
            .map_err(|e| format!("read encoded: {e}"))?;
        let xml_bytes = std::fs::read(&case.input)
            .map_err(|e| format!("read input: {e}"))?;

        let ref_evs = decode_exi(&ref_bytes, Some(&opts), &g)
            .map_err(|e| format!("decode ref: {e}"))?;
        let our_bytes = encode_xml(&xml_bytes, &opts, header, canonical, case.has('u'), &g)
            .map_err(|e| format!("encode ours: {e}"))?;
        let our_evs = decode_exi(&our_bytes, Some(&opts), &g)
            .map_err(|e| format!("decode ours: {e}"))?;

        let keep_p = opts.preserve().contains(Preserve::PREFIXES);
        let nr = normalize(&ref_evs, keep_p);
        let no = normalize(&our_evs, keep_p);
        if nr != no {
            return Err(format!(
                "event mismatch (ref {} vs ours {} events)",
                nr.len(),
                no.len()
            ));
        }
        Ok(our_bytes == ref_bytes)
    }

    pub fn verify_skip_unsupported(case: &Case) -> Option<&'static str> {
        if !case.profile.is_empty() {
            return Some("profile");
        }
        if case.has('f') {
            return Some("fragment");
        }
        // Check coding feature availability
        match case.coding() {
            Coding::BitPacked if !cfg!(feature = "bit-packed") => {
                return Some("bit-packed feature off");
            }
            Coding::PreCompression | Coding::Compression
                if !cfg!(feature = "compression") =>
            {
                return Some("compression feature off");
            }
            _ => {}
        }
        None
    }
}

#[cfg(all(feature = "xml", feature = "xsd"))]
#[test]
fn exi2_canonical() {
    let Some(root) = suite_root() else { return };
    let canon_dir = root.join("encodings/canonical");
    if !canon_dir.is_dir() {
        eprintln!("skipping exi2_canonical: {} missing", canon_dir.display());
        return;
    }
    let known = load_known("canonical");
    let mut cache = HashMap::new();
    let mut passed = 0usize;
    let mut byte_exact = 0usize;
    let mut skipped = 0usize;
    let mut unexpected = Vec::new();
    let mut now_passing = Vec::new();

    let mut enc_dirs: Vec<_> = std::fs::read_dir(&canon_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    enc_dirs.sort();

    for enc_dir in enc_dirs {
        let label = enc_dir.file_name().unwrap().to_string_lossy().to_string();
        let mut files = Vec::new();
        walk_files(&enc_dir, &mut files);
        for f in files {
            let Some(case) = exi_cases::Case::parse(&root, &enc_dir, &f, &label)
            else {
                continue;
            };
            if exi_cases::verify_skip_unsupported(&case).is_some() {
                skipped += 1;
                continue;
            }
            let Some(set) =
                exi_cases::load_schema(&root, case.schema.as_deref(), &mut cache)
            else {
                skipped += 1;
                continue;
            };
            match exi_cases::run_one(&case, &set, true) {
                Ok(exact) => {
                    if known.contains_key(&case.key) {
                        now_passing.push(case.key);
                    } else {
                        passed += 1;
                        if exact {
                            byte_exact += 1;
                        }
                    }
                }
                Err(e) => {
                    if !known.contains_key(&case.key) {
                        unexpected.push((case.key, e));
                    }
                }
            }
        }
    }
    eprintln!(
        "exi2_canonical: {passed} passed ({byte_exact} byte-exact), {skipped} skipped, {} known",
        known.len()
    );
    check_known("canonical", &unexpected, &now_passing);
}

#[cfg(all(feature = "xml", feature = "xsd"))]
#[test]
fn exi2_reference_encoders() {
    let Some(root) = suite_root() else { return };
    let known = load_known("ref");
    let mut cache = HashMap::new();
    let mut passed = 0usize;
    let mut byte_exact = 0usize;
    let mut skipped = 0usize;
    let mut preview = 0usize;
    let mut unexpected = Vec::new();
    let mut now_passing = Vec::new();
    let mut seen_known = HashSet::new();

    for label in ["EfficientXML5.0", "Canon"] {
        let enc_dir = root.join("encodings").join(label);
        if !enc_dir.is_dir() {
            continue;
        }
        let mut files = Vec::new();
        walk_files(&enc_dir.join("data/interop"), &mut files);
        for f in files {
            let Some(case) = exi_cases::Case::parse(&root, &enc_dir, &f, label)
            else {
                continue;
            };
            if exi_cases::verify_skip_unsupported(&case).is_some() {
                skipped += 1;
                continue;
            }
            let Some(set) =
                exi_cases::load_schema(&root, case.schema.as_deref(), &mut cache)
            else {
                skipped += 1;
                continue;
            };
            match exi_cases::run_one(&case, &set, false) {
                Ok(exact) => {
                    if known.contains_key(&case.key) {
                        now_passing.push(case.key);
                    } else {
                        passed += 1;
                        if exact {
                            byte_exact += 1;
                        }
                    }
                }
                Err(e) if e.contains("Header: preview version") => {
                    preview += 1;
                }
                Err(e) => {
                    if known.contains_key(&case.key) {
                        seen_known.insert(case.key);
                    } else {
                        unexpected.push((case.key, e));
                    }
                }
            }
        }
    }
    eprintln!(
        "exi2_reference_encoders: {passed} passed ({byte_exact} byte-exact), {preview} preview-version skipped, {skipped} unsupported skipped, {} known",
        seen_known.len()
    );
    check_known("ref", &unexpected, &now_passing);
}

#[cfg(feature = "json")]
#[test]
fn exi2_json_corpus() {
    let Some(root) = suite_root() else { return };
    let json_dir = root.join("data/JSON");
    if !json_dir.is_dir() {
        eprintln!("skipping exi2_json_corpus: {} missing", json_dir.display());
        return;
    }
    let known = load_known("json");
    let all = std::env::var_os("EXI2_ALL_JSON").is_some();
    let max_bytes: u64 = if all { u64::MAX } else { 256 * 1024 };

    let mut files = Vec::new();
    walk_files(&json_dir, &mut files);
    let mut passed = 0usize;
    let mut skipped = 0usize;
    let mut unexpected = Vec::new();
    let mut now_passing = Vec::new();

    let byte_opts = exi::Options::builder()
        .coding(exi::Coding::ByteAligned)
        .strict(true)
        .schema_id(exi::SchemaId::Id(exi::json::SCHEMA_ID.into()))
        .build()
        .unwrap();

    for f in files {
        if f.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let rel = f
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .to_string();
        let len = std::fs::metadata(&f).map(|m| m.len()).unwrap_or(0);
        if len > max_bytes {
            skipped += 1;
            continue;
        }
        let text = match std::fs::read_to_string(&f) {
            Ok(s) => s,
            Err(e) => {
                unexpected.push((rel, format!("read: {e}")));
                continue;
            }
        };
        let run = || -> std::result::Result<(), String> {
            let exi = exi::json::to_exi_with(
                &text,
                byte_opts.clone(),
                exi::Header::Bare { cookie: false },
            )
            .map_err(|e| format!("encode byte: {e}"))?;
            let back = exi::json::from_exi_with(&exi, Some(byte_opts.clone()))
                .map_err(|e| format!("decode byte: {e}"))?;
            // Second round-trip must be byte-stable (EXI decimal float mantissa
            // may normalize to shortest f64 decimal on the first decode).
            let exi2 = exi::json::to_exi_with(
                &back,
                byte_opts.clone(),
                exi::Header::Bare { cookie: false },
            )
            .map_err(|e| format!("re-encode byte: {e}"))?;
            let back2 = exi::json::from_exi_with(&exi2, Some(byte_opts.clone()))
                .map_err(|e| format!("re-decode byte: {e}"))?;
            if back != back2 {
                return Err(format!(
                    "JSON text round-trip drift ({} vs {} bytes)",
                    back.len(),
                    back2.len()
                ));
            }
            #[cfg(feature = "bit-packed")]
            {
                let b = exi::json::to_exi(&text)
                    .map_err(|e| format!("encode bit: {e}"))?;
                let _ = exi::json::from_exi(&b)
                    .map_err(|e| format!("decode bit: {e}"))?;
            }
            Ok(())
        };
        match run() {
            Ok(()) => {
                if known.contains_key(&rel) {
                    now_passing.push(rel);
                } else {
                    passed += 1;
                }
            }
            Err(e) => {
                if !known.contains_key(&rel) {
                    unexpected.push((rel, e));
                }
            }
        }
    }
    eprintln!(
        "exi2_json_corpus: {passed} passed, {skipped} skipped (>256 KiB; set EXI2_ALL_JSON=1 for all)"
    );
    check_known("json", &unexpected, &now_passing);
}

#[cfg(all(feature = "xml", feature = "profile", any(feature = "exig", feature = "xsd")))]
#[test]
fn exi2_profile_interop() {
    let Some(root) = suite_root() else { return };
    let data_dir = root.join("data/interop-canonical");
    if !data_dir.is_dir() {
        eprintln!(
            "skipping exi2_profile_interop: {} missing",
            data_dir.display()
        );
        return;
    }
    let known = load_known("profile");
    let mut files = Vec::new();
    walk_files(&data_dir, &mut files);

    let strings = exi::strings::GlobalStrings::new(
        exi::strings::GlobalConfig::new(),
    )
    .unwrap();
    let set = exi::grammar::GrammarSet::builtin_types().unwrap();
    let g = set.attach(&strings).unwrap();

    let prof_opts = exi::Options::builder()
        .coding(exi::Coding::ByteAligned)
        .schema_id(exi::SchemaId::BuiltinTypes)
        .value_partition_capacity(Some(0))
        .profile(exi::ExiProfile::restrictive())
        .build()
        .unwrap();
    let plain_opts = exi::Options::builder()
        .coding(exi::Coding::ByteAligned)
        .schema_id(exi::SchemaId::BuiltinTypes)
        .value_partition_capacity(Some(0))
        .build()
        .unwrap();

    let mut passed = 0usize;
    let mut skipped = 0usize;
    let mut unexpected = Vec::new();
    let mut now_passing = Vec::new();

    for f in files {
        if f.extension().and_then(|e| e.to_str()) != Some("xml") {
            continue;
        }
        let rel = f
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .to_string();
        let xml = match std::fs::read(&f) {
            Ok(b) => b,
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        let run = || -> std::result::Result<(), String> {
            let mut r: exi::xml::XmlReader =
                exi::xml::XmlReader::new(exi::xml::XmlConfig::new(), &g);
            let mut w = exi::Writer::new(
                Vec::new(),
                exi::WriterConfig::new(prof_opts.clone(), &g)
                    .header(exi::Header::Bare { cookie: false }),
            )
            .map_err(|e| format!("writer: {e}"))?;
            r.feed(&xml);
            r.end_input();
            if let Err(e) = exi::transcode(&mut r, &mut w) {
                return Err(format!("encode: {e}"));
            }
            let bytes = w.into_sink();
            for (name, o) in [("profile", &prof_opts), ("plain", &plain_opts)] {
                let mut dec: exi::Reader = exi::Reader::new(
                    exi::ReaderConfig::new(&g).options(o.clone()),
                )
                .map_err(|e| format!("{name} reader: {e}"))?;
                dec.feed(&bytes);
                dec.end_input();
                let mut sink = Vec::<exi::OwnedEvent>::new();
                exi::transcode(&mut dec, &mut sink)
                    .map_err(|e| format!("{name} decode: {e}"))?;
            }
            Ok(())
        };
        match run() {
            Ok(()) => {
                if known.contains_key(&rel) {
                    now_passing.push(rel);
                } else {
                    passed += 1;
                }
            }
            Err(e) => {
                if !known.contains_key(&rel) {
                    unexpected.push((rel, e));
                }
            }
        }
    }
    eprintln!("exi2_profile_interop: {passed} passed, {skipped} skipped");
    check_known("profile", &unexpected, &now_passing);
}
