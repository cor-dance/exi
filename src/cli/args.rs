// src/cli/args.rs
//
// Command-line arguments
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use std::io::{BufWriter, Read, Write};

use exi::{Coding, Header, Options, Preserve, WriterConfig};

use crate::Res;

#[derive(Default)]
pub(crate) struct Args {
    pub(crate) files: Vec<String>,
    pub(crate) out: Option<String>,
    pub(crate) dir: Option<String>,
    pub(crate) schemas: Vec<String>,
    pub(crate) preserve: Preserve,
    pub(crate) bare: bool,
    pub(crate) non_strict: bool,
    pub(crate) html: bool,
    pub(crate) xhtml5: bool,
    pub(crate) json: bool,
    pub(crate) exi2: bool,
    pub(crate) by_digest: bool,
    pub(crate) no_schema: bool,
    pub(crate) top: Option<usize>,
    pub(crate) cookie: bool,
    pub(crate) coding: Option<Coding>,
    pub(crate) block: Option<u32>,
    pub(crate) level: Option<u32>,
    pub(crate) canonical: bool,
    pub(crate) utc_time: bool,
    pub(crate) exact: bool,
    pub(crate) max_enum: Option<usize>,
}

impl Args {
    pub(crate) fn parse(args: &[String]) -> Res<Args> {
        let mut a = Args::default();
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            // `--name=value` is `--name value`.
            let (x, mut inline) = match arg.split_once('=') {
                Some((k, v)) if k.starts_with("--") => (k, Some(v.to_owned())),
                _ => (arg.as_str(), None),
            };
            let mut value = |name: &str| match inline.take() {
                Some(v) => Ok(v),
                None => it
                    .next()
                    .cloned()
                    .ok_or_else(|| format!("{name} needs a value")),
            };
            match x {
                "-o" | "--output" => a.out = Some(value(x)?),
                "-d" | "--dir" => a.dir = Some(value(x)?),
                "-s" | "--schema" => a.schemas.push(value(x)?),
                "-p" | "--preserve" => a.preserve = preserve(&value(x)?)?,
                "--bare" => a.bare = true,
                "--non-strict" => a.non_strict = true,
                "--html" => a.html = true,
                "--xhtml5" => a.xhtml5 = true,
                "--json" => a.json = true,
                "--exi2" => a.exi2 = true,
                "--by-digest" => a.by_digest = true,
                "--no-schema" => a.no_schema = true,
                "--top" => {
                    a.top = Some(
                        value(x)?
                            .parse()
                            .map_err(|_| "--top needs a number")?,
                    )
                }
                "--cookie" => a.cookie = true,
                "-c" | "--coding" => a.coding = Some(coding(&value(x)?)?),
                "--canonical" => a.canonical = true,
                "--utc-time" => a.utc_time = true,
                "--block" => {
                    a.block = Some(
                        value(x)?
                            .parse()
                            .map_err(|_| "--block needs a number from 1")?,
                    )
                }
                "--level" => {
                    a.level =
                        Some(value(x)?.parse().map_err(
                            |_| "--level needs a number from 0 to 9",
                        )?)
                }
                "--exact" => a.exact = true,
                "--max-enum" => {
                    a.max_enum = Some(
                        value(x)?
                            .parse()
                            .map_err(|_| "--max-enum needs a number")?,
                    )
                }
                "-" => a.files.push(arg.clone()),
                s if s.starts_with('-') => {
                    return Err(format!(
                        "unknown option `{s}` (try `exi help`)"
                    )
                    .into());
                }
                _ => a.files.push(arg.clone()),
            }
            if inline.is_some() {
                return Err(format!("{x} takes no value").into());
            }
        }
        Ok(a)
    }

    /// The one input file, or standard input.
    pub(crate) fn input(&self) -> Res<Box<dyn Read>> {
        match self.files.as_slice() {
            [] => Ok(Box::new(std::io::stdin().lock())),
            [f] if f == "-" => Ok(Box::new(std::io::stdin().lock())),
            [f] => Ok(Box::new(
                std::fs::File::open(f).map_err(|e| format!("{f}: {e}"))?,
            )),
            _ => Err("give one input file".into()),
        }
    }

    pub(crate) fn output(&self) -> Res<Box<dyn Write>> {
        match self.out.as_deref() {
            None | Some("-") => {
                Ok(Box::new(BufWriter::new(std::io::stdout().lock())))
            }
            Some(f) => Ok(Box::new(BufWriter::new(
                std::fs::File::create(f).map_err(|e| format!("{f}: {e}"))?,
            ))),
        }
    }
}

impl Args {
    /// Options from the flags: coding, strict, preserve, block size.
    pub(crate) fn options(&self, informed: bool) -> exi::OptionsBuilder {
        let b = Options::builder()
            .coding(self.coding.unwrap_or(Coding::ByteAligned))
            .strict(informed && !self.non_strict)
            .preserve(self.preserve);
        match self.block {
            Some(n) => b.block_size(n),
            None => b,
        }
    }
    /// `o` with the coding and block size the flags give, when they
    /// give them.
    pub(crate) fn recoded(&self, o: Options) -> Res<Options> {
        let mut b = o.to_builder();
        if let Some(c) = self.coding {
            b = b.coding(c);
        }
        if let Some(n) = self.block {
            b = b.block_size(n);
        }
        Ok(b.build()?)
    }
    /// The flags given that only describe a header without options.
    pub(crate) fn header_flags(&self) -> Vec<&'static str> {
        [
            (self.coding.is_some(), "--coding"),
            (self.preserve != Preserve::empty(), "--preserve"),
            (self.block.is_some(), "--block"),
            (self.non_strict, "--non-strict"),
            (self.bare, "--bare"),
        ]
        .into_iter()
        .filter_map(|(given, flag)| given.then_some(flag))
        .collect()
    }
    pub(crate) fn writer_config<'g>(
        &self,
        opts: Options,
        g: &'g exi::grammar::Grammars<'g>,
    ) -> WriterConfig<'g> {
        let header = if self.bare {
            Header::Bare { cookie: self.cookie }
        } else {
            Header::WithOptions { cookie: self.cookie }
        };
        let c = WriterConfig::new(opts, g)
            .header(header)
            .canonical(self.canonical)
            .utc_time(self.utc_time);
        match self.level {
            Some(l) => c.deflate_level(l),
            None => c,
        }
    }
}

pub(crate) fn coding(name: &str) -> Res<Coding> {
    Ok(match name {
        "byte" | "byte-aligned" => Coding::ByteAligned,
        "bit" | "bit-packed" => Coding::BitPacked,
        "pre" | "pre-compression" => Coding::PreCompression,
        "compression" | "deflate" => Coding::Compression,
        _ => {
            return Err(format!(
                "unknown --coding `{name}`: use byte, bit, pre or compression"
            )
            .into());
        }
    })
}

pub(crate) fn preserve(list: &str) -> Res<Preserve> {
    let mut p = Preserve::empty();
    for w in list.split(',').map(str::trim).filter(|w| !w.is_empty()) {
        p |= match w {
            "comments" => Preserve::COMMENTS,
            "pis" => Preserve::PIS,
            "dtd" => Preserve::DTD,
            "prefixes" => Preserve::PREFIXES,
            "lexical" => Preserve::LEXICAL_VALUES,
            "all" => Preserve::all(),
            _ => return Err(format!("unknown --preserve item `{w}`: use comments, pis, dtd, prefixes, lexical or all").into()),
        };
    }
    Ok(p)
}
