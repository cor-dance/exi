// src/xsd/document.rs
//
// XSD documents as trees
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Reads a schema document into a tree that keeps the namespace
//! bindings in scope, which QNames in attribute values need.
//!
//! ```
//! use exi::{ErrorKind, grammar::GrammarSet};
//! // The type's prefix is declared on another element.
//! let xsd = br#"<s:schema xmlns:s="http://www.w3.org/2001/XMLSchema">
//!   <s:element name="a" xmlns:t="http://www.w3.org/2001/XMLSchema"/>
//!   <s:element name="b" type="t:int"/>
//! </s:schema>"#;
//! assert_eq!(GrammarSet::from_xsd(xsd).unwrap_err().kind(), ErrorKind::Schema);
//! ```

use super::*;

/// The namespace of XSD 1.1's conditional inclusion.
const VC: &str = "http://www.w3.org/2007/XMLSchema-versioning";

/// The namespace of the attribute `sensitive` (EXI 2 preview).
const EXIG: &str = "urn:exig:draft-4";

fn is_facet(local: &str) -> bool {
    matches!(
        local,
        "length"
            | "minLength"
            | "maxLength"
            | "pattern"
            | "enumeration"
            | "whiteSpace"
            | "minInclusive"
            | "minExclusive"
            | "maxInclusive"
            | "maxExclusive"
            | "totalDigits"
            | "fractionDigits"
            | "assertion"
            | "explicitTimezone"
    )
}

/// An element of a schema document, with the namespace bindings in
/// scope.
#[derive(Clone, Debug, Default)]
pub(super) struct Node {
    uri: String,
    pub(super) local: String,
    /// Names and values.
    attrs: Vec<(String, String)>,
    /// Prefixes and URIs.
    ns: Rc<Vec<(String, String)>>,
    pub(super) children: Vec<Node>,
}

impl Node {
    pub(super) fn is(&self, local: &str) -> bool {
        self.uri == XS && self.local == local
    }

    pub(super) fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    /// A Boolean attribute, false when it is absent.
    pub(super) fn flag(&self, name: &str) -> bool {
        let v = self.attr(name).and_then(crate::lexical::parse_bool);
        v.is_some_and(|(b, _)| b)
    }

    /// Whether the `vc:` attributes keep this element in the schema
    /// (XSD 1.1 Part 1, 4.2.2).
    fn included(&self) -> Result<bool> {
        let version = |name| self.attr(name)?.trim().parse::<f64>().ok();
        // Whether XSD 1.1 has every type or facet of a list.
        let has = |name, known: fn(&str) -> bool| {
            let Some(list) = self.attr(name) else { return Ok(None) };
            let mut all = true;
            for name in list.split_ascii_whitespace() {
                let (uri, local) = self.resolve_qname(name)?;
                all &= uri == XS && known(&local);
            }
            Ok::<_, Error>(Some(all))
        };
        Ok(version("vc:minVersion").is_none_or(|v| v <= 1.1)
            && version("vc:maxVersion").is_none_or(|v| v > 1.1)
            && has("vc:typeAvailable", components::is_builtin)? != Some(false)
            && has("vc:typeUnavailable", components::is_builtin)?
                != Some(true)
            && has("vc:facetAvailable", is_facet)? != Some(false)
            && has("vc:facetUnavailable", is_facet)? != Some(true))
    }

    /// Whether both declare one component: what `xs:override`
    /// replaces.
    pub(super) fn same_component(&self, other: &Node) -> bool {
        let name = self.attr("name");
        name.is_some()
            && name == other.attr("name")
            && (&self.uri, &self.local) == (&other.uri, &other.local)
    }

    /// Checks the attribute `sensitive`. One that was ignored would
    /// leave a secret in the open.
    fn check_sensitive(&self, name: &str, v: &str) -> Result<()> {
        if name != "sensitive"
            || !self.is("simpleType")
            || crate::lexical::parse_bool(v).is_none()
        {
            return Err(schema_err(
                "only sensitive=\"true\" or \"false\", on an xs:simpleType",
            ));
        }
        match cfg!(feature = "exi2") {
            true => Ok(()),
            false => Err(Error::new(
                ErrorKind::Unsupported,
                "a sensitive type without the feature exi2",
            )),
        }
    }

    /// The XSD children, without annotations.
    pub(super) fn xs(&self) -> impl Iterator<Item = &Node> {
        self.children.iter().filter(|c| c.uri == XS && c.local != "annotation")
    }

    /// A QName attribute resolved with the bindings in scope.
    pub(super) fn qname(&self, name: &str) -> Result<Option<Name>> {
        let Some(v) = self.attr(name) else { return Ok(None) };
        self.resolve_qname(v).map(Some)
    }

    /// The QNames of an attribute that lists them.
    pub(super) fn qnames(&self, name: &str) -> Result<Vec<Name>> {
        let list = self.attr(name).unwrap_or("").split_ascii_whitespace();
        list.map(|v| self.resolve_qname(v)).collect()
    }

    /// Resolves a lexical QName string with the bindings in scope.
    fn resolve_qname(&self, v: &str) -> Result<Name> {
        let v = v.trim();
        let (p, l) = v.split_once(':').unwrap_or(("", v));
        let uri = match self.ns.iter().rev().find(|(q, _)| q == p) {
            _ if p == "xml" => XML_NS,
            Some((_, u)) => u,
            None if p.is_empty() => "",
            None => {
                return Err(schema_err(
                    "an undeclared prefix in a QName attribute",
                ));
            }
        };
        Ok((uri.into(), l.into()))
    }

    /// `minOccurs` and `maxOccurs`; no maximum is `None`.
    pub(super) fn occurs(&self) -> Result<(u64, Option<u64>)> {
        let min = match self.attr("minOccurs") {
            Some(v) => {
                v.trim().parse().map_err(|_| schema_err("minOccurs"))?
            }
            None => 1,
        };
        let max = match self.attr("maxOccurs").map(str::trim) {
            Some("unbounded") => None,
            Some(v) => Some(v.parse().map_err(|_| schema_err("maxOccurs"))?),
            None => Some(1),
        };
        if max.is_some_and(|m| m < min) {
            return Err(schema_err("maxOccurs below minOccurs"));
        }
        Ok((min, max))
    }
}

pub(super) fn parse(bytes: &[u8], limits: &Limits) -> Result<Node> {
    let strings = GlobalStrings::new(GlobalConfig::new())?;
    let set = GrammarSet::schemaless();
    let g = set.attach(&strings)?;
    let mut r: XmlReader = XmlReader::from_slice(
        XmlConfig::new()
            .limits(*limits)
            .report_comments(false)
            .report_pis(false),
        &g,
        bytes,
    );
    let mut stack: Vec<Node> = Vec::new();
    let mut root = None;
    r.visit(|ev, _| {
        match *ev {
            Event::StartElement(n) => {
                let ns =
                    stack.last().map(|p| Rc::clone(&p.ns)).unwrap_or_default();
                stack.push(Node {
                    uri: n.uri().into(),
                    local: n.local_name().into(),
                    ns,
                    ..Node::default()
                });
            }
            Event::Namespace(d) => {
                if let Some(top) = stack.last_mut() {
                    Rc::make_mut(&mut top.ns)
                        .push((d.prefix.into(), d.uri.into()));
                }
            }
            // Schema attributes are in no namespace.
            Event::Attribute(n, v) if n.uri().is_empty() => {
                if let Some(top) = stack.last_mut() {
                    top.attrs.push((
                        n.local_name().into(),
                        v.as_str().unwrap_or("").into(),
                    ));
                }
            }
            Event::Attribute(n, v) if n.uri() == VC => {
                if let Some(top) = stack.last_mut() {
                    top.attrs.push((
                        format!("vc:{}", n.local_name()),
                        v.as_str().unwrap_or("").into(),
                    ));
                }
            }
            Event::Attribute(n, v) if n.uri() == EXIG => {
                if let Some(top) = stack.last_mut() {
                    let v = v.as_str().unwrap_or("");
                    top.check_sensitive(n.local_name(), v)?;
                    top.attrs.push(("exig:sensitive".into(), v.into()));
                }
            }
            Event::EndElement(_) => {
                let mut done = stack
                    .pop()
                    .ok_or_else(|| schema_err("unbalanced document"))?;
                let included = done.included()?;
                match stack.last_mut() {
                    Some(p) if included => p.children.push(done),
                    Some(_) => {}
                    None => {
                        if !included {
                            done.children.clear();
                        }
                        root = Some(done);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    })?;
    root.ok_or_else(|| schema_err("no document element"))
}
