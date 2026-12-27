// src/xsd/schema.rs
//
// Schema documents and their global components
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Loads a schema's documents and indexes their global components.
//!
//! Includes and imports are followed by location. An import whose
//! location matches no document takes any document with its namespace:
//!
//! ```
//! use exi::xsd::XsdCompiler;
//! let main = br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:t="urn:t">
//!   <xs:import namespace="urn:t"/>
//!   <xs:element name="m" type="t:T"/>
//! </xs:schema>"#;
//! let types = br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" targetNamespace="urn:t">
//!   <xs:simpleType name="T"><xs:restriction base="xs:int"/></xs:simpleType>
//! </xs:schema>"#;
//! let set = XsdCompiler::new()
//!     .document("main.xsd", main)
//!     .document("elsewhere.xsd", types)
//!     .compile("main.xsd")?;
//! assert!(set.name_id("urn:t", "T").is_some());
//! # Ok::<(), exi::Error>(())
//! ```

use core::ops::Deref;

use super::document::{Node, parse};
use super::*;

/// `a/./b/../c` to `a/c`.
pub(super) fn normalize_path(p: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for seg in p.split('/') {
        match seg {
            "." => {}
            ".." if out.last().is_some_and(|s| *s != "..") => {
                out.pop();
            }
            s => out.push(s),
        }
    }
    out.join("/")
}

fn resolve(base: &str, rel: &str) -> String {
    match base.rfind('/') {
        Some(i) if !rel.contains("://") && !rel.starts_with('/') => {
            normalize_path(&format!("{}/{}", &base[..i], rel))
        }
        _ => normalize_path(rel),
    }
}

/// One document, read with an effective target namespace (a chameleon
/// include takes the includer's).
pub(super) struct Doc {
    location: String,
    pub(super) tns: String,
    root: Node,
}

/// Reads the documents reached from the ones [`load`](Self::load) is
/// given.
pub(super) struct Loader<'c, 'a> {
    src: &'c XsdCompiler<'a>,
    /// Documents parsed to learn their target namespace.
    cache: BTreeMap<String, Node>,
    pub(super) docs: Vec<Doc>,
}

impl<'c, 'a> Loader<'c, 'a> {
    pub(super) fn new(src: &'c XsdCompiler<'a>) -> Self {
        Loader { src, cache: BTreeMap::new(), docs: Vec::new() }
    }

    /// Reads a document and what it includes and imports. `tns` is the
    /// includer's target namespace. `over` replaces components of the
    /// document and of those it includes (XSD 1.1 Part 1, F.2).
    pub(super) fn load(
        &mut self,
        location: &str,
        tns: Option<&str>,
        over: &[Node],
    ) -> Result<()> {
        if self
            .docs
            .iter()
            .any(|d| d.location == location && tns.is_none_or(|t| d.tns == t))
        {
            return Ok(());
        }
        let mut root = self.read(location)?;
        if !root.is("schema") {
            return Err(schema_err("a document whose root is not xs:schema"));
        }
        let own = root.attr("targetNamespace").unwrap_or("");
        if tns.is_some_and(|t| !own.is_empty() && own != t) {
            return Err(schema_err(
                "an included document with another target namespace",
            ));
        }
        let tns =
            if own.is_empty() { tns.unwrap_or("") } else { own }.to_string();
        for c in &mut root.children {
            if let Some(new) = over.iter().find(|n| n.same_component(c)) {
                *c = new.clone();
            }
        }
        let mut includes = Vec::new();
        let mut overrides = Vec::new();
        for c in root.xs() {
            let loc = c.attr("schemaLocation");
            match c.local.as_str() {
                "include" => {
                    includes
                        .push((resolve(location, loc.unwrap_or("")), None));
                }
                "import" => includes.push((
                    loc.map(|l| resolve(location, l)).unwrap_or_default(),
                    Some(c.attr("namespace").unwrap_or("").to_string()),
                )),
                "override" => {
                    // The first match counts, so `over` wins.
                    let all = over.iter().chain(&c.children);
                    overrides.push((
                        resolve(location, loc.unwrap_or("")),
                        all.cloned().collect::<Vec<_>>(),
                    ));
                }
                "redefine" => {
                    return Err(Error::new(
                        ErrorKind::Unsupported,
                        "xs:redefine",
                    ));
                }
                _ => {}
            }
        }
        self.docs.push(Doc {
            location: location.into(),
            tns: tns.clone(),
            root,
        });
        for (loc, import) in includes {
            match import {
                None => self.load(&loc, Some(&tns), over)?,
                Some(ns) => self.import(&loc, &ns)?,
            }
        }
        for (loc, over) in overrides {
            self.load(&loc, Some(&tns), &over)?;
        }
        Ok(())
    }

    /// The document at a location, parsed.
    fn read(&mut self, location: &str) -> Result<Node> {
        if let Some(root) = self.cache.remove(location) {
            return Ok(root);
        }
        let (_, bytes) =
            self.src.docs.iter().find(|(l, _)| l == location).ok_or_else(
                || {
                    schema_err(
                        "an included or imported document was not given to the compiler",
                    )
                },
            )?;
        parse(bytes, &self.src.limits)
    }

    fn import(&mut self, location: &str, ns: &str) -> Result<()> {
        if self.src.docs.iter().any(|(l, _)| l == location) {
            return self.load(location, None, &[]);
        }
        if self.docs.iter().any(|d| d.tns == ns) {
            return Ok(());
        }
        // Any given document with that target namespace; parsed
        // documents are cached so none is parsed twice.
        let src = self.src;
        for (l, bytes) in &src.docs {
            if self.docs.iter().any(|d| d.location == *l) {
                continue;
            }
            if !self.cache.contains_key(l) {
                if let Ok(root) = parse(bytes, &src.limits) {
                    self.cache.insert(l.clone(), root);
                }
            }
            if self.cache.get(l).is_some_and(|root| {
                root.attr("targetNamespace").unwrap_or("") == ns
            }) {
                return self.load(l, None, &[]);
            }
        }
        // An import nothing refers to is harmless: unresolved
        // references fail later.
        Ok(())
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    Element,
    Attribute,
    Type,
    Group,
    AttributeGroup,
}

/// A node of a schema with the document it is in.
#[derive(Copy, Clone)]
pub(super) struct Decl<'s> {
    doc: &'s Doc,
    node: &'s Node,
}

impl Deref for Decl<'_> {
    type Target = Node;

    fn deref(&self) -> &Node {
        self.node
    }
}

impl<'s> Decl<'s> {
    /// The node's address. Nodes never move once read.
    pub(super) fn key(&self) -> usize {
        self.node as *const Node as usize
    }

    pub(super) fn tns(&self) -> &'s str {
        &self.doc.tns
    }

    pub(super) fn xs(&self) -> impl Iterator<Item = Decl<'s>> + use<'s> {
        let doc = self.doc;
        self.node.xs().map(move |node| Decl { doc, node })
    }

    /// The first child with one of these names.
    pub(super) fn child(&self, locals: &[&str]) -> Option<Decl<'s>> {
        self.xs().find(|c| locals.contains(&c.local.as_str()))
    }

    /// The `xs:schema` the node is in.
    pub(super) fn schema(&self) -> Decl<'s> {
        Decl { doc: self.doc, node: &self.doc.root }
    }

    /// The name of a local declaration: in its own `targetNamespace`
    /// (XSD 1.1), or in the schema's when its `form`, or the schema's
    /// `default` for it, is qualified.
    pub(super) fn local_name(
        &self,
        default: &str,
        unnamed: &'static str,
    ) -> Result<OwnedName> {
        let local = self.attr("name").ok_or_else(|| schema_err(unnamed))?;
        let form = self.attr("form").or(self.doc.root.attr(default));
        let uri = match self.attr("targetNamespace") {
            Some(own) => own,
            None if form == Some("qualified") => self.tns(),
            None => "",
        };
        Ok(OwnedName::new(uri, local))
    }
}

/// The global components of every document, by kind and name.
pub(super) struct Index<'s>(pub(super) BTreeMap<(Kind, Name), Decl<'s>>);

impl<'s> Index<'s> {
    pub(super) fn new(docs: &'s [Doc]) -> Result<Self> {
        let mut index = BTreeMap::new();
        for doc in docs {
            for node in doc.root.xs() {
                let kind = match node.local.as_str() {
                    "element" => Kind::Element,
                    "attribute" => Kind::Attribute,
                    "complexType" | "simpleType" => Kind::Type,
                    "group" => Kind::Group,
                    "attributeGroup" => Kind::AttributeGroup,
                    _ => continue,
                };
                let name = node.attr("name").ok_or_else(|| {
                    schema_err("a global component without a name")
                })?;
                // The first declaration wins; repeats of the same
                // document are harmless.
                index
                    .entry((kind, (doc.tns.clone(), name.to_string())))
                    .or_insert(Decl { doc, node });
            }
        }
        Ok(Index(index))
    }

    /// The component a reference names.
    pub(super) fn get(
        &self,
        kind: Kind,
        name: &Name,
        undeclared: &'static str,
    ) -> Result<Decl<'s>> {
        self.0
            .get(&(kind, name.clone()))
            .copied()
            .ok_or_else(|| schema_err(undeclared))
    }
}
