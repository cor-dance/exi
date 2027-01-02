// src/exi2/seed.rs
//
// Names and values that documents start with
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use alloc::string::String;
use alloc::vec::Vec;

use crate::{AsName, OwnedName};

/// Names and values the string tables of a document start with, as if
/// they had come before it.
///
/// Small messages repeat names and addresses. Both ends of a connection
/// keep the same `Seed` for a direction and change it in the same way
/// after each document; then a repeated string is a number from its
/// first use. The application decides what to remember, and how the
/// peers agree to do so: the stream does not say that it is seeded.
///
/// It keeps the names and values used last, up to a limit for each. The
/// tables get them oldest first: each name that is not in the initial
/// entries, then each value for its name.
///
/// The length of a document tells whether a string in it was seeded. An
/// attacker who can add to a seed and see lengths can guess at the rest
/// of it, so keep secrets out.
///
/// ```
/// use exi::exi2::{DocumentConfig, Seed, StreamConfig, StreamReader, StreamWriter};
/// use exi::{Event, EventSink, Options, Step};
/// let mut w = StreamWriter::new(Vec::new())?;
/// let mut r: StreamReader = StreamReader::new(StreamConfig::new())?;
/// *w.seed_mut() = Seed::new(256);
/// *r.seed_mut() = Seed::new(256);
/// let mut sizes = Vec::new();
/// for _ in 0..2 {
///     w.start_document(DocumentConfig::new(Options::default()))?;
///     w.start_element("iq")?;
///     w.attribute("to", "example.org")?;
///     w.end_element()?;
///     w.end_document()?;
///     let message = std::mem::take(w.sink_mut());
///     r.feed(&message);
///     while let Step::Event(e, _) = r.next()? {
///         if let Event::Attribute(n, _) = e { assert_eq!(n.local_name(), "to"); }
///     }
///     sizes.push(message.len());
///     // Both ends remember the same.
///     for seed in [w.seed_mut(), r.seed_mut()] {
///         seed.name("iq");
///         seed.name("to");
///         seed.value("to", "example.org");
///     }
/// }
/// assert_eq!(sizes, [23, 7]);                 // the first with the version
/// # Ok::<(), exi::Error>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seed {
    limit: usize,
    /// Both oldest first.
    pub(crate) names: Vec<OwnedName>,
    pub(crate) values: Vec<(OwnedName, String)>,
}

impl Seed {
    /// An empty seed that keeps up to `limit` names and as many values.
    /// The [default](Default) keeps none.
    ///
    /// ```
    /// use exi::exi2::Seed;
    /// let mut seed = Seed::new(0);
    /// seed.name("a");
    /// assert_eq!(seed, Seed::default());
    /// ```
    pub fn new(limit: usize) -> Seed {
        Seed { limit, ..Seed::default() }
    }

    /// Remembers a name as the one used last. Its prefix is ignored.
    ///
    /// ```
    /// use exi::exi2::Seed;
    /// let mut seed = Seed::new(2);
    /// for name in ["a", "b", "a", "c"] { seed.name(name); }
    /// let mut same = Seed::new(2);
    /// for name in ["a", "c"] { same.name(name); }
    /// assert_eq!(seed, same);
    /// ```
    pub fn name(&mut self, name: impl AsName) {
        let n = name.as_name();
        let same =
            |x: &OwnedName| x.uri == n.uri() && x.local == n.local_name();
        let old = self.names.iter().position(same);
        let new = OwnedName::new(n.uri(), n.local_name());
        last(&mut self.names, old, new, self.limit);
    }

    /// Remembers a value as the one used last, for the attribute or
    /// element `name`. A value is kept once, for the name it had last.
    /// That name is not remembered with it.
    ///
    /// ```
    /// use exi::exi2::Seed;
    /// let mut seed = Seed::new(8);
    /// seed.value("from", "a@example.org");
    /// seed.value("to", "a@example.org");
    /// let mut same = Seed::new(8);
    /// same.value("to", "a@example.org");
    /// assert_eq!(seed, same);
    /// ```
    pub fn value(&mut self, name: impl AsName, text: &str) {
        let n = name.as_name();
        let old = self.values.iter().position(|(_, x)| x == text);
        let new = (OwnedName::new(n.uri(), n.local_name()), text.into());
        last(&mut self.values, old, new, self.limit);
    }
}

/// Puts `new` last in the place of `old`, and drops the first entry
/// over `limit`.
fn last<T>(list: &mut Vec<T>, old: Option<usize>, new: T, limit: usize) {
    if let Some(i) = old {
        list.remove(i);
    }
    list.push(new);
    if list.len() > limit {
        list.remove(0);
    }
}
