// src/exi2/sensitive.rs
//
// Masks for sensitive values
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! The keys of one direction of a stream, and what they do to a value.
//! The rules are in the docs of [`exi2`](crate::exi2).

use core::cell::Cell;

use sha2::{Digest, Sha256};

/// The key of the next sensitive value.
#[derive(Clone)]
pub(crate) struct Masks {
    key: [u8; 32],
    /// The key was used for a value that is not yet known to be whole.
    used: Cell<bool>,
}

impl Masks {
    pub(crate) fn new(key: [u8; 32]) -> Masks {
        Masks { key, used: Cell::new(false) }
    }

    /// Masks `value`, or takes the mask off. The key stays until
    /// [`advance`](Self::advance): a reader can come here again with
    /// the same value, when more input has arrived.
    pub(crate) fn apply(&self, value: &mut [u8]) {
        for (n, part) in (0u32..).zip(value.chunks_mut(32)) {
            let mask = hmac(&self.key, &[b"mask", &n.to_be_bytes()]);
            part.iter_mut().zip(mask).for_each(|(a, b)| *a ^= b);
        }
        self.used.set(true);
    }

    /// Goes on to the next key if this one was used.
    #[inline]
    pub(crate) fn advance(&mut self) {
        if self.used.take() {
            self.key = hmac(&self.key, &[b"next"]);
        }
    }
}

/// HMAC-SHA-256 (RFC 2104) of `parts`, one after the other.
fn hmac(key: &[u8; 32], parts: &[&[u8]]) -> [u8; 32] {
    let start = |pad: u8| {
        let mut block = [pad; 64];
        block.iter_mut().zip(key).for_each(|(a, b)| *a ^= b);
        Sha256::new_with_prefix(block)
    };
    let inner = parts.iter().fold(start(0x36), |h, p| h.chain_update(p));
    start(0x5c).chain_update(inner.finalize()).finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_as_python_makes_them() {
        // hmac.digest(bytes(range(32)), b"mask" + bytes(4), "sha256"),
        // then with the key hmac.digest(bytes(range(32)), b"next",
        // "sha256").
        let mut m = Masks::new(core::array::from_fn(|i| i as u8));
        for want in [FIRST, SECOND] {
            let mut v = [0; 4];
            m.apply(&mut v);
            assert_eq!(v, want);
            m.advance();
            m.advance();
        }
    }
    const FIRST: [u8; 4] = [0x35, 0x8d, 0x2f, 0x3e];
    const SECOND: [u8; 4] = [0xb5, 0x44, 0xf0, 0x4f];
}
