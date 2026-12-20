// src/tables/cache.rs
//
// Cache of names lately looked up
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Names lately looked up, so a repeated one costs no hashing.

use super::SessionTables;
use crate::NameId;
use crate::name::GlobalName;

/// The XML reader and EXI writer learn names in the same way. Attribute
/// lookups are grouped by element, independent of attribute order.
/// The EXI reader must allow duplicate literals and uses wire IDs
/// directly.
pub(crate) struct NameCache<const N: usize = 64>(
    [(u64, Option<(NameId, GlobalName)>); N],
);

impl<const N: usize> NameCache<N> {
    pub(crate) fn new() -> Self {
        const { assert!(N >= 2 && N.is_power_of_two()) };
        Self([(0, None); N])
    }

    #[inline]
    pub(crate) fn find(
        &mut self,
        tables: &SessionTables<'_>,
        owner: Option<NameId>,
        uri: u32,
        local: &str,
    ) -> Option<(NameId, GlobalName)> {
        let bytes = local.as_bytes();
        // Zero padding is unambiguous for XML. Check longer names and
        // arbitrary writer input ending in NUL against the session.
        let key = if bytes.len() <= 8 && bytes.last() != Some(&0) {
            // A loop, not `copy_from_slice`: a variable-length copy
            // becomes a call to `memcpy`.
            let mut word = 0u64;
            for (i, &b) in bytes.iter().enumerate() {
                word |= u64::from(b) << (8 * i);
            }
            word
        } else {
            0
        };
        let group = owner.map_or(0, |id| id.local.wrapping_add(1));
        let hash = if key == 0 {
            crate::strings::hash::xorshift32(bytes)
        } else {
            key as u32 ^ (key >> 32) as u32
        };
        let hash = hash
            ^ group.rotate_left(13)
            ^ uri.rotate_left(7)
            ^ (bytes.len() as u32).rotate_left(16);
        let slot =
            (hash.wrapping_mul(0x9e37_79b9) >> (32 - N.ilog2())) as usize;
        if let (cached, Some((id, global))) = self.0[slot] {
            if id.uri == uri
                && cached == key
                && (key != 0 || tables.local_str(uri, id.local) == Some(local))
            {
                return Some((id, global));
            }
        }
        let lid = tables.global_strings_local(local)?;
        let id = NameId { uri, local: tables.find_local(uri, lid)? };
        let global =
            GlobalName { uri: tables.uri_at(false, uri)?, local: lid };
        self.0[slot] = (key, Some((id, global)));
        Some((id, global))
    }
}
