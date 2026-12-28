// src/header/options_doc/write.rs
//
// Writing the options document
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use super::Exi2;
use crate::coding::Encoder;
use crate::coding::datatypes::{write_chars, write_uint};
use crate::header::S;
use crate::options::{Coding, Preserve, SchemaId};
use crate::{Options, Result};

/// Writes the code `pos` of a state with `n` productions.
fn code<E: Encoder>(e: &mut E, pos: u32, n: u32) -> Result<()> {
    e.nbit(S, pos, crate::coding::width(n))
}

pub(crate) fn write<E: Encoder>(
    e: &mut E,
    o: &Options,
    exi2: Option<&Exi2>,
) -> Result<()> {
    // The productions EXI 2 adds to a state of uncommon or preserve.
    let more = u32::from(exi2.is_some());
    let xml_1_1 = exi2.is_some_and(|x| x.xml_1_1);
    let embed = exi2.is_some_and(|x| x.embed);
    let grammar = exi2.map_or(0, |x| x.grammar);
    let byte_or_pre =
        matches!(o.coding(), Coding::ByteAligned | Coding::PreCompression);
    #[cfg(feature = "profile")]
    let profile = o.profile().filter(|p| *p != crate::ExiProfile::unbounded());
    #[cfg(feature = "profile")]
    let has_profile = profile.is_some();
    #[cfg(not(feature = "profile"))]
    let has_profile = false;
    let uncommon = byte_or_pre
        || embed
        || has_profile
        || o.self_contained()
        || o.value_max_length().is_some()
        || o.value_partition_capacity().is_some();
    let preserve = o.preserve() != Preserve::empty() || xml_1_1;
    // blockSize has an effect only with compression and
    // pre-compression, so it is sent only then (EXIficient does the
    // same).
    let block = o.block_size() != 1_000_000
        && matches!(o.coding(), Coding::Compression | Coding::PreCompression);
    let lesscommon = uncommon || preserve || block;
    let compression = o.coding() == Coding::Compression;
    let common = compression
        || o.fragment()
        || o.schema_id() != &SchemaId::Absent
        || grammar != 0;

    code(e, 0, 2)?; // Doc: SE(header)
    // Header0..3: lesscommon, common, strict, EE
    let mut h = 0;
    if lesscommon {
        code(e, 0, 4)?;
        h = 1;
        let mut l = 0; // Less0..3: uncommon, preserve, blockSize, EE
        if uncommon {
            code(e, 0, 4)?;
            l = 1;
            // Unc0 has 7 productions (alignment …
            // datatypeRepresentationMap, SE(*), EE); Unc1..5 drop the
            // earlier SEs and SE(*). EE is last in each. EXI 2 has
            // embed before SE(*) and EE; Unc5 follows it.
            let unc_n = [7u32, 5, 4, 3, 2, 0].map(|n| n + more);
            let mut u = 0usize;
            #[cfg(feature = "profile")]
            if let Some(p) = profile {
                // EXI Profile §5: <exi:p xsi:type="xsd:decimal"> in Unc0 SE(*).
                code(e, 5 + more, 7 + more)?; // Unc0: SE(*) (stays in Unc0)
                code(e, 5, 8)?; // exi URI hit (4 + 1 = 5 in 3 bits)
                write_uint(e, S, 2)?; // local-name miss: len("p") + 1
                write_chars(e, S, "p")?;
                code(e, 1, 4)?; // built-in StartTagContent: AT(*) = 0.1
                code(e, 3, 8)?; // xsi URI hit (2 + 1 = 3 in 3 bits)
                write_uint(e, S, 0)?; // local-name hit
                e.nbit(S, 1, 1)?; // xsi:type index 1
                code(e, 4, 8)?; // xsd URI hit (3 + 1 = 4 in 3 bits)
                write_uint(e, S, 0)?; // local-name hit
                e.nbit(S, 19, 6)?; // xsd:decimal index 19
                // Sign: 0 (positive) = localValuePartitions off; 1 (negative) = on.
                e.nbit(S, u32::from(p.local_value_partitions), 1)?;
                for max in [p.max_builtin_grammars, p.max_builtin_productions]
                {
                    write_uint(e, S, max.map_or(0, |n| n as u64 + 1))?;
                }
                // EE of exi:p in xsd:decimal simpleContent is 0 bits.
            }
            let go = |e: &mut E, target: usize, u: &mut usize| -> Result<()> {
                // In Unc0, SE(alignment) is 0; in Unc_k the SE leading
                // to Unc_t is t - k - 1.
                code(e, (target - *u - 1) as u32, unc_n[*u])?;
                *u = target;
                Ok(())
            };
            if byte_or_pre {
                go(e, 1, &mut u)?;
                code(
                    e,
                    if o.coding() == Coding::ByteAligned { 0 } else { 1 },
                    2,
                )?; // Align0
                // byte / pre-compress: EE (0 bits); Align1: EE (0 bits)
            }
            if o.self_contained() {
                go(e, 2, &mut u)?; // selfContained: EE (0 bits)
            }
            if let Some(n) = o.value_max_length() {
                go(e, 3, &mut u)?;
                write_uint(e, S, n as u64)?; // UInt0: CH; UInt1: EE
            }
            if let Some(n) = o.value_partition_capacity() {
                go(e, 4, &mut u)?;
                write_uint(e, S, n as u64)?;
            }
            if embed {
                code(e, 5 - u as u32, unc_n[u])?;
                u = 5;
            }
            code(e, unc_n[u] - 1, unc_n[u])?;
        }
        if preserve {
            code(e, 1 - l, 4 - l)?;
            l = 2;
            let flags = [
                Preserve::DTD,
                Preserve::PREFIXES,
                Preserve::LEXICAL_VALUES,
                Preserve::COMMENTS,
                Preserve::PIS,
            ];
            let mut at = 0u32; // flags before `at` are behind us
            let kept = flags.iter().map(|f| o.preserve().contains(*f));
            for (i, on) in (0..).zip(kept.chain([xml_1_1])) {
                if on {
                    code(e, i - at, 6 + more - at)?; // flag element: EE (0 bits)
                    at = i + 1;
                }
            }
            code(e, 5 + more - at, 6 + more - at)?;
        }
        if block {
            code(e, 2 - l, 4 - l)?;
            l = 3;
            write_uint(e, S, o.block_size() as u64)?;
        }
        code(e, 3 - l, 4 - l)?;
    }
    if common {
        code(e, 1 - h, 4 - h)?;
        h = 2;
        let mut c = if compression {
            code(e, 0, 4)?;
            1
        } else {
            0
        };
        if o.fragment() {
            code(e, 1 - c, 4 - c)?;
            c = 2;
        }
        if !matches!(o.schema_id(), SchemaId::Absent) || grammar != 0 {
            code(e, 2 - c, 4 - c)?;
            c = 3;
        }
        match o.schema_id() {
            // Sid0 has CH (0); strict adds AT(xsi:nil) after it (1.0,
            // EXI §8.5.4.4.2).
            SchemaId::Nil => {
                code(e, 1, 2)?; // Sid0: AT(xsi:nil)
                e.nbit(S, 1, 1)?; // true; then EE (0 bits)
            }
            SchemaId::BuiltinTypes => {
                code(e, 0, 2)?; // Sid0: CH
                write_uint(e, S, 2)?; // literal of 0 characters
            }
            SchemaId::Id(s) => {
                code(e, 0, 2)?;
                write_uint(e, S, s.chars().count() as u64 + 2)?;
                write_chars(e, S, s)?;
            }
            SchemaId::Absent if grammar != 0 => {
                write_uint(e, S, grammar as u64)?;
            }
            SchemaId::Absent => {}
        }
        code(e, 3 - c, 4 - c)?;
    }
    if o.strict() {
        code(e, 2 - h, 4 - h)?;
        h = 3;
    }
    code(e, 3 - h, 4 - h)?;
    Ok(()) // DocEnd: ED (0 bits)
}
