// src/grammar/exig.rs
//
// Schema-informed grammars stored as EXI
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! `.exig` grammar files: schema-informed grammars saved as EXI, and
//! loaded back without an XSD compiler. `EXIG.md` describes the format;
//! the vocabulary is `schemas/exig-1.xsd`.
//!
//! A grammar set from `GrammarSet::from_xsd` (feature `xsd`), from
//! [`GrammarBuilder`](crate::grammar::informed::GrammarBuilder) or from an `.exig` file is
//! the same in memory, and [`GrammarSet::to_exig`] writes any of them.
//! Loading with [`GrammarSet::from_exig`] gives grammars that code
//! every stream exactly as the originals do.
//!
//! ```
//! # #[cfg(feature = "xsd")] {
//! use exi::grammar::GrammarSet;
//! let xsd = br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" targetNamespace="urn:s">
//!   <xs:element name="reading"><xs:complexType>
//!     <xs:sequence><xs:element name="temp" type="xs:int" form="qualified"/></xs:sequence>
//!     <xs:attribute name="unit" type="xs:string" use="required"/>
//!   </xs:complexType></xs:element>
//! </xs:schema>"#;
//! let compiled = GrammarSet::from_xsd(xsd)?;
//! let file = compiled.to_exig()?;
//! let loaded = GrammarSet::from_exig(&file)?;
//! assert_eq!(loaded.to_exig()?, file);                       // the same grammars
//! assert_eq!(loaded.stats(), compiled.stats());
//! assert_eq!(loaded.digest()?, compiled.digest()?);
//! assert!(compiled.digest()?.starts_with("sha256:"));
//! # }
//! # Ok::<(), exi::Error>(())
//! ```
//!
//! # The file
//!
//! An `.exig` file is an EXIG document (`schemas/exig-1.xsd`) encoded
//! schema-informed under the EXIG schema, strict, byte-aligned, with
//! the options in the header. Everything in the document is in a
//! canonical order (see the schema's comments), and the writer has one
//! way to write each event, so equal grammars give equal bytes.
//! [`GrammarSet::digest`], the SHA-256 of those bytes, is then a name
//! for the grammars that any implementation can compute, usable as an
//! EXI `schemaId`.
//!
//! Reading checks everything a stream relies on before the grammars are
//! used: every number refers to something that exists,
//! productions are in event-code order with no repeats, and facets fit
//! their representation. A file that fails any check is
//! `ErrorKind::Schema`.
//!
//! ```
//! use exi::grammar::GrammarSet;
//! assert_eq!(GrammarSet::from_exig(b"\x80").unwrap_err().kind(), exi::ErrorKind::Header);
//! // Schema-less grammars have nothing to save.
//! assert_eq!(GrammarSet::schemaless().to_exig().unwrap_err().kind(), exi::ErrorKind::Arg);
//! ```
//!
//! # The EXIG schema's own grammars
//!
//! Reading an `.exig` file needs the EXIG schema's grammars, so those
//! cannot come from a file. They are constant tables in this crate
//! ([`exig_grammars`]), generated from `schemas/exig-1.xsd` by this
//! crate's own XSD compiler. A test regenerates them and fails when the
//! committed tables differ; another checks the fixed point: the EXIG
//! schema's own `.exig`, decoded with the constant tables and written
//! again, is the same file.

mod decode;
mod doc;
mod draft;
mod encode;
mod model;
mod read;
mod rust;
mod shape;
mod walk;
mod write;

use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::grammar::informed::{
    ElementId, IProd, IntegerRep, Prod, Representation, Schema, SimpleTypeId,
    TypeDef, TypeId, WhiteSpace, local_first, schema_err, simple_states,
};
#[cfg(feature = "exi2")]
use crate::grammar::informed::{Piece, Pieces};
use crate::grammar::{GrammarSet, Terminal};
use crate::header::{Header, parse_header};
use crate::reader::{Reader, ReaderConfig};
use crate::strings::{GlobalConfig, GlobalStrings};
use crate::tables::InitialEntries;
use crate::value::{BinaryKind, DateTimeKind, OwnedValue};
use crate::writer::{Writer, WriterConfig};
use crate::{
    Coding, Error, ErrorKind, EventSink, Limits, NameId, Options, OwnedEvent,
    OwnedName, Result, SchemaId, Step,
};

use doc::{
    AttrUse, DContent, DProd, DType, Doc, Names, PLAIN, bases, builtins,
    descendants, global_order,
};
use draft::Draft;
pub(crate) use model::{Model, TypeModel};
use read::read_doc;
use rust::rust_of;
use shape::{Shape, expand, shape};
use walk::{Walk, state_order};
use write::write_doc;

/// The EXIG namespace (a placeholder until one is assigned).
///
/// ```
/// use exi::grammar::exig::{EXIG_NS, EXIG_SCHEMA};
/// assert!(EXIG_SCHEMA.contains(&format!("targetNamespace=\"{EXIG_NS}\"")));
/// ```
pub const EXIG_NS: &str = "urn:exig:draft-1";

/// The EXIG schema, `schemas/exig-1.xsd`.
///
/// ```
/// # #[cfg(feature = "xsd")] {
/// use exi::grammar::{GrammarSet, exig::{EXIG_SCHEMA, exig_grammars}};
/// let compiled = GrammarSet::from_xsd(EXIG_SCHEMA.as_bytes())?;
/// assert_eq!(compiled.digest()?, exig_grammars()?.digest()?);
/// # }
/// # Ok::<(), exi::Error>(())
/// ```
pub const EXIG_SCHEMA: &str = include_str!("../../schemas/exig-1.xsd");

/// The XML Schema namespace: its types are the built-in ones.
use crate::name::XSD_NS as XS;

/// The EXIG schema's grammars, from the constant tables.
///
/// ```
/// use exi::grammar::exig::exig_grammars;
/// assert!(exig_grammars()?.is_schema_informed());
/// # Ok::<(), exi::Error>(())
/// ```
pub fn exig_grammars() -> Result<GrammarSet> {
    super::exig_tables::grammars()
}

/// The built-in types alone, as a schema without declarations has them.
pub(super) fn builtin_types() -> Result<GrammarSet> {
    let doc = Doc { builtin_types: true, ..Doc::default() };
    doc.to_model()?.build()
}

/// The grammars that read an `.exig` file as a document: those of the
/// EXIG schema it is written with. Files of EXIG 2 need the feature
/// `exi2`.
///
/// ```
/// use exi::grammar::exig::{exig_grammars, grammars_of};
/// let set = exig_grammars()?;
/// assert_eq!(grammars_of(&set.to_exig()?)?.digest()?, set.digest()?);
/// # Ok::<(), exi::Error>(())
/// ```
pub fn grammars_of(exig: &[u8]) -> Result<GrammarSet> {
    Draft::of(exig, &Limits::new())?.grammars()
}

impl GrammarSet {
    /// This set as an `.exig` file. See the [module documentation](self).
    ///
    /// # Errors
    ///
    /// `ErrorKind::Arg` for schema-less grammars, which have nothing to
    /// save, and for xsi:type casts that do not follow one base per
    /// type.
    ///
    /// ```
    /// use exi::grammar::{GrammarSet, exig::exig_grammars};
    /// let bytes = exig_grammars()?.to_exig()?;
    /// assert_eq!(GrammarSet::from_exig(&bytes)?.to_exig()?, bytes);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn to_exig(&self) -> Result<Vec<u8>> {
        let d = Doc::from_model(&Model::from_set(self)?)?;
        let draft = Draft::needed(&d.simple);
        draft.with(|g| write_doc(g, draft, &d))
    }

    /// Reads an `.exig` file and checks it under default limits.
    ///
    /// ```
    /// use exi::grammar::GrammarSet;
    /// assert!(GrammarSet::from_exig(&[]).is_err());
    /// ```
    pub fn from_exig(exig: &[u8]) -> Result<GrammarSet> {
        Self::from_exig_with(exig, Limits::new())
    }

    /// [`from_exig`](Self::from_exig) under `limits`.
    ///
    /// ```
    /// use exi::{Limits, grammar::{GrammarSet, exig::exig_grammars}};
    /// let bytes = exig_grammars()?.to_exig()?;
    /// let set = GrammarSet::from_exig_with(&bytes, Limits::new())?;
    /// assert!(set.is_schema_informed());
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn from_exig_with(exig: &[u8], limits: Limits) -> Result<GrammarSet> {
        let draft = Draft::of(exig, &limits)?;
        let d = draft.with(|g| read_doc(g, exig, limits))?;
        // A union needs its own id, and the id needs a union.
        #[cfg(feature = "exi2")]
        if (draft == Draft::Union)
            != (Draft::needed(&d.simple) == Draft::Union)
        {
            return Err(schema_err("an .exig with the schemaId of another"));
        }
        d.to_model()?.build()
    }

    /// `sha256:` and the 64 lowercase hex digits of the SHA-256 of [`to_exig`](Self::to_exig):
    /// a name for these grammars that is the same in every
    /// implementation of the format.
    ///
    /// ```
    /// use exi::grammar::exig::exig_grammars;
    /// let digest = exig_grammars()?.digest()?;
    /// assert_eq!(digest.strip_prefix("sha256:").unwrap().len(), 64);
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn digest(&self) -> Result<String> {
        use sha2::{Digest, Sha256};
        let bytes = self.to_exig()?;
        let hash = Sha256::digest(&bytes);
        let mut out = String::with_capacity(71);
        out.push_str("sha256:");
        for b in hash {
            out.push(char::from_digit((b >> 4) as u32, 16).expect("hex"));
            out.push(char::from_digit((b & 15) as u32, 16).expect("hex"));
        }
        Ok(out)
    }
}

/// Validates an `.exig` file and emits a Rust expression of type
/// `exi::Result<GrammarSet>`. Write it to a file in a host build
/// script, then use `include!` in the target crate. The target only
/// needs the core `exi` dependency under that name, with no `exig`
/// feature.
///
/// The expression is constant tables: a device keeps them in flash,
/// and getting the grammars allocates nothing. Both crates have to use
/// the same version of `exi`.
///
/// ```
/// use exi::grammar::exig::compile_to_rust;
/// let bytes = include_bytes!(concat!(
///     env!("CARGO_MANIFEST_DIR"), "/fixtures/input/complex.exig"
/// ));
/// let source = compile_to_rust(bytes)?;
/// assert!(source.contains("::exi::grammar::fixed"));
/// assert!(compile_to_rust(b"invalid").is_err());
/// # Ok::<(), exi::Error>(())
/// ```
pub fn compile_to_rust(exig: &[u8]) -> Result<String> {
    GrammarSet::from_exig(exig)?.to_rust()
}

impl GrammarSet {
    /// These grammars as the Rust expression [`compile_to_rust`] emits,
    /// for a set already in memory (from an XSD or a builder).
    ///
    /// # Errors
    ///
    /// As [`to_exig`](Self::to_exig): `ErrorKind::Arg` for schema-less
    /// grammars.
    ///
    /// ```
    /// use exi::grammar::{GrammarSet, exig::exig_grammars};
    /// let source = exig_grammars()?.to_rust()?;
    /// assert!(source.contains("::exi::grammar::fixed"));
    /// assert!(GrammarSet::schemaless().to_rust().is_err());
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn to_rust(&self) -> Result<String> {
        rust_of(&Model::from_set(self)?, "::exi")
    }
}

#[cfg(all(test, feature = "xsd", feature = "std"))]
mod tests {
    use alloc::vec;

    use super::read::{Node, type_of};
    use super::rust::tables_of;
    use super::*;

    include!("../../tests/support/cases.rs");

    /// A short schema can have thousands of states, so finding a state's
    /// number must not search a list.
    #[cfg(feature = "xsd")]
    #[test]
    fn many_states_round_trip() {
        let xsd = br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
          <xs:element name="r"><xs:complexType>
            <xs:sequence minOccurs="60" maxOccurs="60">
              <xs:sequence maxOccurs="74">
                <xs:element name="b"/><xs:element name="c" minOccurs="0"/>
              </xs:sequence>
              <xs:element name="d"/>
            </xs:sequence>
          </xs:complexType></xs:element>
        </xs:schema>"#;
        let set = GrammarSet::from_xsd(xsd).unwrap();
        let again = GrammarSet::from_exig(&set.to_exig().unwrap()).unwrap();
        assert_eq!(set.digest().unwrap(), again.digest().unwrap());
    }

    /// After an attribute wildcard, the content start can be a state that
    /// no production leads to, or one that others come before. Undeclared
    /// content in the start tag still goes there, so a file has to give
    /// it back.
    #[cfg(feature = "xsd")]
    #[test]
    fn content_start_after_a_wildcard() {
        for content in [
            r#"<xs:sequence><xs:element name="a"/></xs:sequence>"#,
            r#"<xs:sequence minOccurs="0" maxOccurs="unbounded">
              <xs:element name="a"/><xs:element name="b"/></xs:sequence>"#,
            r#"<xs:choice maxOccurs="unbounded">
              <xs:element name="a"/><xs:element name="b"/></xs:choice>"#,
            "",
        ] {
            for uses in ["", r#"<xs:attribute name="x"/>"#] {
                let xsd = alloc::format!(
                    r#"<xs:schema xmlns:xs="{XS}"><xs:element name="r">
                    <xs:complexType>{content}{uses}<xs:anyAttribute/>
                    </xs:complexType></xs:element></xs:schema>"#
                );
                let set = GrammarSet::from_xsd(xsd.as_bytes()).unwrap();
                let file = set.to_exig().unwrap();
                let back = GrammarSet::from_exig(&file).unwrap();
                assert_eq!(back.to_exig().unwrap(), file);
                assert_eq!(back.stats(), set.stats(), "{xsd}");
                let starts = |set: &GrammarSet| -> Vec<Vec<Terminal>> {
                    let types = &set.schema.as_ref().unwrap().types;
                    let of = |t: &TypeDef| {
                        t.state(t.content).iter().map(|p| p.term).collect()
                    };
                    let mut all: Vec<Vec<Terminal>> =
                        types.iter().map(of).collect();
                    all.sort_by_key(|s| alloc::format!("{s:?}"));
                    all
                };
                assert_eq!(starts(&back), starts(&set), "{xsd}");
            }
        }
    }

    /// The production count is known before a type is expanded.
    #[test]
    fn productions_are_counted() {
        let ty = SimpleTypeId(0);
        let at = |i: u32, required| {
            (OwnedName::new("", &alloc::format!("a{i}")), ty, required)
        };
        let mut s = Shape {
            attrs: (0..5).map(|i| at(i, i == 2)).collect(),
            wild: vec![None],
            content: simple_states(ty),
        };
        for wild in [true, false] {
            for required in [true, false] {
                s.attrs[2].2 = required;
                let made: usize =
                    expand(&s).unwrap().iter().map(Vec::len).sum();
                assert_eq!(s.productions(), made);
            }
            if wild {
                s.wild.clear();
            }
        }
    }

    /// A short file can ask for very much: attribute states grow as the
    /// square of the optional attributes, casts as the square of a
    /// chain of types.
    #[test]
    fn expansion_is_limited() {
        let grammar = exig_grammars().unwrap();
        let bytes = include_bytes!("../../fixtures/input/complex.exig");
        let read = |edit: &dyn Fn(&mut Doc)| {
            let mut doc = read_doc(&grammar, bytes, Limits::new()).unwrap();
            edit(&mut doc);
            doc.to_model().and_then(|m| m.build()).map_err(|e| e.kind())
        };
        let many = read(&|d| {
            let locals = (0..6000).map(|i| alloc::format!("a{i}")).collect();
            d.strings.push(("urn:many".into(), locals));
            let uri = Names::new(&d.strings).unwrap().uri("urn:many").unwrap();
            let first = d.pool.len() as u32;
            d.pool.extend((0..6000).map(|local| AttrUse {
                uri,
                local,
                ty: 0,
                required: false,
            }));
            d.types[0].attrs = Some((false, (first..first + 6000).collect()));
        });
        assert_eq!(many.err(), Some(ErrorKind::Limit));
        let chain = |n: u32| {
            read(&|d| {
                let built = builtins().unwrap().types.len() as u32;
                let first =
                    d.types.len() as u32 + u32::from(d.builtin_types) * built;
                let name = d.types.iter().find_map(|t| t.name);
                for i in 0..n {
                    let mut ty = d.types[0].clone();
                    ty.name = name;
                    ty.base = (i > 0).then(|| first + i - 1);
                    d.types.push(ty);
                }
            })
        };
        assert!(chain(500).is_ok());
        assert_eq!(chain(1500).err(), Some(ErrorKind::Limit));
    }

    /// Each type here is reached only through the one before it.
    #[test]
    fn deep_types_have_a_digest() {
        let mut b = GrammarSet::builder();
        let n = 50_000;
        let types: Vec<_> = (0..n).map(|_| b.reserve_type(None)).collect();
        let mut first = None;
        for (i, &t) in types.iter().enumerate() {
            let e = b.element(OwnedName::new("", "e"), t, false);
            first.get_or_insert(e);
            let element = ElementId(e.0 + 1);
            b.set_states(
                t,
                vec![match i + 1 < n {
                    true => vec![Prod::Se { element, next: 0 }, Prod::EE],
                    false => vec![Prod::EE],
                }],
            );
        }
        b.global(first.unwrap());
        b.build().unwrap().digest().unwrap();
    }

    /// The facet stays with strings and their enumerations, in the file
    /// and in the Rust made from it, and is refused elsewhere.
    #[test]
    fn white_space_is_kept() {
        let set = GrammarSet::from_xsd(
            br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
          <xs:simpleType name="Line">
            <xs:restriction base="xs:normalizedString">
              <xs:maxLength value="9"/></xs:restriction></xs:simpleType>
          <xs:simpleType name="Word"><xs:restriction base="xs:token">
            <xs:enumeration value="a b"/></xs:restriction></xs:simpleType>
          <xs:simpleType name="Text"><xs:restriction base="xs:string">
            <xs:maxLength value="9"/></xs:restriction></xs:simpleType>
          <xs:simpleType name="Few"><xs:restriction base="xs:int">
            <xs:enumeration value="1"/></xs:restriction></xs:simpleType>
          <xs:element name="line" type="Line"/>
          <xs:element name="word" type="Word"/>
          <xs:element name="text" type="Text"/>
          <xs:element name="few" type="Few"/>
        </xs:schema>"#,
        )
        .unwrap();
        let file = set.to_exig().unwrap();
        let grammar = exig_grammars().unwrap();
        let mut doc = read_doc(&grammar, &file, Limits::new()).unwrap();
        // In the order of the elements: few, line, text, word.
        let facets: Vec<_> = doc.simple.iter().map(|s| s.1).collect();
        use WhiteSpace::*;
        assert_eq!(facets, [Preserve, Replace, Preserve, Collapse]);
        let back = GrammarSet::from_exig(&file).unwrap();
        assert_eq!(back.to_exig().unwrap(), file);
        assert!(back.to_rust().unwrap().contains("WhiteSpace::Replace,"));

        doc.simple[0].1 = Collapse;
        let wire = write_doc(&grammar, Draft::One, &doc).unwrap();
        let error = GrammarSet::from_exig(&wire).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Schema);
    }

    fn digest(declarations: &str) -> String {
        let xsd = format!(
            r#"<xs:schema xmlns:xs="{XS}">
              <xs:element name="r" type="xs:int"/>{declarations}</xs:schema>"#
        );
        let set = GrammarSet::from_xsd(xsd.as_bytes()).unwrap();
        let file = set.to_exig().unwrap();
        let back = GrammarSet::from_exig(&file).unwrap();
        assert_eq!(back.to_exig().unwrap(), file);
        set.digest().unwrap()
    }

    /// Elements that cannot appear are in the file for the fragment
    /// grammar. The order the schema declares them in is not.
    #[test]
    fn unused_elements_have_one_order() {
        let with = |elements: [&str; 4]| {
            let unused: String = elements
                .iter()
                .map(|e| {
                    format!(r#"<xs:element {e} minOccurs="0" maxOccurs="0"/>"#)
                })
                .collect();
            digest(&format!(
                r#"<xs:element name="q"><xs:complexType>
                  <xs:sequence>{unused}</xs:sequence>
                </xs:complexType></xs:element>"#
            ))
        };
        let a = r#"name="a" type="xs:date""#;
        let b = r#"name="b" type="xs:time""#;
        let b_int = r#"name="b" type="xs:int""#;
        let b_nil = r#"name="b" type="xs:int" nillable="true""#;
        let first = with([a, b, b_int, b_nil]);
        assert_eq!(with([b_nil, b_int, b, a]), first);
        assert_eq!(with([b, a, b_nil, b_int]), first);
    }

    /// The types XSD 1.1 adds come after the ones `builtinTypes` stands
    /// for. `anyAtomicType` changes what those derive from, so with it
    /// they are written out.
    #[test]
    fn xsd_1_1_types_follow_the_built_in_ones() {
        for (ty, short) in [
            ("dateTimeStamp", true),
            ("dayTimeDuration", true),
            ("yearMonthDuration", true),
            ("error", true),
            ("anyAtomicType", false),
        ] {
            let xsd = format!(
                r#"<xs:schema xmlns:xs="{XS}" targetNamespace="a:first">
                  <xs:complexType name="T"/>
                  <xs:element name="e" type="xs:{ty}"/></xs:schema>"#
            );
            let set = GrammarSet::from_xsd(xsd.as_bytes()).unwrap();
            let file = set.to_exig().unwrap();
            let grammar = exig_grammars().unwrap();
            let doc = read_doc(&grammar, &file, Limits::new()).unwrap();
            assert_eq!(doc.builtin_types, short, "{ty}");
            let back = GrammarSet::from_exig(&file).unwrap();
            assert_eq!(back.to_exig().unwrap(), file, "{ty}");
            // What derives from what is kept, both ways.
            let names = ["anySimpleType", "string", "dateTime", "duration"];
            for x in names.into_iter().chain([ty]) {
                for y in names.into_iter().chain([ty]) {
                    let derives = |set: &GrammarSet| {
                        let id = |n| set.type_id(XS, n).unwrap();
                        let schema = set.schema.as_ref().unwrap();
                        schema.derives_from(id(x), id(y))
                    };
                    assert_eq!(derives(&back), derives(&set), "{x} {y}");
                }
            }
        }
    }

    /// A named type derived from a built-in one makes that castable,
    /// which its `base` says.
    #[test]
    fn deriving_from_a_built_in_type_keeps_the_short_form() {
        for base in ["date", "boolean", "duration", "int", "string"] {
            let xsd = format!(
                r#"<xs:schema xmlns:xs="{XS}">
                  <xs:element name="e" type="xs:{base}"/>
                  <xs:simpleType name="T"><xs:restriction base="xs:{base}"/>
                  </xs:simpleType></xs:schema>"#
            );
            let set = GrammarSet::from_xsd(xsd.as_bytes()).unwrap();
            let doc = Doc::from_model(&Model::from_set(&set).unwrap());
            assert!(doc.unwrap().builtin_types, "{base}");
            let back = GrammarSet::from_exig(&set.to_exig().unwrap()).unwrap();
            assert_eq!(Model::from_set(&back), Model::from_set(&set));
        }
    }

    fn rejects_reference(edit: impl FnOnce(&mut Doc), detail: &str) {
        let grammar = exig_grammars().unwrap();
        let bytes = include_bytes!("../../fixtures/input/complex.exig");
        let mut doc = read_doc(&grammar, bytes, Limits::new()).unwrap();
        edit(&mut doc);
        let wire = write_doc(&grammar, Draft::One, &doc).unwrap();
        let error = GrammarSet::from_exig(&wire).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Schema);
        assert!(error.detail().contains(detail), "{error}");
    }

    cases!(rejects_reference;
        missing_element_type(|d| d.elements[0].2 = u32::MAX, "type"),
        missing_element_name(|d| d.elements[0].1 = u32::MAX, "name number"),
        missing_element_uri(|d| d.elements[0].0 = u32::MAX, "name number"),
        missing_attribute_set(|d| {
            d.shared = None;
            d.types[0].attrs = Some((true, vec![]));
        }, "attribute set"),
        missing_base_type(|d| {
            let ty = d.types.iter_mut().find(|t| t.name.is_some()).unwrap();
            ty.base = Some(u32::MAX);
        }, "base"),
        missing_global_element(|d| {
            d.all_global = false;
            d.globals = vec![u32::MAX];
        }, "element declaration"),
        global_attribute_twice(|d| d.attributes.push(d.attributes[0]), "declared twice"),
    );

    #[test]
    fn attribute_set_must_be_zero() {
        let mut ty = Node {
            kids: vec![Node {
                name: "attributes".into(),
                attrs: vec![("set".into(), OwnedValue::Int(1))],
                ..Node::default()
            }],
            ..Node::default()
        };
        assert!(type_of(&ty).is_err());
        ty.kids[0].attrs[0].1 = OwnedValue::Int(0);
        assert_eq!(type_of(&ty).unwrap().attrs, Some((true, vec![])));
        ty.kids[0].attrs.clear();
        assert_eq!(type_of(&ty).unwrap().attrs, Some((false, vec![])));
    }

    /// The committed tables are the EXIG schema compiled by this crate.
    /// With EXIG_REGEN=1 the file is written instead.
    #[test]
    fn exig_tables_are_current() {
        let set = GrammarSet::from_xsd(EXIG_SCHEMA.as_bytes()).unwrap();
        let src = tables_of(&Model::from_set(&set).unwrap());
        let path =
            concat!(env!("CARGO_MANIFEST_DIR"), "/src/grammar/exig_tables.rs");
        if std::env::var("EXIG_REGEN").is_ok() {
            std::fs::write(path, &src).unwrap();
        }
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            src,
            "run with EXIG_REGEN=1 to regenerate"
        );
    }

    /// The fixed point: the EXIG schema's own .exig, read with the
    /// constant tables and written again, is the same file; and equals
    /// what compiling the schema gives.
    #[test]
    fn exig_schema_fixed_point() {
        let compiled = GrammarSet::from_xsd(EXIG_SCHEMA.as_bytes()).unwrap();
        let constant = exig_grammars().unwrap();
        let file = compiled.to_exig().unwrap();
        assert_eq!(constant.to_exig().unwrap(), file);
        let back = GrammarSet::from_exig(&file).unwrap();
        assert_eq!(back.to_exig().unwrap(), file);
        std::println!(
            "EXIG schema .exig: {} octets, {}",
            file.len(),
            back.digest().unwrap()
        );
    }
}
