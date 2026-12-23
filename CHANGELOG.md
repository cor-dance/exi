# Changelog

Each release lists what changed for users of the Rust crate and the C
ABI. Versions follow [Semantic Versioning]; before
1.0, a minor version may break the API or the ABI.

[Semantic Versioning]: https://semver.org/

## 0.4.0

The C ABI is 0.14.

### Breaking

- `.exig` files now hold a schema's global attribute declarations, so
  0.3 and 0.4 cannot read each other's files: compile them again. Every grammar digest changes with the format, and so do
  the `schemaId` of streams that name a grammar by its digest and that
  of the XHTML5 profile.
- The Python bindings moved to [pyexi]. The `python` feature is gone.

[pyexi]: https://github.com/cor-dance/pyexi

### Fixed

- **Wrong values without an error.** In pre-compressed streams fed in
  pieces, a list of strings cut by the end of a piece
  added its first items to the string tables twice, and later values
  read as other strings. Every release before this one is affected.
- With overflow checks on, a decimal or a time with a 20-digit fraction
  panicked. It is refused.
- Canonical EXI leaves out an empty list or other empty value, as it
  does empty text.
- Grammars read from `.exig` type the attributes a wildcard matches as
  the schema's own grammars do.

### Added

- `schemaId ""`, the XML Schema built-in types alone:
  `GrammarSet::builtin_types`, `exi_grammar_set_builtin_types` in C.
- `grammar::OwnedGrammars`: grammars with the set and string pool they
  borrow, in one value.
- `DynWriter` and `xml::DynXmlWriter`: writers over a boxed sink,
  compiled in this crate instead of in each crate that uses them.
  `Box<S>` is a `Sink`.
- `chars`: XML character classes, names and escaping.
- `lexical`: parsers for typed values given as text. They tell text
  that is no value of the type from a value too large to hold.
- The XML reader reads ISO-8859-1 and windows-1252, and with
  `XmlConfig::ignore_declared_encoding`, input the caller has decoded.
- With `XmlWriterConfig::fragment`, `XmlWriter` takes text at the top
  level.
- `Document::import` copies document type declarations.

## 0.3.0 (2026-12-21)

### Breaking

- The options document codes `schemaId` as EXI Appendix C does. Headers
  with a `schemaId` that 0.2 wrote do not read in 0.3.
- Elements a content model names in two places are numbered by each
  place (EXI §8.5.4.3), which changes their event codes.

### Fixed

- `xsi:type` uses the type it names in strict streams too, members of a
  union included.
- Attributes a wildcard matches take the type of their global
  declaration.
- Self-contained elements nested on one element close together.

### Added

- Element fragment grammars, for names a schema declares twice.
- `selfContained` in schema-informed streams that are not strict.
- The XSD compiler reads the schema for schemas, `XMLSchema.xsd`.

W3C EXI interoperability cases: 3,061 of 3,172 encodings pass, 35
differ for the reasons in `tests/w3c-known.tsv`, and 76 need datatype
representation maps.

## 0.2.0 (2026-12-21)

### Changed

libexi now follows the W3C text where EXIficient departs from it. The
reader still takes what EXIficient writes.

- Compressed streams have no empty DEFLATE streams (EXI §9.3).
- `xsi:nil="false"` is kept in schema-informed streams.
- Hour 24 is kept, except in Canonical EXI.
- A strict stream with `Preserve.lexicalValues` writes `xsi:type` as a
  String (EXI §7).

### Fixed

- Frames larger than the reader's buffer are read, and frames after the
  end of the document are dropped. The reader asked for input forever.
- Moving a DOM element whose namespace conflicts repairs the whole
  subtree. Nodes could point to freed declarations.

## 0.1.0 (2026-12-21)

The first release: EXI 1.0 streams in every coding, schema-less or
schema-informed, and Canonical EXI; an XSD compiler, `.exig` grammar
files and schemas learned from examples; XML 1.0 and HTML input and
output; a document tree modeled on libxml2's; the C ABI and the `exi`
command-line tool.

## Not supported

- Datatype representation maps and user meta-data in the options
  document (`ErrorKind::Unsupported`).
- The `whiteSpace` facet of schema types is not applied.
- XML 1.1.
