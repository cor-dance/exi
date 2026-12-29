# Fuzzing libexi

Fuzz targets for `cargo fuzz` (libFuzzer, nightly Rust). Fuzzing is
continuous debugging: restart the runs when the code changes.

```sh
cargo install cargo-fuzz                # once
fuzz/seed.sh                            # from the repository root
cd fuzz
cargo +nightly fuzz run exi -- -max_total_time=3600 -rss_limit_mb=2048 -timeout=10
```

`seed.sh` fills `corpus/<target>` from `fixtures/` and, when it is there,
`fixtures/w3c`. The corpus and `artifacts/` are not in git. To replay a
failure, give its file instead of the options:
`cargo +nightly fuzz run exi artifacts/exi/crash-…`.

Leave out `-O`: it is faster, but turns off overflow checks and debug
assertions, and so hides bugs that panic in a debug build.

Every target must fail cleanly on bad input: an error, never a panic, a
hang or memory growth past the limit. Each also checks that two ways of
doing the same thing agree:

| Target | Input | Checks |
|---|---|---|
| `xml` | flags byte, XML text | `visit` and `next` give the same events, error and final position; input in pieces of 1 to 64 bytes gives the same events |
| `exi` | flags byte, EXI stream | schema-less or `fixtures/input/complex.exig` strict; `next`, `transcode` (the reader's `drain`) and `decode_all` agree, fed in pieces of 1 to 32 bytes, and in at most about 64 pieces (slow peers are the application's to drop) |
| `exig` | `.exig` file | what loads saves and loads again to the same digest and bytes |
| `xsd` | XSD document | what compiles survives the `.exig` round trip |
| `roundtrip` | flags byte, XML text | tree to schema-less EXI in each coding and back keeps elements, attributes and text |
| `learn` | flags byte, XML text | a learned schema compiles to the same digest as its grammars, and encodes its example strictly with the same content |
| `cdom` | XML text, NUL, calls | the C DOM used as a C program uses it: calls chosen by the input make, move, copy, change and free nodes, attributes and namespaces in two documents, each within its contract; the XML text written at the end reads back to the same tree. `CDOM_TRACE=1` prints the calls when replaying |
| `csax` | five config bytes, then EXI or XML text | the C reader: `exi_reader_next`, and the handlers of `exi_reader_run` on a reader that was reset, give the same events and end in any pieces; a handler that stops the run stops it there; `exi_reader_skip_element` leaves out only the rest of the element |
| `cexi` | config bytes, calls | the C writer: calls in any order, with good and bad arguments; a finished document reads back with what it was given, and its events given to a second writer read the same; also as frames and as streams back to back. `CEXI_TRACE=1` prints the calls when replaying |
| `json` | flags byte, JSON text or an EXI stream | what converts reads back, and another round gives the same text |
| `validate` | flags byte, XML text | `Document::validate` and `Validator` agree; a strict stream holds every document that is valid. Comments and PIs are not kept: a strict stream refuses a typed value cut in two by one |
| `profile` | flags byte, limits byte, XML text or an EXI stream | a stream within the EXI Profile's limits keeps the content, and a reader without the profile reads the same; `next` and `decode_all` agree on any stream |
| `exi2` | flags byte, XML text or an EXI 2 stream | a document written with and without embedded elements reads back with its content, in any pieces; any stream gives the same events and end in any pieces |
| `cexi2` | an EXI 2 stream, or config bytes and calls | EXI 2 through the C API: any stream gives the same events and end in any pieces; writer calls in any order, with good and bad arguments: each finished document reads back with what was accepted, also after others were refused or taken back. `CEXI2_TRACE=1` prints the calls when replaying |

The first byte of the targets with flags chooses the options: the
XML reader's reporting, the schema, the size of the pieces, the coding,
or `Fit`.

`learn` skips documents that contain comments, PIs, a DTD or `xsi:`
attributes other than `xsi:nil="true"`. Strict streams cannot carry the
first three. The learner does not learn `xsi:type`, so a cast to a type
outside the learned one is refused. With lexical values the writer
keeps `xsi:nil="false"`, which needs a nillable element. It also skips
inputs over 16 KB: a learned sequence of k optional elements has an EXI
grammar of about k²/2 productions.

Both C targets choose the options, limits, string tables and grammars
too. `cexi` does not read back XML text with an attribute twice, a
declaration given as an attribute, a URI XML cannot hold, or no element:
the XML writer writes those as given. Nor frames that hold other than one element, which the
reader refuses.

The C DOM is fuzzed through the Rust tree it wraps; the C tests run
under valgrind (`tests/c_dom.rs`).
