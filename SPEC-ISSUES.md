# Specification issues

Points where EXI 1.0 (Second Edition) or Canonical EXI 1.0 is unclear, silent, or
contradicts itself, found while writing libexi. Each says what the text says, what libexi
does, and what a later edition could say. They are collected for the third edition of
EXI, the one that adds `.exig` (`EXIG.md`).

Where EXIficient departs from text that is clear, the entry is in
`fixtures/spec-differences.tsv`, not here.

## Canonical EXI

### `utcTime` on date kinds other than `dateTime`

C14N §4.5.5 says "Date-Time values must be represented using Coordinated Universal
Time" and gives example D-5 for a `dateTime`. It does not say whether `date`,
`gYearMonth`, `gYear`, `gMonthDay`, `gDay`, `gMonth` and `time` with a time zone are
converted, or how. Converting a `date` can move
it to another day; a `gDay` has no month to move into.

libexi (`src/canonical.rs`): converts every kind with a time zone, with the midnight
rule, and leaves `gDay` and `gMonth` unchanged.

Proposal: list the kinds `utcTime` applies to, and give an example for `date`.

## EXI 1.0

### List items of type String and the string table

§7.1.11 says each list value "is encoded according to its type". §7.3 lists the items
coded with a string table, values among them, and does not say whether a String list
item is one.

libexi (`src/coding/datatypes.rs`): a String item goes through the string table like a
whole value, as EXIficient codes it.

Proposal: say so in §7.1.11.

### `xsi:nil="true"` and the first start tag

§8.5.4.4.1 adds AT(xsi:type) and AT(xsi:nil) to Element_i,0, each returning to
Element_i,0, and says that after `xsi:nil="true"` the contents are evaluated "using the
grammar TypeEmpty". TypeEmpty is defined in §8.5.4.1.3. The text does not say whether
the state after AT(xsi:nil) is still a first start tag, where AT(xsi:type) can follow.
§8.5.4.4.2 forbids both on one element only in strict streams.

libexi (`src/engine/xsi.rs`): TypeEmpty is a first start tag too, as EXIficient codes
it.

Proposal: state it in §8.5.4.4.1.

### `xsi:type` with `Preserve.lexicalValues`

§7 says that with `lexicalValues` "all values are represented as Strings", and Table 7-1
gives QName for "xsi:type attribute values when Preserve.lexicalValues option value is
false". §8.5.4.4.1 assigns xsi:type "the QName datatype representation" with no such
condition.

A String names a type by its prefix, and §6.3 notes that `lexicalValues` with `xsi:type`
calls for preserving prefixes. A strict stream cannot preserve prefixes (§5.4), so it
carries no namespace declarations, and a reader can resolve only a name in no namespace.
EXIficient 1.0.7 resolves the name with the XML's declarations when writing, and cannot
read the stream it wrote when the type is in a namespace.

libexi (`src/engine/xsi.rs`): a String in every stream. In a strict stream a name is
resolved in no namespace. A name that names no type of the schema leaves the element's
grammar as it is, as §8.5.4.4.2 says for every `xsi:type`.

Proposal: add the condition to §8.5.4.4.1, and say how a strict stream names a type in a
namespace, or that it cannot.

### `blockSize` in the options document

EXI §5.4 gives only the default, 1,000,000, when `blockSize` is absent. Only Canonical
EXI §3 says that `blockSize` "MUST be omitted if neither compression nor pre-compress is
present".

libexi (`src/header/options_doc/write.rs`): sends it only with compression and
pre-compression, in every stream; reads it in any stream.

Proposal: say in EXI §5.4 that it has no effect otherwise and need not be sent.

### "The same schema type name" for anonymous types

§8.5.2 and §8.5.3 merge the declarations of an element name when all of them "have the
same schema type name and {nillable} property value", and of an attribute name when they
have "the same schema type name". Anonymous types have no name. The text does not say
whether two declarations with anonymous types match, or whether a reference to a global
declaration matches the declaration itself. ElementFragment₁ is also never reached: every
production of ElementFragment₀ goes to state 0 or 2.

libexi (`src/grammar/informed/fragment.rs`): compares type definitions, not names. A
reference shares its global declaration's type; two anonymous types never match, even
when they are alike. It keeps ElementFragment₁ so that the content index (§8.5.4.4) is 1.

Proposal: say "the same type definition", and say whether ElementFragment₁ is meant to
follow AT(\*) or the last AT(Aᵢ).
