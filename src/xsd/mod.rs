// src/xsd/mod.rs
//
// XML Schema compiler (EXI §8.5)
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! [`XsdCompiler`] reads XSD documents and builds a [`GrammarSet`] in
//! memory: the same tables `GrammarSet::from_exig` loads from an
//! `.exig` file and [`GrammarBuilder`] builds in code. A set from
//! a schema is used directly, or saved with `GrammarSet::to_exig`.
//!
//! ```
//! use exi::grammar::GrammarSet;
//! let xsd = br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"
//!                          targetNamespace="urn:sensor" elementFormDefault="qualified">
//!   <xs:element name="reading">
//!     <xs:complexType>
//!       <xs:sequence><xs:element name="temp" type="xs:int"/></xs:sequence>
//!       <xs:attribute name="unit" type="xs:string" use="required"/>
//!     </xs:complexType>
//!   </xs:element>
//! </xs:schema>"#;
//! let set = GrammarSet::from_xsd(xsd)?;
//! assert!(set.is_schema_informed());
//! assert!(set.name_id("urn:sensor", "temp").is_some());
//! assert!(set.name_id("", "unit").is_some());
//! # Ok::<(), exi::Error>(())
//! ```
//!
//! # Documents
//!
//! A schema is often several documents. Give every document the
//! compiler may need with [`XsdCompiler::document`], each under the
//! location the others use for it; `xs:include` and `xs:import` find
//! documents by that location, resolved against the including document'
//! s own location like a relative URL. An `xs:import` without a
//! `schemaLocation`, or with one that matches no document, uses any
//! given document with that target namespace. Nothing is fetched: the
//! caller decides where documents come from.
//!
//! ```
//! use exi::xsd::XsdCompiler;
//! let main = br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:t="urn:t"
//!                          targetNamespace="urn:m">
//!   <xs:import namespace="urn:t" schemaLocation="types/t.xsd"/>
//!   <xs:element name="m" type="t:T"/>
//! </xs:schema>"#;
//! let types = br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" targetNamespace="urn:t">
//!   <xs:complexType name="T"><xs:attribute name="a"/></xs:complexType>
//! </xs:schema>"#;
//! let set = XsdCompiler::new()
//!     .document("schemas/main.xsd", main)
//!     .document("schemas/types/t.xsd", types)
//!     .compile("schemas/main.xsd")?;
//! assert!(set.name_id("urn:t", "T").is_some());
//!
//! // A missing document is an error that names nothing it cannot see.
//! let err = XsdCompiler::new().document("main.xsd", main).compile("main.xsd").unwrap_err();
//! assert_eq!(err.kind(), exi::ErrorKind::Schema);
//! # Ok::<(), exi::Error>(())
//! ```
//!
//! # What is derived
//!
//! | XSD | Grammars |
//! |---|---|
//! | Global element declarations | Globals of DocContent, in name order |
//! | Every element declaration | An element grammar, and a name in FragmentContent |
//! | Named types, built-in types included | Type grammars `xsi:type` can name |
//! | A type some named type derives from, or a union | Castable: strict adds `AT(xsi:type)` |
//! | `nillable="true"` | Strict adds `AT(xsi:nil)` |
//! | Attribute uses | Attribute states, sorted by local name then URI |
//! | `xs:anyAttribute` | `AT(*)` or `AT(uri:*)` in every attribute state |
//! | Sequences, choices, occurrences, `xs:any`, substitution groups | Content states: a deterministic automaton over the particles |
//! | `xs:all` | One state that accepts its elements in any order and number (EXI §8.5.4.1.6) |
//! | `mixed="true"` | `CH` in every content state |
//! | Simple types | Representations (table below) |
//!
//! | Simple type | Representation |
//! |---|---|
//! | `boolean` | Boolean; the 2-bit form with a `pattern` facet |
//! | `decimal` | Decimal |
//! | `integer` and types derived from it | n-bit when the facets bound it to 4096 values or fewer; unsigned when the lower bound is 0 or more; signed otherwise |
//! | `float`, `double` | Float |
//! | `dateTime`, `time`, `date`, `gYearMonth`, `gYear`, `gMonthDay`, `gDay`, `gMonth` | Date-time of that kind |
//! | `hexBinary`, `base64Binary` | Binary |
//! | A list | List of its item type |
//! | An `enumeration` facet | Enumeration, except on unions, `QName` and `NOTATION` (String), and lists (List) |
//! | A union, and every other type | String; with a restricted character set when a pattern of the type allows fewer than 256 characters ([`regex`]) |
//!
//! The `whiteSpace` facet does not change a grammar. The set keeps it
//! for validation and Canonical EXI (`WriterConfig::canonical`), which
//! writes text in the form the facet gives it; other streams keep text
//! as given.
//!
//! # XSD 1.1
//!
//! The 1.1 constructs that say what a document may hold are part of the
//! grammars. They need no switch, and a schema without them gives the
//! grammars of EXI 1.0.
//!
//! | XSD 1.1 | Grammars |
//! |---|---|
//! | `xs:openContent`, `xs:defaultOpenContent` | `SE(*)` or `SE(uri:*)` in each content state (`interleave`), or after the content (`suffix`) |
//! | `xs:all` with wildcards, groups and any `maxOccurs`, and extended by another | Its one state |
//! | `defaultAttributes` | Attribute states of each complex type |
//! | `targetNamespace` on a local declaration | The name it gives |
//! | Several names in `substitutionGroup` | A member of each group |
//! | `xs:override` | The replaced components are left out |
//! | `vc:minVersion` and the other `vc:` attributes | What is not for version 1.1 is left out |
//! | `anyAtomicType`, `dateTimeStamp`, `dayTimeDuration`, `yearMonthDuration`, `error` | As their base types. They are in the set when the schema names them: EXI fixes the names other sets start with |
//! | `notNamespace`, `notQName` | None: `SE(*)` or `AT(*)`, as for `##other` |
//! | `xs:assert`, `xs:assertion`, `xs:alternative` | None: they need XPath. An element with alternatives has its declared type |
//! | `explicitTimezone` | None: validation checks it |
//!
//! ```
//! use exi::grammar::GrammarSet;
//! let set = GrammarSet::from_xsd(br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
//!   <xs:element name="log"><xs:complexType>
//!     <xs:openContent><xs:any namespace="urn:extra"/></xs:openContent>
//!     <xs:sequence><xs:element name="at" type="xs:dateTimeStamp"/></xs:sequence>
//!   </xs:complexType></xs:element>
//! </xs:schema>"#)?;
//! let stamp = set.simple_type_id("http://www.w3.org/2001/XMLSchema", "dateTimeStamp").unwrap();
//! assert!(set.check_simple_value(stamp, "2026-12-27T10:00:00Z").is_ok());
//! assert!(set.check_simple_value(stamp, "2026-12-27T10:00:00").is_err());
//! # Ok::<(), exi::Error>(())
//! ```
//!
//! # Sensitive types
//!
//! For EXI 2 (a preview, with the feature `exi2`), `sensitive="true"`
//! in the namespace `urn:exig:draft-4` on an `xs:simpleType` keeps its
//! values out of the string tables and masks them, as
//! [`Representation::Sensitive`] says. The type has to be derived from
//! a string type, `base64Binary` or `hexBinary`. Types derived from it
//! are sensitive too, whatever they say, and lists and unions of it are
//! refused. Its facets count only for validation.
//!
//! XSD lets a schema have attributes of other namespaces, so other
//! tools ignore it. This compiler refuses it on anything else, such as
//! an `xs:attribute`: that has to name a sensitive type.
//!
//! ```
//! # #[cfg(feature = "exi2")] {
//! use exi::{ErrorKind, exi2::GrammarFile, grammar::GrammarSet};
//! let schema = |base: &str| {
//!     GrammarSet::from_xsd(format!(r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"
//!         xmlns:g="urn:exig:draft-4">
//!       <xs:simpleType name="Token" g:sensitive="true"><xs:restriction base="{base}"/></xs:simpleType>
//!       <xs:element name="upload"><xs:complexType>
//!         <xs:attribute name="token" type="Token"/>
//!       </xs:complexType></xs:element>
//!     </xs:schema>"#).as_bytes())
//! };
//! // To send as a grammar of an EXI 2 stream.
//! GrammarFile::new(&schema("xs:string")?.to_exig()?)?;
//! assert!(schema("xs:base64Binary").is_ok());
//! assert_eq!(schema("xs:int").unwrap_err().kind(), ErrorKind::Schema);
//! # }
//! # Ok::<(), exi::Error>(())
//! ```
//!
//! # Limits
//!
//! Content models with large `maxOccurs` values are unrolled, so a
//! schema can make large grammars. [`XsdCompiler::max_states`] caps the
//! states of one content model (`ErrorKind::Limit`). Definitions may
//! hold or derive from others up to 128 deep. Not supported
//! (`ErrorKind::Unsupported`): `xs:redefine`.
//!
//! [`GrammarBuilder`]: crate::grammar::informed::GrammarBuilder

mod compile;
mod document;
mod model;
pub mod regex;
mod schema;
mod simple;
mod types;

use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use self::compile::Compiler;
use self::model::wildcard;
use self::schema::{Index, Loader, normalize_path};
use crate::grammar::GrammarSet;
use crate::grammar::components::{
    self, AttrUse, Builtins, Content, MAX_STATES, Open, Particle, Parts, Prim,
    SInfo, Term, Wild, XS, assemble, plain_string, simple_states,
};
use crate::grammar::informed::{
    ElementId, GrammarBuilder, Prod, Representation, SimpleTypeId, TypeId,
};
use crate::strings::{GlobalConfig, GlobalStrings};
use crate::xml::{XML_NS, XmlConfig, XmlReader};
use crate::{Error, ErrorKind, Event, Limits, OwnedName, Result};

/// A URI and a local name.
type Name = (String, String);

fn owned(n: &Name) -> OwnedName {
    OwnedName::new(&n.0, &n.1)
}

fn schema_err(detail: &'static str) -> Error {
    Error::new(ErrorKind::Schema, detail)
}

impl GrammarSet {
    /// Compiles one XSD document that includes or imports nothing. See
    /// [`XsdCompiler`] for several documents.
    ///
    /// # Errors
    ///
    /// `ErrorKind::Xml` when the document is not well-formed;
    /// `ErrorKind::Schema` when it is not a schema this compiler
    /// understands; `ErrorKind::Unsupported` for XSD features listed in
    /// the module documentation.
    ///
    /// ```
    /// use exi::grammar::GrammarSet;
    /// let schema = br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"/>"#;
    /// assert!(GrammarSet::from_xsd(schema)?.is_schema_informed());
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn from_xsd(xsd: &[u8]) -> Result<GrammarSet> {
        XsdCompiler::new().document("schema.xsd", xsd).compile("schema.xsd")
    }
}

/// Compiles XSD documents into a [`GrammarSet`]. See the module
/// documentation.
pub struct XsdCompiler<'a> {
    docs: Vec<(String, &'a [u8])>,
    limits: Limits,
    max_states: usize,
}

impl Default for XsdCompiler<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a> XsdCompiler<'a> {
    /// A compiler without documents.
    ///
    /// ```
    /// use exi::xsd::XsdCompiler;
    /// assert!(XsdCompiler::new().compile("missing.xsd").is_err());
    /// ```
    pub fn new() -> Self {
        XsdCompiler {
            docs: Vec::new(),
            limits: Limits::new(),
            max_states: MAX_STATES,
        }
    }

    /// A document the schema may use, under the location includes and
    /// imports name it by.
    ///
    /// ```
    /// use exi::xsd::XsdCompiler;
    /// let schema = br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"/>"#;
    /// let compiler = XsdCompiler::new().document("schema.xsd", schema);
    /// assert!(compiler.compile("schema.xsd")?.is_schema_informed());
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn document(mut self, location: &str, xsd: &'a [u8]) -> Self {
        self.docs.push((normalize_path(location), xsd));
        self
    }

    /// Limits for reading the documents as XML.
    ///
    /// ```
    /// use exi::xsd::XsdCompiler;
    /// let schema = br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"><xs:element name="a"/></xs:schema>"#;
    /// let compiler = XsdCompiler::new().limits(exi::Limits::new().max_depth(1));
    /// let err = compiler.document("main.xsd", schema).compile("main.xsd").unwrap_err();
    /// assert_eq!(err.kind(), exi::ErrorKind::Limit);
    /// ```
    pub fn limits(mut self, l: Limits) -> Self {
        self.limits = l;
        self
    }

    /// The most states one content model may unroll to. Default 65536.
    ///
    /// ```
    /// use exi::xsd::XsdCompiler;
    /// let xsd = br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
    ///   <xs:element name="r"><xs:complexType><xs:sequence>
    ///     <xs:element name="a" maxOccurs="100"/>
    ///   </xs:sequence></xs:complexType></xs:element>
    /// </xs:schema>"#;
    /// assert!(XsdCompiler::new().document("s.xsd", xsd).compile("s.xsd").is_ok());
    /// let err = XsdCompiler::new().max_states(50).document("s.xsd", xsd).compile("s.xsd").unwrap_err();
    /// assert_eq!(err.kind(), exi::ErrorKind::Limit);
    /// ```
    pub fn max_states(mut self, n: usize) -> Self {
        self.max_states = n;
        self
    }

    /// Reads `main` and every document it includes or imports, and
    /// builds the grammars.
    ///
    /// ```
    /// use exi::xsd::XsdCompiler;
    /// let schema = br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"/>"#;
    /// assert!(XsdCompiler::new().document("main.xsd", schema).compile("main.xsd")?.is_schema_informed());
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn compile(self, main: &str) -> Result<GrammarSet> {
        self.compile_documents([main])
    }

    /// Reads `roots` and every document they include or import, and
    /// builds the grammars.
    ///
    /// ```
    /// use exi::xsd::XsdCompiler;
    /// let a = br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" targetNamespace="urn:a"><xs:element name="a"/></xs:schema>"#;
    /// let b = br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" targetNamespace="urn:b"><xs:element name="b"/></xs:schema>"#;
    /// let set = XsdCompiler::new()
    ///     .document("a.xsd", a)
    ///     .document("b.xsd", b)
    ///     .compile_documents(["a.xsd", "b.xsd"])?;
    /// assert!(set.global_element("urn:a", "a").is_some());
    /// assert!(set.global_element("urn:b", "b").is_some());
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn compile_documents<'m>(
        self,
        roots: impl IntoIterator<Item = &'m str>,
    ) -> Result<GrammarSet> {
        let mut loader = Loader::new(&self);
        for root in roots {
            loader.load(&normalize_path(root), None, &[])?;
        }
        let index = Index::new(&loader.docs)?;
        Compiler::new(&index, self.max_states).run(&loader.docs)
    }
}
