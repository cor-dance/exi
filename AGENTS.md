# AGENTS.md

This file is for LLM agents working on this repository. It covers how Arc
works, how the code is laid out, how to build and test it, the decisions already made, and what is unfinished. This was added by Claude Code with advice for itself and other LLMs for efficiency.

## The project

- `exi` is a W3C EXI 1.0 implementation in Rust with a C ABI.
- Hosted publicly at https://github.com/arcriley/exi
- The crate is `exi`; the shared library built from it is `libexi.so`.
- Rust users depend on `exi`.
- License `MIT OR Apache-2.0`.
- Edition 2024, `rust-version = "1.87"`.
- One crate with features, no workspace.
- The engine is `no_std + alloc` and always compiled; `std` adds I/O and conveniences.
- Each layer should build on the one below:
  1. Layer 1 is events (similar to expat or SAX)
  2. Layer 2 is the document tree (`dom`, modeled after libxml2's API)
  3. Layer 3 is XML ORM libraries such as nodetree (outside this repo).
- libexi must handle any XML document.
- XHTML5 with inline SVG and XMPP streams are key use cases

## Coworking with Arc

- Consider Arc an expert in Python with more than 30 years experience with Python (starting with Python 1.2 on 68k NetBSD) and responds well to framing by PEP-8 and PEP-20 terms
- Use direct, simple language.
- Avoid double negatives and nested conditions.
- Say what happens and why.
- Say plainly whether you are reporting what you changed, recommending a change, or
  asking a question. Keep those apart.
- Read the actual files before giving advice.
- Ask when something is unclear instead of guessing.
- Commit or push only when Arc asks.
- Arc edits the doc comments and doctests himself before committing.
- Keep changes to comments small and in the existing style unless asked.
- Spec rules and their reasons belong in doc comments, next to the code they explain.
- Less is more in docs, but the reasons must not get lost. When removing doc text, check
  that any rationale it held survives somewhere: in the module docs, this file or
  `EXIG.md`. No test catches deleted prose.
- Several agents (Codex, Antigravity, Gemini, Claude) work in this repo at once. Before
  editing, read `git status`, `git log` and `target/LLM.Notes.md`. Leave alone files
  another agent has uncommitted changes in, and write handoff notes in
  `target/LLM.Notes.md`.

## How code is written here

- Test-driven, doctests first.
- In this project "doctests" means Rust examples in rustdoc comments. Each public item gets a doctest that works as its unit test.
- Module docs cite the EXI 1.0 sections they implement and often carry a table of
  rules. Follow that pattern.
- Tests that depend on a coding should set it explicitly (for example
  `Coding::ByteAligned`), so they pass in feature subsets.

## Layout

| Path | What it holds |
|---|---|
| `src/lib.rs` | Crate docs, modules and re-exports grouped by layer |
| `src/event.rs`, `src/name.rs`, `src/value/` | Events, names and typed values. `value/` holds `Value` in `mod.rs`, then `list.rs`, `number.rs`, `datetime.rs`, `flags.rs`, `owned.rs` (`OwnedValue`, `IntoValue`) and `write.rs` (lexical forms) |
| `src/stream.rs` | Layer 1 interfaces shared by all formats, `EventSource`, `EventSink` and `transcode` |
| `src/coding/` | Bit and byte coding, datatypes, names, `BodyEncoder`/`BodyDecoder` |
| `src/coding/datatypes/`, `src/coding/names/` | Datatypes by kind (`big.rs` is Integers over 64 bits); string tables a reader uses and string values |
| `src/coding/block.rs`, `src/coding/block/read.rs` | Pre-compression and compression: blocks, channels, DEFLATE (feature `compression`) |
| `src/options.rs`, `src/header/` | Stream options. `header/` reads (`read.rs`) and writes (`write.rs`) headers, tells EXI from other input (`sniff.rs`), and codes the options document (`options_doc/`) |
| `src/engine/` | Shared grammar state and transitions. `setup.rs` checks options and starts a stream, `state.rs` holds open elements and learned grammars, `slots.rs` says how values are coded, `moves.rs` moves the state along an event, `xsi.rs` handles `xsi:type` and `xsi:nil`, `codes.rs` builds and caches event code tables, `probe.rs` handles tentative string table additions |
| `src/engine/wire/` | Coding events and values: `decode.rs` events, `values.rs` reading values, `prepare.rs` and `typed.rs` checking values before writing, `emit.rs` writing them, `charset.rs` restricted character sets |
| `src/reader/`, `src/writer/` | EXI streams. In each, `setup.rs` holds the stream type, construction and reset, and `config.rs` its configuration |
| `src/reader/` | `pull.rs` is `next`, `skip_element` and `EventSource`. `sequence.rs` how streams follow each other. `input.rs` feeds the ring and tracks frame boundaries. `delivery.rs` returns or queues events for `next`, `bulk.rs` implements `decode_all` and `drain`, `decode.rs` reads headers and events, `session.rs` applies productions and resolves names, `blocks.rs` reads compressed blocks, `no_blocks.rs` stands in for it without `compression` |
| `src/writer/` | `body.rs` dispatches events, `canonical.rs` handles text and `xml:space`, `tag.rs` accepts complete start tags, `attributes.rs` writes pending tags, `wire.rs` writes codes, names and values, `output.rs` handles the sink and frames, `deviations.rs` counts schema deviations, `setup.rs` also holds the event trait |
| `src/canonical.rs` | Canonical EXI rules, value normalization, EXIficient differences |
| `src/grammar/` | Built-in grammars (`builtin.rs`), schema-informed grammars (`informed.rs`: the builder; `informed/`: building, checks, minimizing, the built form) and the code-table cache. `components.rs` turns schema components into grammars for both the XSD compiler and `dom::learn` |
| `src/grammar/exig/` | `.exig` files: `model.rs` and `walk.rs` (canonical order), `shape.rs`, `doc.rs` (the document form), `encode.rs` and `decode.rs` (model to document and back), `write.rs` and `read.rs` (EXI), `rust.rs` (generated source) |
| `src/strings/` | Global string pool. `global.rs` holds the four tables, `kinds.rs` the kinds of string and their ids, `table.rs` is one table, `held.rs` a counted reference, `pending.rs` strings built in pieces. `arena.rs` holds the bytes, `inner/` the entries and index (`index.rs` finding, `add.rs` adding, `pieces.rs` strings built in pieces, `refs.rs` references and freeing), `freed.rs` the free lists |
| `src/tables/` | Per-stream string tables: `session.rs` the tables of one stream, `rules.rs` the options for value partitions, `initial.rs` the entries a stream starts with, `names.rs`, `values.rs`, `partitions.rs` what they share, `cache.rs` names lately looked up |
| `src/lexical.rs` | Lexical forms of typed values |
| `src/xml/` | XML 1.0 text. `reader/` handles streaming input, parsing and event delivery. `whole.rs` and `whole/` read whole documents for the DOM and `visit`. `writer/tag.rs` writes start tags and namespaces. `scan.rs` holds the SSE2/SWAR byte scanners. libexi has its own parser on purpose |
| `src/xsd/` | XSD compiler (feature `xsd`) |
| `src/html/` | HTML pipeline and the XHTML5 profile (features `html`, `html5ever`, `xhtml5`) |
| `src/dom/` | Layer 2 document tree (feature `dom`). `mod.rs` holds the document; `node.rs` ids; `create.rs`, `edit.rs`, `content.rs`, `copy.rs`, `adopt.rs`, `names.rs`, `attr.rs`, `tree.rs`, `path.rs` operations; `ns.rs` and `repair.rs` namespaces; `builder.rs`, `insert.rs`, `events.rs`, `io.rs`, `options.rs` input and output; `parse.rs` XML text straight into a tree |
| `src/dom/learn.rs`, `src/dom/learn/` | Schemas learned from example trees (with `xml`): `observe.rs`, `stats.rs`, then `plan.rs`, `decls.rs`, then `xsd.rs` and `build.rs` |
| `src/dom/raw.rs`, `src/dom/arena.rs`, `src/dom/slots.rs`, `src/dom/links.rs`, `src/dom/held.rs` | C structs and the memory behind them |
| `src/capi/` | C ABI (feature `capi`). `mod.rs` defines layouts and re-exports the stream API. `imp/` holds config, event and handle conversions. `dom.rs` and `dom/` expose the libxml2-style C DOM |
| `src/python/` | CPython bindings (feature `python`). `sax/` and `dom/` hold one file per Python class: plain functions, then the tables that name them. `tables.rs` has the table macros, `call.rs` argument counts and panics, `value.rs` values and errors, `ffi.rs` the structs shared with `python/cpython.c`, `sax/host.rs` calls into Python, `sax/engine.rs` the event loop |
| `src/cli/` | The `exi` command-line tool. `main.rs` holds the usage text and dispatch, `args.rs` the arguments, and one file per command: `encode.rs`, `decode.rs`, `info.rs` (also `features`), `schema.rs` (`compile`, `learn`, `exig`, `digest`), `html.rs` and `xhtml5.rs` |
| `include/` | Generated `exi.h` and hand-written `exi_dom.h` and `exi_libxml_compat.h` |
| `schemas/` | `exig-1.xsd`, `xhtml5-1.xsd`, `xhtml5-1.exig` |
| `fixtures/` | EXIficient reference fixtures and the program that makes them |
| `tests/` | Integration tests; `tests/c/` holds C programs |
| `benches/` | `exi.rs`, `codecs.rs`, `compare.sh`, XMPP session generator |

## Features

Defaults: `std`, `xml`, `bit-packed`, `compression`, `exig`.

| Feature | Adds |
|---|---|
| `std` | I/O adapters and conveniences |
| `xml` | XML text reader and writer |
| `bit-packed` | Bit-packed bodies. Headers are always bit-packed |
| `compression` | Pre-compression and compression; DEFLATE through flate2 (needs `std`) |
| `exig` | Grammar file I/O and host-side Rust generation |
| `xsd` | XSD compiler |
| `dom` | Layer 2 tree; with `xml`, schemas learned from examples (`dom::learn`) |
| `python` | CPython bindings for `exi.sax` and `exi.dom` in `src/python/`, with a C adapter in `python/`. Install with `python -m pip install .` and run `python -m pytest tests/python` |
| `html`, `html5ever`, `xhtml5` | HTML input, HTML text parsing, XHTML5 profile grammars |
| `capi` | C ABI (implies `std`, `xml`, `dom`, `exig`) |

## Build and test

```sh
cargo test                      # default features
cargo test --all-features       # everything
cargo build --lib --no-default-features   # the no_std + alloc engine
cargo doc --all-features --no-deps        # must pass: broken and private doc links are errors
```

See `.github/workflows/ci.yml` for the full checks. CI uses stable Rust
and checks the library on Rust 1.87. Run `cargo hack check --locked
--each-feature --tests` to check each feature in isolation.

Feature-gated items can't be doc links from code that is always built (write
`GrammarSet::from_xsd`, not a link). Check `cargo doc` with a feature off when you add
one.

For devices with pre-agreed options, build with `--no-default-features --features
bare-header-only` and explicitly select byte alignment and a bare header. The
reader also needs the options out of band. Default features and `exig` enable
`header-options`, which takes precedence when features are combined.

```sh
rustup target add --toolchain nightly riscv32imac-unknown-none-elf wasm32-unknown-unknown
cargo +nightly build --release --lib --no-default-features --features bare-header-only --target riscv32imac-unknown-none-elf
cargo +nightly build --release --lib --no-default-features --features bare-header-only --target wasm32-unknown-unknown
```


- The C tests (`tests/c_dom.rs`) need `cc`. They build `libexi.so` with
  `cargo rustc --crate-type cdylib` into `target/c-api`, and run under valgrind when it
  is installed. They link a Layer 1 round trip against the hand-written header and
  compare libexi's libxml2-compatible DOM with real libxml2 where it is installed.
- `tests/html.rs` and `tests/xhtml5.rs` also read saved web pages from the directory
  in `EXI_HTML_CORPUS` when it is set.
- `XHTML5_REGEN=1 cargo test --features xhtml5,html5ever,xsd --test xhtml5` rewrites
  `schemas/xhtml5-1.exig` from `schemas/xhtml5-1.xsd`.
- `EXIG_REGEN=1 cargo test --features xsd exig_tables_are_current` rewrites
  `src/grammar/exig_tables.rs` from `schemas/exig-1.xsd`.

## Fixtures (EXIficient 1.0.7)

`tests/fixtures.rs` compares libexi's output with files EXIficient wrote. Bit-packed and
pre-compression fixtures must match byte for byte. Compression fixtures are compared by
their inflated streams. Fixtures in `fixtures/spec-differences.tsv` must differ instead,
and libexi's stream must decode. Fixtures for codings not built are skipped.

To regenerate them (Java 11 or later):

```sh
fixtures/fetch-exificient.sh                  # once: jars into fixtures/jars (git-ignored)
java -cp 'fixtures/jars/*' fixtures/MakeFixtures.java fixtures/manifest.tsv
```

`fixtures/manifest.tsv` has one line per fixture: name, options, input, schema. The
options are listed at the top of `fixtures/MakeFixtures.java`. Fixtures left out because
of EXIficient bugs are noted in the manifest.

`tests/w3c.rs` runs the interoperability cases of the W3C EXI test suite against the
encodings EXIficient made of them in 2013. `fixtures/fetch-w3c.sh` puts both in
`fixtures/w3c` (git-ignored, 21 MB); without them the test is skipped. Set `EXI_REQUIRE_W3C=1` to fail when
fixtures are missing. Each encoding's
options come from its file name. The test decodes EXIficient's encoding, encodes the
input with the same options, and expects the same events from both. It compares events
after allowing for quirks of the 2013 run, which the test's `normalize` documents.
Failures listed in `tests/w3c-known.tsv` are expected. Anything else fails the test,
including a listed case that now passes, so the list can only shrink.

## Specification policy

The W3C specifications (EXI 1.0 and Canonical EXI 1.0) are the only standard libexi
follows. EXIficient is the reference we test against, not a second standard.

- Where EXIficient departs from the text, libexi follows the text. The reader still
  takes what EXIficient writes where that is safe. The fixture goes in
  `fixtures/spec-differences.tsv`, and the bug is reported to EXIficient, with a pull
  request where we can.
- Where the text is unclear, libexi makes a choice, documents it in the code, and adds
  it to `SPEC-ISSUES.md` for a later edition of EXI (the third edition, with `.exig`).
- Arc files issues and pull requests outside this repo. Draft them; do not send them.

EXIficient departures (in `fixtures/spec-differences.tsv`):

- In blocks of more than 100 values, EXIficient writes empty DEFLATE streams (EXI §9.3
  says not to) and cannot read a block without them. libexi writes none and reads both.
- `xsi:nil="false"` is left out of schema-informed streams. C14N §4.4 prohibits that.
- Hour 24 is written as 00:00 of the next day in every stream. Only Canonical EXI
  (C14N §4.5.5) asks for that.
- Under `utcTime`: `+14:00` dates, and `gDay`/`gMonth` with a time zone, change value.

EXIficient bugs (fixtures left out, noted in the manifest):

- nil-strict and types-strict with pre-compression or compression and blocks of 1 or 3
  values.
- zerobits-strict with compression and blocks of 110 values.

## Benchmarks

```sh
python3 benches/xmpp/gen_sessions.py          # regenerate the synthetic XMPP sessions
cargo bench --bench throughput --features dom,xsd     # main paths, tree and learning cases
cargo bench --bench codecs --features dom,xhtml5,html5ever [-- --quick | -- stanzas]
cargo bench --bench xhtml5 --features xhtml5,html5ever [-- pages...]
cargo bench --bench device --no-default-features --features std,bit-packed,exig [-- --server]
benches/compare.sh [files...]                 # against xmllint, gzip, xz, zstd, EXIficient
```

`codecs` writes `target/bench/codecs.csv`, `stanzas.csv` and `pages.csv`; `throughput` and
`xhtml5` write `throughput.csv` and `xhtml5.csv`. Each also writes `<bench>.meta`: git commit,
rustc, features, dependency versions, CPU, governor and boost (`benches/common`).
`compare.sh` writes `target/compare/meta.txt`. Its times are whole processes; use the
Rust benches for library times. HTML pages come from `target/html-corpus` or
`EXI_HTML_CORPUS`. That corpus (31 pages) is not in the repo. A missing corpus is
skipped with a message.

`.gitignore` ignores all of `benches/xmpp`, so `gen_sessions.py` is not in the repo
either. Ignoring only the generated `*.xml` would fix that (Arc to decide).

Findings so far (synthetic XMPP data):

- Per stanza, LZ4 adds little. Bit-packing is smaller schema-less and about equal with a
  strict schema.
- Per stanza, zstd with a trained dictionary is smallest: about 18–29 % of the text with
  strict pre-compression. XML text with the same dictionary comes close.
- Session-wide zlib gives 10–22 %.
- For whole documents, pre-compression + LZ4 (7.1 %) beats bit-packing (22.1 %).
- Resetting compression per stanza stops one stanza's content from changing another's
  size. Within a stanza, the compressed length still leaks content (CRIME-style).

## C ABI

- `EXI_ABI_MAJOR` 0, `EXI_ABI_MINOR` 13. Config structs grow only at the end.
- Status codes: `EXI_OK` 0, `EXI_END` 1, `EXI_NEED_INPUT` 2, negative codes one per
  `ErrorKind`.
- Strings are `exi_str { ptr, len }`, UTF-8. Strings libexi returns also end with a NUL
  that `len` does not count.
- `include/exi.h` is written by hand: declarations, defines and types only, no
  generator. Change it with the matching exports in `src/capi/`. `tests/c_api.rs` checks the function
  types, `#define` values, and struct sizes and offsets against the Rust, and compiles
  it as C11 and C++17 with `exi_dom.h`.

## Unfinished work

### In the code

- These options or streams return `ErrorKind::Unsupported`:
  - `schemaId ""` (built-in types only);
  - element fragment grammars;
  - `selfContained` in schema-informed streams that are not strict;
  - `datatypeRepresentationMap` and user meta-data in the options document.
- The `whiteSpace` facet of schema types is not applied (noted in `src/canonical.rs`).
- Lexical `xsi:type` departs from EXI §7 (Table 7-1), which makes it a String when
  `lexicalValues` is set; libexi writes a QName (`SPEC-ISSUES.md`). A small
  reproduction using `fixtures/input/complex.xsd` and `byte,strict,lexical`
  is `<shape xmlns="urn:c" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xsi:type="Derived" kind="mid"><name>one</name><extra>9</extra></shape>`.
  EXIficient emits the lexical string `Derived`, while libexi emits
  a QName and cannot decode the reference stream.
- The generator for `schemas/xhtml5-1.xsd` (`gen_xhtml5.py`) lives outside the repo.
  Add it, or record how the schema is maintained.
- No fuzzing harness yet. The goal is 24 hours without a failure on every target.
- `exiNewNs(el, href, NULL)` refuses a default namespace on an element in no namespace,
  because it would move the element into that namespace. libxml2 allows it. Document it
  under "Where libexi differs" in `src/capi/dom.rs` and `include/exi_dom.h`.
- The W3C EXI test suite: `tests/w3c.rs` checks 3,172 interoperability encodings.
  206 fail and 76 are skipped. `tests/w3c-known.tsv` lists each failure with its
  reason. 94 are marked `investigate`.

### Performance

- XHTML5 decoding is about twice as slow as schema-less decoding.
- XHTML5 encoding is slower than HTML text + zstd.

### Benchmarks

- LZ4 with a dictionary is not measured.
- The XMPP sessions are synthetic. Real logged sessions (chat, IoT, ad hoc commands)
  would make the numbers trustworthy.

### Designed, not built yet

- Global string pool for many threads (`SyncStringPool`). Open: append-only chunks that
  readers reach without a lock, with locks only for the index and counts. Needs a
  prototype.
- Name tables with or without reference counts: decide from benchmarks.
- Resolvers and a `GrammarCache`: a table of every grammar libexi can encode and
  decode, so a server can convert between grammars quickly.
- Built-in grammar for XSD documents (`bootstrap`), so schemas sent as EXI can be read.
- EXI Profile parameters.
- Datatype representation maps (`dtrm`, optional under EXI §10.2).
- Spec-notation event tracing (`trace`).
- XMPP support: the EXI binding of XEP-0322, which Arc is revising outside this repo
  (see "Outside this repository").
- A device crate for known schemas that builds for Cortex-M and RISC-V, with memory per
  connection measured. Devices are expected to have a heap (the MicroPython class) and
  load grammars from `.exig`.
- The browser build (`wasm32`, `xhtml5`).
- ABI 1.0 frozen after layer 2 is finished.

Open questions:

- Should C programs be able to supply their own allocator (per reader like expat, or
  per process like libxml2)? It can be added after 1.0.
- Coarse error kinds with a message, or stable numbers for each specific fault?
- `.exig` (`EXIG.md`): the namespace URI (`urn:exig:draft-1` is a placeholder) and W3C
  location; whether to carry datatype representation maps; whether `.exig` files should
  carry compression dictionaries, which is still being discussed. Order is settled: the
  canonical order `EXIG.md` describes. The XML form `exi exig` prints serves as the text
  form. `.exig` is EXI 1.2 work (a third edition: the wire format does not change, so
  not 2.0). Arc's proposal: the header's `schemaId` becomes `grammar`, holding the
  `.exig` digest. A file cannot name itself, so `.exig` has no `schemaId` attribute.
- HTML profile: permanent profile identifiers in place of `urn:libexi:`; typed
  attributes in profile version 2 (`width`, `tabindex`); registering the `schema`
  parameter of `application/exi`.
- XMPP: proposing grammars instead of schemas in XEP-0322 configurations.

### Not designed yet

These have not been discussed in depth. Ask Arc before starting any of them.

- Standard library integration as `xml.parsers.exi`. The standalone `exi` bindings use Rust and the CPython C API.
- MicroPython bindings.
- Lua bindings.
- nodetree (layer 3) on top of layer 2. nodetree is a separate project.
- Possible later library: XSLT 4, XPath 4 and XQuery 4 on top of libexi.

## Outside this repository

- Arc's design drafts are never added to the repo, and nothing here depends on them.
  Whatever the code relies on is written in this file, `EXIG.md` or the module docs.
- The XEP-0322 revision is a separate `xep-0322.xml` (draft 0.7.0). Keep XEP work out of
  this repo.
- Arc is also writing a separate XEP to negotiate compression in XMPP.
