// src/reader/no_blocks.rs
//
// Reading without pre-compression or compression
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Without the feature `compression`, no stream has blocks: these stand
//! in for `blocks.rs`.

use super::Reader;
use crate::Result;

impl<'g, const N: usize> Reader<'g, N> {
    pub(super) fn blocks(&self) -> bool {
        false
    }
    pub(super) fn inflated(&self) -> bool {
        false
    }
    pub(super) fn in_values(&self) -> bool {
        false
    }
    pub(super) fn can_release(&self) -> bool {
        true
    }
    pub(super) fn popped(&mut self) {}
    pub(super) fn note_deferred(&mut self) {}
    pub(super) fn after_enqueue(&mut self, _is_ed: bool) -> Result<()> {
        Ok(())
    }
    pub(super) fn inflate_stream(&mut self) -> Result<bool> {
        Ok(true)
    }
    pub(super) fn read_values(&mut self) -> Result<bool> {
        Ok(true)
    }
}
