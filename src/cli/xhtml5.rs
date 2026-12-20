// src/cli/xhtml5.rs
//
// exi xhtml5 report and suggest
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

#[cfg(all(feature = "xhtml5", feature = "html5ever"))]
use std::io::{Read, Write};

#[allow(unused_imports)]
use crate::needs;
use crate::{Args, Res};

/// `exi xhtml5 report|suggest PAGE.html ...`
#[cfg(all(feature = "xhtml5", feature = "html5ever"))]
pub(crate) fn xhtml5(a: &Args) -> Res<()> {
    use exi::{DeviationKind, Deviations};
    let (cmd, pages) = a
        .files
        .split_first()
        .ok_or("exi xhtml5 report|suggest PAGE.html ...")?;
    if pages.is_empty() {
        return Err("give one or more pages".into());
    }
    let mut all = Deviations::default();
    for p in pages {
        let mut b = Vec::new();
        if p == "-" {
            std::io::stdin().lock().read_to_end(&mut b)?;
        } else {
            b = std::fs::read(p).map_err(|e| format!("{p}: {e}"))?;
        }
        all.merge(
            &exi::html::profile::report(
                &String::from_utf8_lossy(&b),
                exi::html::profile::LATEST,
            )
            .map_err(|e| format!("{p}: {e}"))?,
        );
    }
    let local = |c: &str| c.rsplit('}').next().unwrap_or(c).to_string();
    let top = a.top.unwrap_or(40);
    let mut out = a.output()?;
    match cmd.as_str() {
        "report" => {
            writeln!(
                out,
                "{:>8}  {:14} {:24} name",
                "count", "kind", "in element"
            )?;
            for (k, el, name, n) in all.iter().take(top) {
                writeln!(
                    out,
                    "{n:>8}  {:14} {:24} {name}",
                    format!("{k:?}"),
                    local(el)
                )?;
            }
            writeln!(out, "{} in all, {} pages", all.total(), pages.len())?;
        }
        "suggest" => {
            // Names the next version could declare: elements in the
            // XHTML namespace, and attributes other than data-* and
            // aria-* (AT(*) is meant for those).
            let mut elements: std::collections::BTreeMap<String, u64> =
                Default::default();
            let mut attrs: std::collections::BTreeMap<(String, String), u64> =
                Default::default();
            for (k, el, name, n) in all.iter() {
                match k {
                    DeviationKind::Element
                        if name
                            .starts_with("{http://www.w3.org/1999/xhtml}") =>
                    {
                        *elements.entry(local(name)).or_default() += n
                    }
                    DeviationKind::Attribute
                        if name.starts_with("{}")
                            && !name.starts_with("{}data-")
                            && !name.starts_with("{}aria-") =>
                    {
                        *attrs.entry((local(name), local(el))).or_default() +=
                            n
                    }
                    _ => {}
                }
            }
            let mut e: Vec<_> = elements.into_iter().collect();
            e.sort_by_key(|x| std::cmp::Reverse(x.1));
            writeln!(
                out,
                "<!-- elements to declare (count): add a global element and a ref in the Flow choice -->"
            )?;
            for (name, n) in e.iter().take(top) {
                writeln!(
                    out,
                    "<xs:element name=\"{name}\" type=\"Flow\"/>  <!-- {n} -->"
                )?;
            }
            let mut by_attr: std::collections::BTreeMap<
                String,
                (u64, Vec<String>),
            > = Default::default();
            for ((name, el), n) in attrs {
                let x = by_attr.entry(name).or_default();
                x.0 += n;
                x.1.push(el);
            }
            let mut v: Vec<_> = by_attr.into_iter().collect();
            v.sort_by_key(|x| std::cmp::Reverse(x.1.0));
            writeln!(
                out,
                "<!-- attributes to declare (count; elements): on the element's type, or in the global group when on many -->"
            )?;
            for (name, (n, els)) in v.iter().take(top) {
                writeln!(
                    out,
                    "<xs:attribute name=\"{name}\" type=\"xs:string\"/>  <!-- {n}; {} -->",
                    els.join(" ")
                )?;
            }
        }
        _ => {
            return Err(format!(
                "unknown xhtml5 command `{cmd}`: report or suggest"
            )
            .into());
        }
    }
    out.flush()?;
    Ok(())
}

#[cfg(not(all(feature = "xhtml5", feature = "html5ever")))]
pub(crate) fn xhtml5(_: &Args) -> Res<()> {
    Err(needs("xhtml5,html5ever", "exi xhtml5"))
}
