// src/strings/arena.rs
//
// The bytes of the global tables
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Chunks of string bytes (see "Representation" and "Soundness rule" in
//! [`strings`](crate::strings)).

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ptr::NonNull;

pub(super) const NO_CHUNK: u32 = u32::MAX;

/// Space for one string and its NUL: `cap` bytes of a chunk.
#[derive(Copy, Clone)]
pub(super) struct Slot {
    pub(super) chunk: u32,
    pub(super) start: u32,
    pub(super) cap: u32,
}

struct Chunk {
    ptr: NonNull<u8>,
    cap: u32,
    /// Live strings and pending reservations in this chunk.
    live: u32,
}

impl Chunk {
    fn new(cap: u32) -> Chunk {
        let b: Box<[u8]> = alloc::vec![0u8; cap as usize].into_boxed_slice();
        // SAFETY: Box::into_raw never returns null.
        let ptr =
            unsafe { NonNull::new_unchecked(Box::into_raw(b) as *mut u8) };
        Chunk { ptr, cap, live: 0 }
    }
}

impl Drop for Chunk {
    fn drop(&mut self) {
        // SAFETY: `ptr` came from `Box::<[u8]>::into_raw` with length
        // `cap`, and is freed once.
        unsafe {
            drop(Box::from_raw(core::ptr::slice_from_raw_parts_mut(
                self.ptr.as_ptr(),
                self.cap as usize,
            )))
        }
    }
}

pub(super) struct Arena {
    chunks: Vec<Option<Chunk>>,
    chunk_bytes: u32,
    /// The chunk being appended to, and where.
    current: u32,
    write_pos: u32,
}

impl Arena {
    pub(super) fn new(chunk_bytes: u32) -> Arena {
        Arena {
            chunks: Vec::new(),
            chunk_bytes,
            current: NO_CHUNK,
            write_pos: 0,
        }
    }

    fn chunk(&self, chunk: u32) -> &Chunk {
        self.chunks[chunk as usize].as_ref().expect("chunk")
    }

    /// Live strings and pending reservations in `chunk`.
    pub(super) fn live(&mut self, chunk: u32) -> &mut u32 {
        &mut self.chunks[chunk as usize].as_mut().expect("chunk").live
    }

    fn put_chunk(&mut self, c: Chunk) -> u32 {
        if let Some(i) = self.chunks.iter().position(Option::is_none) {
            self.chunks[i] = Some(c);
            i as u32
        } else {
            self.chunks.push(Some(c));
            (self.chunks.len() - 1) as u32
        }
    }

    /// Fresh contiguous space of `cap` bytes. `idle` is called with the
    /// number of a chunk that is released to make it.
    pub(super) fn alloc(&mut self, cap: u32, idle: impl FnOnce(u32)) -> Slot {
        if cap > self.chunk_bytes {
            let chunk = self.put_chunk(Chunk::new(cap));
            return Slot { chunk, start: 0, cap };
        }
        let old = self.current;
        let current = self.chunks.get(old as usize).and_then(Option::as_ref);
        if current.is_none_or(|c| c.cap - self.write_pos < cap) {
            if current.is_some_and(|c| c.live == 0) {
                // The current chunk holds nothing: release it rather
                // than keep an empty one.
                self.chunks[old as usize] = None;
                idle(old);
            }
            self.current = self.put_chunk(Chunk::new(self.chunk_bytes));
            self.write_pos = 0;
        }
        let start = self.write_pos;
        self.write_pos += cap;
        Slot { chunk: self.current, start, cap }
    }

    /// Takes the first `used` bytes of `slot` when it is the last
    /// allocation of the current chunk, and otherwise all of it.
    pub(super) fn shrink(&mut self, slot: Slot, used: u32) -> Slot {
        if slot.chunk != self.current
            || self.write_pos != slot.start + slot.cap
        {
            return slot;
        }
        self.write_pos = slot.start + used;
        Slot { cap: used, ..slot }
    }

    /// Releases a chunk that holds nothing. The current one is kept,
    /// empty.
    pub(super) fn empty(&mut self, chunk: u32) {
        if chunk == self.current {
            self.write_pos = 0;
        } else {
            self.chunks[chunk as usize] = None;
        }
    }

    /// [`empty`](Self::empty) for every chunk that holds nothing.
    pub(super) fn empty_all(&mut self) {
        for chunk in 0..self.chunks.len() {
            if self.chunks[chunk].as_ref().is_some_and(|c| c.live == 0) {
                self.empty(chunk as u32);
            }
        }
    }

    /// A pointer to the start of a slot, made from the chunk's own
    /// pointer, so C-style readers may read the NUL.
    pub(super) fn ptr(&self, slot: Slot) -> *const u8 {
        // SAFETY: `start` lies inside the chunk.
        unsafe { self.chunk(slot.chunk).ptr.as_ptr().add(slot.start as usize) }
    }

    /// The first `len` bytes of a slot, which the caller has written.
    pub(super) fn bytes(&self, slot: Slot, len: u32) -> &[u8] {
        // SAFETY: [start, start + len) lies inside the chunk, and is
        // not written while its string has a reference.
        unsafe { core::slice::from_raw_parts(self.ptr(slot), len as usize) }
    }

    /// Writes `data` at `at` in a slot.
    pub(super) fn write(&mut self, slot: Slot, at: u32, data: &[u8]) {
        debug_assert!(at as usize + data.len() <= slot.cap as usize);
        let c = self.chunk(slot.chunk);
        // SAFETY: the destination is free or reserved space inside the
        // chunk; no `&str` points at it (module documentation,
        // "Soundness rule").
        unsafe {
            core::ptr::copy_nonoverlapping(
                data.as_ptr(),
                c.ptr.as_ptr().add((slot.start + at) as usize),
                data.len(),
            )
        }
    }

    /// The chunks allocated, and their bytes.
    pub(super) fn size(&self) -> (u32, u64) {
        self.chunks
            .iter()
            .flatten()
            .fold((0, 0), |(n, bytes), c| (n + 1, bytes + c.cap as u64))
    }
}
