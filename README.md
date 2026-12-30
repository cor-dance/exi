<p align="center"><img src="https://raw.githubusercontent.com/cor-dance/exi/main/assets/exi-logo.svg" alt="exi" width="480"></p>

# exi

exi is an implementation of the W3C [Efficient XML Interchange (EXI) 1.0](https://www.w3.org/TR/exi/)
format in Rust, with a C ABI. EXI is a compact binary form of XML: any XML document can
be sent as EXI and turned back into XML with the same elements, attributes and text.
[What a round trip keeps](#what-a-round-trip-keeps) depends on the options chosen.

## What it does

- Reads and writes EXI 1.0 streams: bit-packed, byte-aligned, pre-compression and
  compression (DEFLATE), with or without schemas, strict or not.
- Canonical EXI, fragments, self-contained elements, and string tables shared across
  sessions.
- Compiles XML Schema (XSD) 1.0 and 1.1 into EXI grammars, and learns schemas from example
  documents.
- Saves compiled grammars as `.exig` files, so a device can load grammars without an XSD
  compiler.
- Checks documents against a schema (`exi::validate`).
- Turns HTML pages into EXI and back, including an XHTML5 profile.
- Turns JSON into EXI and back, as W3C [EXI for JSON](https://www.w3.org/TR/exi-for-json/)
  describes.
- Limits the memory a stream needs, with the W3C
  [EXI Profile](https://www.w3.org/TR/exi-profile/).
- Gives a document tree modeled on libxml2's, also in C.
- Has an `exi` command-line tool.

The engine is `no_std` with `alloc`, so it builds for small devices. XHTML5 with inline
SVG and XMPP streams are its main uses.

Interoperability with [EXIficient](https://github.com/EXIficient/exificient) is tested
against reference files EXIficient wrote. Where EXIficient differs from the W3C text, exi
follows the text, and still reads what EXIficient writes where that is safe.

## What a round trip keeps

Elements, attributes and text survive. EXI's fidelity options decide the rest;
`exi encode -p` names them.

| Part of the document | Without the option | Option |
|---|---|---|
| Comments | dropped | `Preserve.comments` (`-p comments`) |
| Processing instructions | dropped | `Preserve.pis` (`-p pis`) |
| DOCTYPE | dropped | `Preserve.dtd` (`-p dtd`) |
| Namespace prefixes | names keep their namespace; the decoder picks prefixes | `Preserve.prefixes` (`-p prefixes`) |
| Typed values, with a schema | the value in its standard form: `007` reads back as `7`, `3.50` as `3.5`, `1` as `true` | `Preserve.lexicalValues` (`-p lexical`) |

Never kept: the XML declaration, CDATA sections, character and entity references (their
text is kept), and whitespace inside tags.

With a schema, attributes come back sorted by name. A strict stream also drops
whitespace-only text between elements, and refuses content the schema does not declare
(`--non-strict` encodes it).

Some EXI options are not supported yet; [CHANGELOG.md](CHANGELOG.md) lists them.

## What the application is responsible for

libexi reads and writes bytes in memory. It never touches the network, so these are
left to the program that uses it:

- **Input sources.** libexi never opens a socket, file or URL. The XML reader does not
  fetch external entities or the external subset, and the XSD compiler reads only the
  documents given to it with `XsdCompiler::document`.
- **Time.** There are no timeouts. A peer that sends slowly, or never ends a document,
  keeps a reader and its buffered input. An EXI event cut into pieces is decoded again
  from its start as each piece arrives, so a long value sent a few bytes at a time also
  costs CPU time that grows with the square of its length. Limit the time per document
  or stanza, or require a minimum rate, and drop the connection, not just the stream.
- **Size.** [`Limits`](src/limits.rs) bound one stream: depth, attributes, value
  lengths, string tables, inflated blocks and expanded entities. The defaults suit a
  server; `Limits::device()` suits small devices. The total per connection and the
  number of connections are the application's to limit.
- **Errors.** A reader or writer that fails on a limit or a bad stream cannot go on.
  Drop it, and on a connection start a new stream.
- **Compression and secrets.** The compressed length of a stream reveals something of
  its content (as in CRIME). Do not compress data a peer controls together with secrets
  in one stream.
- **Schemas.** Encoding with a schema does not validate. A stream that is not strict
  carries content the schema does not declare. To check a document, use
  `exi::validate::Validator` or `Document::validate`. They do not check `pattern`
  facets, `unique`, `key` or `keyref`. Grammars loaded from `.exig` check less than
  those compiled from the XSD: the files do not keep every facet. A schema from a peer
  is untrusted input: compile it with limits.
- **Text.** Strings are UTF-8. Convert other encodings first.
- **C strings.** Strings given to the C API are UTF-8 and end at their first NUL, even
  inside a character or within a length given with them. Invalid UTF-8 is refused.
  Strings the C DOM returns are freed with `exiFree`.

## The `exi` tool

```sh
cargo build --release --features dom,xsd,xhtml5,html5ever,json,exi2
target/release/exi encode logo.svg -o logo.exi
target/release/exi decode logo.exi
target/release/exi compile schema.xsd -o schema.exig
target/release/exi encode -s schema.exig data.xml -o data.exi
target/release/exi learn data.xml -d xsd -o learned.exig
target/release/exi encode --html --xhtml5 page.html -o page.exi
target/release/exi encode --json data.json -o data.exi
target/release/exi encode --exi2 one.xml two.xml -o both.exi     # EXI 2 preview, with a learned grammar
```

`exi help` lists every command. A command that needs a feature the build lacks says
which one. `exi learn` (feature `dom`) writes the learned XSD documents and their
`.exig`; it replaced `exi infer`, and `exi::dom::learn::Learner` replaced the `infer`
feature. Learning reads document trees, so there is no longer a streaming learner.

## JSON

exi stores JSON as W3C [EXI for JSON](https://www.w3.org/TR/exi-for-json/) (feature
`json`):

```sh
target/release/exi encode --json -c compression --level 9 data.json -o data.exi
target/release/exi decode data.exi
```

It is usually smaller than gzip. These are the 215 valid JSON files of the
[EXI 2 test suite](https://github.com/exi-ng/exi2-testsuite), each encoded on its own.
exi was smaller for 184 of them:

| | Size |
|---|---|
| JSON without whitespace | 67.9 MB |
| `gzip -9` of that | 13.8 MB |
| `exi encode --json -c compression --level 9` | 11.0 MB |

Values, key order and repeated keys are kept. So is every digit of a number: 64-bit ids
and long decimals do not turn into rounded floating point. Only the form of a number can
change: `1.50` comes back as `1.5`. A number with an exponent and more than 19 digits is
refused, and so is one with more than 134 digits on either side of the point. Whitespace
between values is not kept.

In Rust, `exi::json::to_exi` and `from_exi` convert whole texts, and `JsonWriter` takes
events. They need no `std`.

## Python

The CPython bindings, `exi.sax` and `exi.dom`, live in
[pyexi](https://github.com/cor-dance/pyexi).

## As a library

```rust
use exi::grammar::GrammarSet;
use exi::strings::{GlobalConfig, GlobalStrings};
use exi::xml::{XmlConfig, XmlReader, XmlWriter, XmlWriterConfig};
use exi::{Coding, Options, Reader, ReaderConfig, Writer, WriterConfig, transcode};

let strings = GlobalStrings::new(GlobalConfig::new())?;
let set = GrammarSet::schemaless();
let grammars = set.attach(&strings)?;
let xml = r#"<p xmlns="http://www.w3.org/1999/xhtml">a <b>b</b></p>"#;

// XML text to EXI.
let mut text: XmlReader = XmlReader::new(XmlConfig::new(), &grammars);
text.feed(xml.as_bytes());
text.end_input();
let opts = Options::builder().coding(Coding::ByteAligned).build()?;
let mut exi = Writer::new(Vec::new(), WriterConfig::new(opts, &grammars))?;
transcode(&mut text, &mut exi)?;
let bytes = exi.into_sink();

// And back.
let mut r: Reader = Reader::new(ReaderConfig::new(&grammars))?;
r.feed(&bytes);
r.end_input();
let mut out = XmlWriter::new(Vec::new(), XmlWriterConfig::new());
transcode(&mut r, &mut out)?;
assert_eq!(String::from_utf8(out.into_sink()).unwrap(), xml);
```

Readers and writers work on events, like expat or SAX, and take input in pieces of any
size. `cargo doc --all-features --no-deps --open` gives the full documentation; every
public item has an example.

## Features

The defaults are `std`, `xml`, `bit-packed`, `compression` and `exig`.

| Feature | Adds |
|---|---|
| `std` | I/O adapters and conveniences |
| `xml` | XML text reader and writer |
| `bit-packed` | bit-packed bodies |
| `compression` | pre-compression and DEFLATE compression |
| `exig` | load and save grammar files, and generate Rust from them at build time |
| `xsd` | the XML Schema compiler |
| `dom` | the document tree, and schemas learned from example documents |
| `html`, `html5ever`, `xhtml5` | HTML in and out, HTML parsing, the XHTML5 profile |
| `json` | JSON in and out (EXI for JSON) |
| `profile` | the EXI Profile: limits on learned grammars and local string tables |
| `exi2` | a preview of EXI 2: streams of numbered grammars and documents. The format is a draft and will change |
| `capi` | the C ABI (`libexi.so`) |

## Fixed grammar in firmware

Use the host build script in [EXIG.md](EXIG.md#build-a-fixed-grammar-into-firmware)
to turn one `.exig` file into Rust. The firmware can use the generated grammar
with default features disabled, so it can omit the XML and `.exig` loaders.

## C

Build the shared library with the `capi` feature.

```sh
cargo rustc --release --lib --features capi -- --crate-type cdylib
```

On Linux this produces `target/release/libexi.so`. `include/exi.h` declares the
reader, writer and grammar API. `include/exi_dom.h` declares the document tree,
and `include/exi_libxml_compat.h` maps libxml2's tree API onto it. The C ABI is
at version 0.14 and is not frozen.

With the features `capi,exi2`, `include/exi2.h` declares readers and writers for EXI 2
streams. It is a preview: it changes with the draft, without a new ABI version.

## Building and testing

```sh
cargo test                                # default features
cargo test --all-features                 # everything
cargo build --lib --no-default-features   # the no_std engine
```

The [browser suite](tests/wasm/README.md) runs the
[ESP32-C6 reading codec](benches/esp32c6/README.md) in WebAssembly through Playwright.
Run it separately from `cargo test`.

The C tests need a C compiler, and use valgrind and libxml2 when they are installed.
To make the EXIficient reference files again (Java 11 or later):

```sh
fixtures/fetch-exificient.sh
java -cp 'fixtures/jars/*' fixtures/MakeFixtures.java fixtures/manifest.tsv
```

The W3C EXI test suite's interoperability cases run when they have been fetched (git
and unzip):

```sh
fixtures/fetch-w3c.sh
cargo test --all-features --test w3c -- --nocapture
```

## Benchmarks

```sh
cargo bench --features dom,xsd
cargo bench --bench codecs --features dom,xhtml5,html5ever
cargo bench --bench exi2 --features dom,exi2          # small messages, EXI 2 preview
cargo bench --bench exi2 --features dom,exi2 -- --grammar FILE.exig DOC.xml ...   # one grammar, your documents
benches/compare.sh            # against xmllint, gzip, xz, zstd and EXIficient
```

`compare.sh` uses hyperfine for times when it is installed. The XMPP sessions the
`codecs` and `exi2` benches read are made by `python3 benches/xmpp/gen_sessions.py`.

## Status

Under active development. The Rust API and the C ABI are not frozen before 1.0: a minor
version may change either, and [CHANGELOG.md](CHANGELOG.md) lists each change.

All of EXI 1.0 is implemented except datatype representation maps and user meta-data in
the options document. Tests run against the W3C EXI test suite and files EXIficient
wrote, and the readers of XML, EXI, `.exig`, XSD and JSON are fuzzed.

XML text parses into a tree within 5% of libxml2's speed; its SAX reader is faster than
exi's. Next is the speed of decoding, XHTML5 above all.

## License

exi is available under either the [Apache License 2.0](LICENSE-APACHE) or the
[MIT license](LICENSE-MIT), at your choice.
