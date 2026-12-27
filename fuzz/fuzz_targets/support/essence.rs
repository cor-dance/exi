//! The content of a document, to compare it before and after EXI.

use exi::OwnedEvent;

/// What schema-less EXI with default options keeps, as text:
/// elements and attributes by namespace and local name (prefixes are
/// not kept), attributes in sorted order, and text, quoted.
pub fn essence(events: Vec<OwnedEvent>) -> Vec<String> {
    let mut buf = vec![0u8; 1 << 16];
    let mut out = Vec::new();
    for e in events {
        match e {
            OwnedEvent::StartElement(n) => {
                let n = n.as_name();
                out.push(format!("<{{{}}}{}", n.uri(), n.local_name()));
            }
            OwnedEvent::EndElement(_) => out.push(">".into()),
            OwnedEvent::Attribute(n, v) => {
                let n = n.as_name();
                let mut v =
                    v.as_value().write_lexical(&mut buf).unwrap().to_string();
                // xsi:type is a QName: its prefix and surrounding
                // whitespace are not kept either.
                if n.is("http://www.w3.org/2001/XMLSchema-instance", "type") {
                    v = v
                        .trim()
                        .rsplit(':')
                        .next()
                        .unwrap_or_default()
                        .to_string();
                }
                out.push(format!("@{{{}}}{}={v}", n.uri(), n.local_name()));
            }
            // Text either side of a comment or PI is one text node
            // once they are dropped.
            OwnedEvent::Characters(v) => {
                let t = v.as_value().write_lexical(&mut buf).unwrap();
                match out.last_mut() {
                    Some(last) if last.starts_with('"') => {
                        last.pop();
                        last.push_str(t);
                        last.push('"');
                    }
                    _ => out.push(format!("\"{t}\"")),
                }
            }
            _ => {}
        }
    }
    // Attribute order is not content: the writer may put xsi:type and
    // xsi:nil first.
    let mut i = 0;
    while i < out.len() {
        let n = out[i..].iter().take_while(|s| s.starts_with('@')).count();
        out[i..i + n].sort();
        i += n.max(1);
    }
    out
}
