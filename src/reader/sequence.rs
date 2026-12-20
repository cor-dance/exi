// src/reader/sequence.rs
//
// How EXI streams follow each other
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use crate::engine::err;
use crate::{Coding, ErrorKind, Options, Result};

/// How streams follow each other (module documentation).
///
/// ```
/// use exi::Sequence;
/// assert_eq!(Sequence::default(), Sequence::Single);
/// ```
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Sequence {
    #[default]
    Single,
    Streams,
    Frames,
}

impl Sequence {
    pub(crate) fn check_options(self, opts: &Options) -> Result<()> {
        if self == Self::Frames
            && !(opts.fragment() && opts.coding() == Coding::ByteAligned)
        {
            return Err(err(
                ErrorKind::Arg,
                "frames need fragment and byte alignment",
            ));
        }
        Ok(())
    }
}
