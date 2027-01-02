// src/writer/tag.rs
//
// Writing complete start tags from borrowed names and values
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use super::{Writer, attributes};
use crate::coding::Sink;
use crate::name::XMLNS_NS;
use crate::{Event, EventSink, Name, NsDecl, Result, Value};

pub(super) fn is_xmlns<'a>(n: Name<'a>) -> Option<&'a str> {
    if n.uri() == XMLNS_NS {
        return Some(if n.local_name() == "xmlns" {
            ""
        } else {
            n.local_name()
        });
    }
    if n.uri().is_empty() {
        if n.prefix() == Some("xmlns") {
            return Some(n.local_name());
        }
        if n.prefix().is_none() && n.local_name() == "xmlns" {
            return Some("");
        }
    }
    None
}

impl<'g, S: Sink> Writer<'g, S> {
    /// Supplies one complete opening tag with namespace declarations
    /// and typed attributes. Borrows the fields for this call. The
    /// writer orders attributes for its destination grammar and keeps
    /// typed values. It is faster than one event for each attribute. A
    /// failure after writing part of the tag poisons the writer: an
    /// attribute the grammar refuses is found only then, where its own
    /// event would be refused and change nothing.
    ///
    /// ```
    /// use exi::{Coding, EventSink, Name, Options, Value, Writer, WriterConfig};
    /// # use exi::{grammar::GrammarSet, strings::{GlobalConfig, GlobalStrings}};
    /// # let pool = GlobalStrings::new(GlobalConfig::new())?;
    /// # let set = GrammarSet::schemaless();
    /// # let g = set.attach(&pool)?;
    /// let opts = Options::builder().coding(Coding::ByteAligned).build()?;
    /// let mut w = Writer::new(Vec::new(), WriterConfig::new(opts, &g))?;
    /// w.write_tag(Name::local("reading"), &[], &[(Name::local("id"), Value::Int(7))])?;
    /// w.end_element()?;
    /// w.end_document()?;
    /// # Ok::<(), exi::Error>(())
    /// ```
    pub fn write_tag(
        &mut self,
        name: Name<'_>,
        namespaces: &[NsDecl<'_>],
        attrs: &[(Name<'_>, Value<'_>)],
    ) -> Result<()> {
        self.event(&Event::StartElement(name))?;
        for ns in namespaces {
            self.event(&Event::Namespace(*ns))?;
        }
        // The start of a capped element depends on whether `xsi:type`
        // is among its attributes.
        #[cfg(feature = "profile")]
        let capped =
            self.cfg.options.profile().is_some_and(|p| p.caps_grammars());
        #[cfg(not(feature = "profile"))]
        let capped = false;
        if capped
            || self.cfg.canonical
            || self.cfg.options.self_contained()
            || self.st.prefixes()
            || attrs.iter().any(|(n, _)| is_xmlns(*n).is_some())
        {
            for (n, v) in attrs {
                self.event(&Event::Attribute(*n, *v))?;
            }
            if !self.cfg.options.self_contained() {
                self.commit()?;
            }
            return Ok(());
        }

        self.commit()?;
        let sort_names = self.sort_names();
        let mut order = core::mem::take(&mut self.tag.order);
        attributes::sort_attrs(&mut order, attrs.len(), |a, b| {
            let (a, b) = (attrs[a].0, attrs[b].0);
            let rank = |n| attributes::attr_rank(n, sort_names);
            rank(a).cmp(&rank(b)).then_with(|| match sort_names {
                true => attributes::by_name(a, b),
                false => core::cmp::Ordering::Equal,
            })
        });
        for &i in &order {
            let (n, v) = &attrs[i];
            self.events += 1;
            if let Err(e) = self.write_attr(*n, v) {
                self.poisoned = true;
                return Err(e);
            }
        }
        self.tag.order = order;
        Ok(())
    }

    /// The HTML parser has the whole tag and supplies its attributes
    /// in wire order. It can lend their values until they are written.
    #[cfg(all(feature = "html5ever", feature = "xhtml5"))]
    pub(crate) fn parsed_tag<'a>(
        &mut self,
        name: Name<'_>,
        attrs: impl Iterator<Item = (&'a str, alloc::borrow::Cow<'a, str>)>,
    ) -> Result<()> {
        let (term, code) = self.start_production(name)?;
        self.open_element(term, code, name)?;
        self.unmarked = None; // the last commit's element is not this one
        self.events += 1;
        for (local, value) in attrs {
            self.write_attr(Name::local(local), &Value::Str(&value))?;
            self.events += 1;
        }
        Ok(())
    }
}
