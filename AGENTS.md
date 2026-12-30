# AGENTS.md

This file is for LLM agents working on this repository. It covers how Arc
works, how the code is laid out, how to build and test it, the decisions already made, and what is unfinished. This was added by Claude Code with advice for itself and other LLMs for efficiency.

## The project

- `exi` is a W3C EXI 1.0 implementation in Rust with a C ABI.
- Hosted publicly at https://github.com/cor-dance/exi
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
| `src/engine/wire/` | Coding events and values: `decode.rs` events, `values.rs` reading values, `prepare.rs` and `typed.rs` checking values before writing, `emit.rs` writing them, `exig2.rs` the types of EXIG 2 (with `exi2`), `charset.rs` restricted character sets |
| `src/reader/`, `src/writer/` | EXI streams. In each, `setup.rs` holds the stream type, construction and reset, and `config.rs` its configuration |
| `src/reader/` | `pull.rs` is `next`, `skip_element` and `EventSource`. `sequence.rs` how streams follow each other. `input.rs` feeds the ring and tracks frame boundaries. `delivery.rs` returns or queues events for `next`, `bulk.rs` implements `decode_all` and `drain`, `decode.rs` reads headers and events, `session.rs` applies productions and resolves names, `blocks.rs` reads compressed blocks, `no_blocks.rs` stands in for it without `compression` |
| `src/writer/` | `body.rs` dispatches events, `canonical.rs` handles text and `xml:space`, `tag.rs` accepts complete start tags, `attributes.rs` writes pending tags, `wire.rs` writes codes, names and values, `output.rs` handles the sink and frames, `deviations.rs` counts schema deviations, `setup.rs` also holds the event trait, `dynamic.rs` is the writer over any sink, compiled here once |
| `src/canonical.rs` | Canonical EXI rules, value normalization, EXIficient differences |
| `src/grammar/` | Built-in grammars (`builtin.rs`), schema-informed grammars (`informed.rs`: the builder; `informed/`: building, checks, minimizing, fragment grammars, the built form) and the code-table cache. `fixed.rs` is what generated Rust is written in. `owned.rs` keeps grammars with their string pool. `registry.rs` finds the grammars a stream's `schemaId` names. `components.rs` turns schema components into grammars for both the XSD compiler and `dom::learn` |
| `src/grammar/exig/` | `.exig` files: `model.rs` and `walk.rs` (canonical order), `draft.rs` (EXIG 1 or 2), `shape.rs`, `doc.rs` (the document form), `encode.rs` and `decode.rs` (model to document and back), `write.rs` and `read.rs` (EXI), `rust.rs` (generated source) |
| `src/strings/` | Global string pool. `global.rs` holds the four tables, `kinds.rs` the kinds of string and their ids, `table.rs` is one table, `held.rs` a counted reference, `pending.rs` strings built in pieces. `arena.rs` holds the bytes, `inner/` the entries and index (`index.rs` finding, `add.rs` adding, `pieces.rs` strings built in pieces, `refs.rs` references and freeing), `freed.rs` the free lists |
| `src/tables/` | Per-stream string tables: `session.rs` the tables of one stream, `rules.rs` the options for value partitions, `initial.rs` the entries a stream starts with, `names.rs`, `values.rs`, `partitions.rs` what they share, `cache.rs` names lately looked up |
| `src/lexical.rs` | Parsers for the lexical forms of typed values (public) |
| `src/chars.rs` | XML character classes, names and escaping (public) |
| `src/xml/` | XML 1.0 and 1.1 text. `reader/` handles streaming input, parsing and event delivery. `whole.rs` and `whole/` read whole documents for the DOM and `visit`. `writer/tag.rs` writes start tags and namespaces. `scan.rs` holds the SSE2/SWAR byte scanners. libexi has its own parser on purpose |
| `src/xsd/` | XSD 1.0 and 1.1 compiler (feature `xsd`) |
| `src/validate.rs` | Validation of events and trees against schema grammars, without encoding |
| `src/exi2/`, `exi2.rs` in `src/reader/` and `src/writer/`, `embed.rs` in `src/engine/` and `src/tables/` | EXI 2 preview (feature `exi2`): the module docs, grammar files and configuration; the stream reader and writer; embedded fragments |
| `src/json/` | W3C EXI for JSON (feature `json`): `grammar.rs` the schema's grammars, `parse.rs` JSON text to events, `writer.rs` events to JSON text |
| `src/html/` | HTML pipeline and the XHTML5 profile (features `html`, `html5ever`, `xhtml5`) |
| `src/dom/` | Layer 2 document tree (feature `dom`). `mod.rs` holds the document; `node.rs` ids; `create.rs`, `edit.rs`, `content.rs`, `copy.rs`, `adopt.rs`, `names.rs`, `attr.rs`, `tree.rs`, `path.rs` operations; `ns.rs` and `repair.rs` namespaces; `builder.rs`, `insert.rs`, `events.rs`, `io.rs`, `options.rs` input and output; `parse.rs` XML text straight into a tree |
| `src/dom/learn.rs`, `src/dom/learn/` | Schemas learned from example trees (with `xml`): `observe.rs`, `stats.rs`, then `plan.rs`, `decls.rs`, then `xsd.rs` and `build.rs` |
| `src/dom/raw.rs`, `src/dom/arena.rs`, `src/dom/slots.rs`, `src/dom/links.rs`, `src/dom/held.rs` | C structs and the memory behind them |
| `src/capi/` | C ABI (feature `capi`). `mod.rs` defines layouts and re-exports the stream API. `imp/` holds config, event and handle conversions. `dom.rs` and `dom/` expose the libxml2-style C DOM, `exi2.rs` EXI 2 streams (with `exi2`) |
| `src/cli/` | The `exi` command-line tool. `main.rs` holds the usage text and dispatch, `args.rs` the arguments, and one file per command: `encode.rs`, `decode.rs`, `info.rs` (also `features`), `schema.rs` (`compile`, `learn`, `exig`, `digest`), `html.rs`, `xhtml5.rs` and `exi2.rs` (`--exi2`) |
| `include/` | Hand-written `exi.h`, `exi2.h`, `exi_dom.h` and `exi_libxml_compat.h` |
| `schemas/` | `exig-1.xsd`, `exig-2.xsd` (kilo's) with its `.exig`, `exi4json.xsd`, `xhtml5-1.xsd`, `xhtml5-1.exig` |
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
| `html`, `html5ever`, `xhtml5` | HTML input, HTML text parsing, XHTML5 profile grammars |
| `json` | W3C EXI for JSON |
| `profile` | W3C EXI Profile: `ExiProfile` limits learned grammars, productions and local value partitions. The limits are in `src/engine/state.rs` and `moves.rs` |
| `exi2` | EXI 2 preview (implies `exig` and `bit-packed`). The wire is a draft: `EXI2-WIRE.md` in `exi2-testsuite`, and kilo is the other implementation |
| `capi` | C ABI (implies `std`, `xml`, `dom`, `exig`) |

## Build and test

```sh
cargo test                      # default features
cargo test --all-features       # everything
cargo build --lib --no-default-features   # the no_std + alloc engine
cargo doc --all-features --no-deps        # must pass: broken and private doc links are errors
```

After changing the version in `Cargo.toml`, update the lock files in `fuzz/` and
`tests/wasm/` too (`cargo update -p exi`), or CI fails.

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
  `src/grammar/exig_tables.rs` from `schemas/exig-1.xsd`. With `--test exig_rust` it
  rewrites `tests/support/fixed_tables.rs`. Do both after changing `src/grammar/fixed.rs`,
  `exig/rust.rs` or the built form of a schema.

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

`fixtures/exi2-stream/kilo.tsv` holds EXI 2 streams that kilo wrote, and
`tests/exi2_stream.rs` compares libexi with them octet for octet. `make.py` beside it
writes them again with the kilo in `KILO_DIR`.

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
  it to `SPEC-ISSUES.md` for a later edition of EXI.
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
cargo bench --bench exi2 --features dom,exi2 [-- --quick | chat]   # small messages on one connection
cargo bench --bench exi2 --features dom,exi2 -- --grammar FILE.exig DOC.xml ...   # one grammar over your documents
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

The sessions `gen_sessions.py` writes are ignored by git. It writes the same ones each time.

Findings so far (synthetic XMPP data):

- Per stanza, LZ4 adds little. Bit-packing is smaller schema-less and about equal with a
  strict schema.
- Per stanza, zstd with a trained dictionary is smallest: about 18–29 % of the text with
  strict pre-compression. XML text with the same dictionary comes close.
- Session-wide zlib gives 10–22 %.
- EXI 2 with a known grammar takes 27–51 % of the text for small messages (`benches/exi2.rs`),
  about 2 octets a message more than EXI 1 with everything agreed, and 13 fewer than EXI 1
  that names its schema. gzip or zstd on each message alone gives 55–71 %, XML text with a
  zstd dictionary 34–43 %, session-wide zstd 9–20 %. A zstd dictionary over EXI 2 (not in the
  draft) gives 19–30 %.
- One SVG grammar of kilo's (`fixtures/exi2-stream/svg.exig`) over 90 small drawings of
  `exi2-testsuite` takes 53 % of the text; the same grammar with the values as strings, and
  no grammar at all, 65 %. gzip on each drawing gives 35 %. The types cost about twice the
  time to encode, and half as much again to decode.
- For whole documents, pre-compression + LZ4 (7.1 %) beats bit-packing (22.1 %).
- Resetting compression per stanza stops one stanza's content from changing another's
  size. Within a stanza, the compressed length still leaks content (CRIME-style).

## C ABI

- `EXI_ABI_MAJOR` 0, `EXI_ABI_MINOR` 14. Config structs grow only at the end.
- Status codes: `EXI_OK` 0, `EXI_END` 1, `EXI_NEED_INPUT` 2, negative codes one per
  `ErrorKind`.
- Strings are `exi_str { ptr, len }`, UTF-8. Strings libexi returns also end with a NUL
  that `len` does not count.
- `include/exi2.h` is a preview, as EXI 2 is: it changes without a new ABI version.
- `include/exi.h` is written by hand: declarations, defines and types only, no
  generator. Change it with the matching exports in `src/capi/`. `tests/c_api.rs` checks the function
  types, `#define` values, and struct sizes and offsets against the Rust, and compiles
  it as C11 and C++17 with `exi_dom.h`.

## Unfinished work

### In the code

- `datatypeRepresentationMap` and user meta-data in the options document return
  `ErrorKind::Unsupported`.
- The generator for `schemas/xhtml5-1.xsd` (`gen_xhtml5.py`) lives outside the repo.
  Add it, or record how the schema is maintained.
- Fuzzing: the harness is in `fuzz/` (see `fuzz/README.md`). It is continuous
  debugging, not a condition for a release: restart the runs when the code changes.
- XSD 1.1 assertions and type alternatives are not evaluated: they need XPath.
- `xs:redefine` is not supported.
- Validation does not check `pattern` facets or identity constraints. `.exig` files do
  not keep length and range facets, unions or substitution groups.
- The W3C EXI test suite: `tests/w3c.rs` checks 3,172 interoperability encodings.
  35 fail and 76 are skipped (datatype representation maps).
  `tests/w3c-known.tsv` lists each failure with its reason; all are differences
  from EXIficient's 2013 run.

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
- A `GrammarCache` beyond `GrammarRegistry`: a table of every grammar libexi can encode and
  decode, so a server can convert between grammars quickly.
- Built-in grammar for XSD documents (`bootstrap`), so schemas sent as EXI can be read.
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
  form. `.exig` 1 stays the way to share grammars for EXI 1.0, as a separate file. An
  EXI 2 file will refer to `.exig` 2 grammars or hold them itself. libexi maintains the
  EXI 1.0 wire format and will mainly support EXI 2's, which is not designed yet. Arc's
  proposal: the header's `schemaId` becomes `grammar`, holding the `.exig` digest. A file
  cannot name itself, so `.exig` has no `schemaId` attribute.
- HTML profile: permanent profile identifiers in place of `urn:libexi:`; typed
  attributes in profile version 2 (`width`, `tabindex`); registering the `schema`
  parameter of `application/exi`.
- XMPP: proposing grammars instead of schemas in XEP-0322 configurations.

### Not designed yet

These have not been discussed in depth. Ask Arc before starting any of them.

- Standard library integration as `xml.parsers.exi`. The bindings live in pyexi and use Rust and the CPython C API.
- MicroPython bindings.
- Lua bindings.
- nodetree (layer 3) on top of layer 2. nodetree is a separate project.
- Possible later library: XSLT 4, XPath 4 and XQuery 4 on top of libexi.

## Outside this repository

- The Python bindings (`import exi`) are in https://github.com/cor-dance/pyexi. They use
  only the public API of this crate.
- Arc's design drafts are never added to the repo, and nothing here depends on them.
  Whatever the code relies on is written in this file, `EXIG.md` or the module docs.
- The XEP-0322 revision is a separate `xep-0322.xml` (draft 0.7.0). Keep XEP work out of
  this repo.
- Arc is also writing a separate XEP to negotiate compression in XMPP.
