# Changelog

Each release lists what changed for users of the Rust crate and the C
ABI. Versions follow [Semantic Versioning]; before
1.0, a minor version may break the API or the ABI.

[Semantic Versioning]: https://semver.org/

## 0.8.0

### Added

- EXI 2 (preview): grammar files of EXIG 2, which kilo writes.
  `Representation` has `Number`, `Pieces` and `Union`: decimals as one
  integer, text in typed pieces, and an ordered choice of types. With
  `tokens`, the texts between pieces tell where values of any type end.
  `GrammarSet::from_exig` and `to_exig` read and write such files with
  the feature `exi2`. Files that need none of these stay EXIG 1, with
  the same octets and digests.
- EXI 2 (preview): `exi2::Seed` holds names and values that documents
  start with. Both ends of a connection keep the same one, through
  `StreamWriter::seed_mut` and `StreamReader::seed_mut`, so small
  messages can use strings of earlier messages.
- EXI 2 (preview): `Representation::Sensitive` marks string and binary
  values that the string tables never hold, and that are sent masked
  with a key used once. `set_sensitive_key` of `StreamWriter` and
  `StreamReader` takes the first. Grammars with them are written as a
  new draft of EXIG, `urn:exig:draft-4`; other files do not change.
  In an XML Schema, `sensitive="true"` of that namespace marks an
  `xs:simpleType`.
- `grammar::exig::grammars_of` gives the grammars that read an `.exig`
  file as a document. `exi exig` prints files of EXIG 2.

### Changed

- `Reader::reset` and `Writer::reset` keep the memory of small string
  tables, also between the documents of an EXI 2 stream. Small messages
  take 4 to 12 % less time.
- `Writer::write_tag` no longer copies and sorts the attributes in
  strict mode: 9 to 22 % less time for XMPP stanzas. An attribute the
  grammar refuses now poisons the writer there too.
- In strict mode, attributes given one at a time are looked up and
  converted once: 8 to 10 % less time for XMPP stanzas.
- The writer finds each production of a strict grammar once, writes the
  start of an element at once, and keeps the attributes that wait for
  their order in memory it uses again: about 10 % less time for XMPP
  stanzas. The sink gets the start of an element with its event, where
  it came with the event after the start tag.
- Streams without a schema look each name up less often: 4 to 6 % less
  time to write XMPP stanzas.
- `from_exig` refuses a file whose `schemaId` names another draft of
  EXIG (`ErrorKind::Unsupported`), and simple types that refer to each
  other in a circle or nest more than 66 deep (`ErrorKind::Schema`).

### Fixed

- `Writer::write_tag` wrote `xsi:type` twice when an EXI Profile capped
  the grammars and the tag had one.

### Security

- Names and values chosen to collide could make each lookup in the
  string tables search a long list: a document of 950 KB took ten times
  as long to read. With `std`, the tables and the whole-document XML
  reader now use SipHash with a random key. Without `std` there is no
  source of randomness, so set `Limits` and `GlobalConfig` for hostile
  input.

## 0.7.0 (2026-12-29)

The C ABI is still 0.14.

### Added

- `exi encode --exi2` writes EXI 2 streams (preview): one or more
  documents and the grammar they share, learned from them or given with
  `-s`. `exi decode` and `exi info` read them. It needs the `exi2`
  feature, and `dom` to learn.
- `include/exi2.h`: EXI 2 streams from C (preview), with the features
  `capi` and `exi2`. It changes with the draft, without a new ABI
  version. The C ABI is still 0.14.
- `exi2::StreamReader::buffer` and `commit`, as `Reader` has.
- `exi2::StreamWriter` uses its writer again for the next document with
  the same configuration: 4 to 9 % faster for small messages.
  `DocumentConfig` is `PartialEq`.

### Changed

- C readers and writers that share an `exi_strings` attach each grammar
  set to it once. With the XHTML5 grammars, a new reader takes 0.5 µs in
  place of 28 µs.

### Fixed

- `GrammarSet::from_exig`, and Rust from `compile_to_rust`, keep the
  state after the attributes of a type with `xs:anyAttribute`. Without
  it, undeclared content in such a start tag was coded with the wrong
  event codes in streams that are not strict. The octets of `.exig`
  files stay the same, except where a type's states are all written out
  and the file had left that state out or numbered it too late.
  Make the Rust again for a schema with `xs:anyAttribute`.
- The XSD compiler counts each namespace a wildcard lists toward its
  work limit. A small schema with many long lists took minutes or ran out
  of memory; it fails with `ErrorKind::Limit`.

## 0.6.0 (2026-12-28)

The C ABI is still 0.14.

### Added

- `GrammarSet::type_content`, `type_base` and `type_simple` say what
  elements of a type contain, what it derives from, and whether it is a
  simple type.
- `ValidationResult` has the type ids of elements and attributes, also
  of those whose type has no name. `element_types` and `attribute_types`
  still have the names.
- The `whiteSpace` facet of schema types. Canonical EXI writes text in
  the form its type gives it, as the W3C text asks, and validation checks
  that form: `" ab "` is an `xs:token` of length 2, and no longer matches
  the `xs:string` enumeration `ab`. `GrammarSet::check_simple_value`
  returns the text in that form. Other streams keep text as given.
  `.exig` files keep the facet, and `GrammarBuilder::white_space` sets
  it.
- `OwnedName::from_static`, a `const` name of constant strings.
- XML 1.1. The reader takes documents that declare it (they were
  `ErrorKind::Unsupported`), and `XmlWriterConfig::xml_1_1` writes it.
  Trees can take a prefix's binding away: `declare_ns` with a prefix and
  `""` was an error. `chars::is_char_1_1` and `chars::is_restricted_char`
  are its character classes.
- A preview of EXI 2 in the module `exi2` (feature `exi2`, off by
  default). `exi2::StreamReader` and `StreamWriter` read and write
  streams of numbered grammars and documents, also with elements embedded
  that have a grammar of their own. The format is a draft and will
  change.
- `XmlReader::is_xml_1_1`.
- XSD 1.1. The compiler takes open content, larger `xs:all` groups,
  default attributes, `targetNamespace` on local declarations, several
  substitution groups, `xs:override` (it was
  `ErrorKind::Unsupported`), the `vc:` attributes and the five new
  built-in types. Validation checks `explicitTimezone`. Assertions and
  type alternatives need XPath: they are read and not checked. The
  `exi::xsd` module has the table.

### Changed

- The `.exig` format: `string` and `enumeration` can have `whiteSpace`.
  Files with such types, other than the built-in ones, have to be made
  again from the XSD, and their digests change.
- `.exig` files are smaller when a named type derives from a built-in
  type such as `xs:date`: 42 bytes in place of 598 for a schema of one
  such type. The files listed all the built-in types. Their digests
  change. Old files are still read.
- The digest of a schema no longer depends on the order it declares
  elements that cannot appear, such as those with `maxOccurs="0"`.
- `compile_to_rust` and `GrammarSet::to_rust` give constant tables, which
  a device keeps in flash. Getting the grammars allocates nothing: a
  small sensor grammar took 1,891 allocations and 48 KB. Make the Rust
  again with this version, as a build script does.
- `Representation::String` and `Representation::Enumeration` hold
  `Cow<'static, _>` in place of `Box`.
- Schemas are read as XSD version 1.1. An element with
  `vc:maxVersion="1.1"` is left out.
- XML 1.0 output leaves out a declaration that takes a prefix's binding
  away, which XML 1.0 does not allow. It wrote `xmlns:p=""`.

### Fixed

- `Validator` takes an enumerated `xs:QName` or `xs:NOTATION` value whose
  prefix is not the schema's.
- Elements may have the prefix `xml`, as in `<xml:b/>`. The tree refused
  them.
- An enumeration can hold values with space at the ends or runs of
  spaces.
- `Validator` checks an element without a declaration against the type
  its `xsi:type` names. It accepted any content there,
  and any text as `xsi:type` or `xsi:nil`.
- `json` refuses a number with more than 134 digits on one side of the
  point (`ErrorKind::Limit`). `json::from_exi` could not read the stream.
- A schema `pattern` with thousands of nested groups overflowed the
  stack. One nested more than 100 deep gets no restricted character set.
- `Document::content`, `copy`, `import` and `try_clone` take trees of
  any depth. A very deep one overflowed the stack.
- The XSD compiler reads `nillable="1"` and `mixed="1"` as true. An
  extension that only adds attributes keeps mixed content, and an
  extension of `xs:anyType` keeps its content.
- With overflow checks on, an integer type whose bounds reach the limits
  of 128 bits panicked.
- `Validator` checks the facets of a `simpleContent` restriction, bounds
  of integers beyond 128 bits, the days of each month, and the forms of
  names, `xs:QName` and `xs:language`. It takes `01` for the enumerated
  integer `1`.
- Times such as `10:00:00.` and time zones beyond 14:00 are refused as
  typed values.
- `exiHasNsProp`, `exiGetNsProp` and `exiNameLookup` find nothing for a
  namespace that is not UTF-8. They looked in no namespace.
- A small `.exig` file with thousands of optional attributes or a long
  chain of derived types could take gigabytes or hours. Reading it fails
  with `ErrorKind::Limit`. Grammars with many elements in one state, or
  many derived types, build faster.
- An HTML page with thousands of nested elements overflowed the stack.
  So did the digest of a schema with a very long chain of types.
- The XSD compiler overflowed the stack on a long chain of groups or
  derived types. It fails with `ErrorKind::Limit` past 128.
- `XmlReader` counts namespace declarations toward `max_attributes`, as
  documented, and attribute defaults much longer than their tag toward
  `max_expanded_bytes`. A DTD with thousands of declarations no longer
  takes seconds to read.
- `Decimal::from_scaled` takes any number of fraction digits. It
  panicked with 20 or more.

## 0.5.0 (2026-12-26)

The C ABI is still 0.14.

### Fixed

- `Document::parse_exi` and `Document::parse_wire` read streams longer
  than 4 KiB. They failed with `ErrorKind::Truncated`.
- `Validator` checks length, range and enumeration facets, the members
  of a union, the items of a list, and the form of `xs:duration`. It can
  refuse documents that 0.4 accepted.
- `Document::validate` takes trees of any depth. A very deep one could
  overflow the stack.
- `xs:decimal` values of any size are read and written, as
  `Value::BigDecimal`. A part beyond 64 bits, or more than 19 fraction
  digits, was refused.
- `GrammarSet::to_exig` saves a type with a state of only attribute
  wildcards. It failed with `ErrorKind::Unencodable`.

### Added

- `json` (feature `json`): W3C EXI for JSON, with `json::to_exi`,
  `json::from_exi` and `JsonWriter`. `exi encode` and `exi decode` take
  `--json`. Numbers keep every digit. Those with more than an EXI Float
  holds are written as Integer or Decimal, which EXIficient for JSON
  1.0.4 does not read.
- `ExiProfile` (feature `profile`): the W3C EXI Profile. It limits the
  built-in grammars and productions a stream learns, and turns local
  value partitions off, so a device can bound its memory. EXI 1.0
  readers without it can read the streams.
- `GrammarSet::substitutes` and `has_substitutes`, for substitution
  groups, and `simple_name`, `simple_base`, `simple_list_item` and
  `simple_union_members`, for simple types.
- The XML reader accepts `encoding="US-ASCII"`.

## 0.4.0 (2026-12-23)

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
- `validate`: `Validator` checks events against a schema without
  encoding them; `Document::validate` and `validate_node` check a tree.
- `grammar::GrammarRegistry`: finds the grammars a stream names by its
  `schemaId`.
- `Document::to_exi`, `parse_exi`, `parse_wire`, `try_clone`,
  `attribute_str` and `set_attributes`.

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
- Validation does not check `pattern` facets, nor `unique`, `key` and
  `keyref`. `.exig` files do not keep length and range facets, unions or
  substitution groups, so grammars loaded from them check less than
  those compiled from the XSD.
