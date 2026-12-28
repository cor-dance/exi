// src/header/options_doc/read.rs
//
// Reading the options document
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use super::Exi2;
use crate::coding::Decoder;
use crate::coding::bits::BitDecoder;
use crate::coding::datatypes::{read_chars, read_uint};
use crate::header::{S, header_err, unsupported};
use crate::options::{Coding, Preserve, SchemaId};
use crate::{Error, ErrorKind, Limits, Options, Result};

/// Reads the code of a state with `n` productions.
fn choice(d: &mut BitDecoder<'_>, n: u32) -> Result<u32> {
    let v = d.nbit(S, crate::coding::width(n))?;
    if v >= n {
        return Err(header_err("event code beyond the options grammar"));
    }
    Ok(v)
}

fn read_u32(d: &mut BitDecoder<'_>, limits: &Limits) -> Result<u32> {
    let v = read_uint(d, S, limits.get_max_integer_octets())?;
    u32::try_from(v)
        .map_err(|_| header_err("options value beyond unsignedInt"))
}

pub(crate) fn read(
    d: &mut BitDecoder<'_>,
    limits: &Limits,
    mut exi2: Option<&mut Exi2>,
) -> Result<Options> {
    // The productions EXI 2 adds to a state of uncommon or preserve.
    let more = u32::from(exi2.is_some());
    let mut b = Options::builder();
    let mut coding = Coding::BitPacked;
    let mut block_size = 1_000_000;
    if choice(d, 2)? == 1 {
        return Err(unsupported(
            "options document with an unknown root element",
        ));
    }
    let mut h = 0; // Header state
    loop {
        let c = choice(d, 4 - h)? + h; // 0 lesscommon, 1 common, 2 strict, 3 EE
        match c {
            0 => {
                let mut l = 0;
                loop {
                    let c = choice(d, 4 - l)? + l; // 0 uncommon, 1 preserve, 2 blockSize, 3 EE
                    match c {
                        0 => {
                            let mut u = 0u32;
                            loop {
                                // Positions in Unc0: 0 alignment, 1
                                // selfContained, 2 valueMaxLength,
                                // 3 valuePartitionCapacity, 4
                                // datatypeRepresentationMap, 5 SE(*), 6
                                // EE, 7 embed (EXI 2, before SE(*)).
                                let n = more
                                    + match u {
                                        0 => 7,
                                        5 => 0, // after embed
                                        _ => 6 - u,
                                    };
                                let c = choice(d, n)?;
                                let c = if c == n - 1 {
                                    6
                                } else if u == 0 && c == n - 2 {
                                    5
                                } else if c == 5 - u {
                                    7
                                } else {
                                    c + u
                                };
                                match c {
                                    0 => {
                                        coding = if choice(d, 2)? == 0 {
                                            Coding::ByteAligned
                                        } else {
                                            Coding::PreCompression
                                        };
                                        u = 1;
                                    }
                                    1 => {
                                        b = b.self_contained(true);
                                        u = 2;
                                    }
                                    2 => {
                                        b = b.value_max_length(Some(
                                            read_u32(d, limits)?,
                                        ));
                                        u = 3;
                                    }
                                    3 => {
                                        b = b.value_partition_capacity(Some(
                                            read_u32(d, limits)?,
                                        ));
                                        u = 4;
                                    }
                                    4 => {
                                        return Err(unsupported(
                                            "datatypeRepresentationMap in the options",
                                        ));
                                    }
                                    5 => {
                                        #[cfg(feature = "profile")]
                                        {
                                            b = read_profile(d, limits, b)?;
                                            u = 0;
                                            continue;
                                        }
                                        #[cfg(not(feature = "profile"))]
                                        return Err(unsupported(
                                            "user meta-data in the options",
                                        ));
                                    }
                                    7 => {
                                        if let Some(x) = &mut exi2 {
                                            x.embed = true;
                                        }
                                        u = 5;
                                    }
                                    _ => break,
                                }
                            }
                            l = 1;
                        }
                        1 => {
                            let flags = [
                                Preserve::DTD,
                                Preserve::PREFIXES,
                                Preserve::LEXICAL_VALUES,
                                Preserve::COMMENTS,
                                Preserve::PIS,
                            ];
                            let mut p = Preserve::empty();
                            let mut at = 0usize;
                            loop {
                                let i = choice(d, 6 + more - at as u32)?
                                    as usize
                                    + at;
                                if i == 5 + more as usize {
                                    break;
                                }
                                match (flags.get(i), &mut exi2) {
                                    (Some(&flag), _) => p |= flag,
                                    (None, Some(x)) => x.xml_1_1 = true,
                                    (None, None) => {}
                                }
                                at = i + 1;
                            }
                            b = b.preserve(p);
                            l = 2;
                        }
                        2 => {
                            block_size = read_u32(d, limits)?;
                            if block_size == 0 {
                                return Err(header_err("blockSize 0"));
                            }
                            l = 3;
                        }
                        _ => break,
                    }
                }
                h = 1;
            }
            1 => {
                let mut c = 0;
                loop {
                    let k = choice(d, 4 - c)? + c; // 0 compression, 1 fragment, 2 schemaId, 3 EE
                    match k {
                        0 => coding = Coding::Compression,
                        1 => b = b.fragment(true),
                        2 if exi2.is_some() => {
                            let grammar = read_u32(d, limits)?;
                            if let Some(x) = &mut exi2 {
                                x.grammar = grammar;
                            }
                        }
                        2 => {
                            // Sid0: CH (0), AT(xsi:nil) (1.0). A false
                            // xsi:nil returns to Sid0.
                            let mut nil = false;
                            while !nil && choice(d, 2)? == 1 {
                                nil = d.nbit(S, 1)? == 1;
                            }
                            let id = if nil {
                                SchemaId::Nil
                            } else {
                                read_schema_string(d, limits)?
                            };
                            b = b.schema_id(id);
                        }
                        _ => break,
                    }
                    c = k + 1;
                }
                h = 2;
            }
            2 => {
                b = b.strict(true);
                h = 3;
            }
            _ => break,
        }
    }
    b.coding(coding)
        .block_size(block_size)
        .build()
        .map_err(|_| header_err("options that cannot be combined"))
}

fn read_schema_string(
    d: &mut BitDecoder<'_>,
    limits: &Limits,
) -> Result<SchemaId> {
    let v = read_uint(d, S, limits.get_max_integer_octets())?;
    if v < 2 {
        return Err(header_err(
            "schemaId is a string-table hit in fresh tables",
        ));
    }
    let len = v - 2;
    if len > limits.get_max_options_bytes() as u64 {
        return Err(Error::new(
            ErrorKind::Limit,
            "options document longer than max_options_bytes",
        ));
    }
    let mut s = alloc::string::String::new();
    read_chars(d, S, len, &mut s)?;
    Ok(if s.is_empty() {
        SchemaId::BuiltinTypes
    } else {
        SchemaId::Id(s.into())
    })
}

#[cfg(feature = "profile")]
fn read_profile(
    d: &mut BitDecoder<'_>,
    limits: &Limits,
    b: crate::OptionsBuilder,
) -> Result<crate::OptionsBuilder> {
    // Only <exi:p xsi:type="xsd:decimal"> (EXI Profile §5) is
    // supported. The name: exi hit, local-name miss, "p".
    let octets = limits.get_max_integer_octets();
    let mut local = alloc::string::String::new();
    let other = || unsupported("user meta-data in the options");
    if d.nbit(S, 3)? != 5 || read_uint(d, S, octets)? != 2 {
        return Err(other());
    }
    read_chars(d, S, 1, &mut local)?;
    if local != "p" {
        return Err(other());
    }
    // AT(*), then xsi:type and xsd:decimal as hits: URI, 0, local name.
    if choice(d, 4)? != 1
        || (d.nbit(S, 3)?, read_uint(d, S, octets)?, d.nbit(S, 1)?)
            != (3, 0, 1)
        || (d.nbit(S, 3)?, read_uint(d, S, octets)?, d.nbit(S, 6)?)
            != (4, 0, 19)
    {
        return Err(header_err("exi:p without xsi:type=\"xsd:decimal\""));
    }
    let local_value_partitions = d.nbit(S, 1)? != 0;
    // 0: unbounded; else the limit plus 1.
    Ok(b.profile(crate::ExiProfile {
        local_value_partitions,
        max_builtin_grammars: read_u32(d, limits)?.checked_sub(1),
        max_builtin_productions: read_u32(d, limits)?.checked_sub(1),
    }))
}
