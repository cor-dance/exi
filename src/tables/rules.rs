// src/tables/rules.rs
//
// The options that govern value partitions
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

/// The stream options that govern value partitions (R4, R6, R11).
///
/// [`unbounded`](ValueRules::unbounded) is EXI's default: no capacity,
/// no maximum length, local partitions on.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ValueRules {
    pub(super) capacity: Option<u32>,
    pub(super) max_length: Option<u32>,
    pub(super) local_partitions: bool,
}

impl ValueRules {
    pub const fn unbounded() -> Self {
        ValueRules { capacity: None, max_length: None, local_partitions: true }
    }
    /// `valuePartitionCapacity`: `None` for no limit.
    pub const fn capacity(self, n: Option<u32>) -> Self {
        ValueRules { capacity: n, ..self }
    }
    /// `valueMaxLength`, in characters: `None` for no limit.
    pub const fn max_length(self, n: Option<u32>) -> Self {
        ValueRules { max_length: n, ..self }
    }
    /// `localValuePartitions` (EXI Profile §4).
    #[cfg(feature = "profile")]
    pub const fn local_partitions(self, on: bool) -> Self {
        ValueRules { local_partitions: on, ..self }
    }
    pub const fn get_local_partitions(&self) -> bool {
        self.local_partitions
    }
    pub const fn get_capacity(&self) -> Option<u32> {
        self.capacity
    }

    /// R4: is the literal `s` added to the tables?
    pub fn keeps(&self, s: &str) -> bool {
        let short = match self.max_length {
            // At most a character per byte: most need no count.
            Some(max) => {
                let max = max as usize;
                s.len() <= max || s.chars().count() <= max
            }
            None => true,
        };
        self.capacity != Some(0) && !s.is_empty() && short
    }
}
