// src/cli/main.rs
//
// Command line exi tool
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! `exi`: the command-line tool for the `exi` crate.
//!
//! Every command is always listed. A command or option that needs a
//! crate feature this build does not have fails with a message naming
//! the feature to build with.
//!
//! ```text
//! cargo build --release --features xsd,dom   # everything: xml, xsd, dom
//! exi help
//! ```

use std::process::ExitCode;

mod args;
mod decode;
mod encode;
mod exi2;
mod html;
mod info;
mod schema;
mod xhtml5;

use args::Args;
use decode::decode;
use encode::encode;
use html::xhtml;
use info::{features, info};
use schema::{compile, digest, exig_xml, learn};
use xhtml5::xhtml5;

const USAGE: &str = "\
exi: Efficient XML Interchange (W3C EXI 1.0) from the command line

usage:
  exi encode [options] [IN.xml] [-o OUT.exi]     XML text to EXI
  exi encode --exi2 [options] [IN.xml ...] [-o OUT.exi]
                                                 XML text to EXI 2   (feature exi2)
  exi decode [options] [IN.exi] [-o OUT.xml]     EXI to XML text
  exi info IN.exi                                the header: options and schema
  exi compile MAIN.xsd [MORE.xsd ...] -o OUT.exig    XSD to grammars      (feature xsd)
  exi learn [--exact] [--max-enum N] [-d DIR] [-o OUT.exig] DOC.xml ...
                                                 learn a schema from examples (feature dom)
  exi exig IN.exig [-o OUT.xml]                  an .exig file as XML text
  exi xhtml PAGE.html [-o OUT.xhtml]             an HTML page as XHTML      (feature html5ever)
  exi xhtml5 report|suggest [--top N] PAGE.html ... [-o OUT]
                                                 what pages need that the XHTML5 schema
                                                 lacks, the N most common (default 40)
                                                                            (feature xhtml5)
  exi digest SCHEMA ...                          the sha256: name of a schema's grammars
  exi features                                   what this build can do
  exi help | --version

IN and OUT default to standard input and output; `-` names them too.
Options that take a value also take it as `--name=value`.

encode and decode options:
  -s, --schema FILE    an .exig file, or .xsd files (the first is the main one; the
                       others are there for its includes and imports). Repeat for more.
                       With a schema the stream is strict and names the schema's digest.
      --non-strict     with a schema: not strict, so content the schema does not
                       declare still encodes. Any --preserve item then works.
  -p, --preserve LIST  comma-separated: comments, pis, dtd, prefixes, lexical, all.
                       Default none: the smallest stream. Strict streams take only
                       `lexical`.
      --bare           encode: no options in the header (the reader must be told them).
                       decode: the options to assume for a header without them.
      --cookie         encode: start with the `$EXI` cookie.
  -c, --coding NAME    byte (default), bit, pre or compression: byte-aligned,
                       bit-packed, pre-compression (values grouped by name, ready
                       for an outside compressor) or compression (pre-compression
                       and DEFLATE).

decode uses -c, -p, --block and --non-strict only for headers without options,
and says so when the header has them.
      --block N        pre and compression: values per block (default 1000000).
      --level N        compression: the DEFLATE level, 0 to 9 (default 6).
      --canonical      encode: Canonical EXI (EXI C14N): one stream for given events,
                       options and schema. Not with the cookie or -c compression.
      --utc-time       encode, with --canonical: date-times in UTC.
      --html           encode: the input is HTML text, parsed as browsers do.
                       decode: write HTML text.                    (feature html5ever)
      --xhtml5         with the XHTML5 profile's schema and options. encode: the
                       header names the profile, unless --bare. decode: for bare
                       headers; a header that names the profile needs no flag.
                                                                   (feature xhtml5)
      --json           encode: the input is JSON text (W3C EXI for JSON).
                       decode: write JSON text.                    (feature json)

EXI 2 is a draft: a file written today may not be readable later.  (feature exi2)
      --exi2           encode: write EXI 2. One stream can hold several inputs, one
                       document each, and the grammar they share. Without -s the
                       grammar is learned from the inputs       (feature dom), and
                       --exact and --max-enum work as for learn. Indentation is
                       dropped and 120.00 comes back as 120.0; -p all keeps both.
                       decode and info see by themselves that a stream is EXI 2.
                       Several documents are written one after another.
      --by-digest      with --exi2 -s: name the grammar instead of sending it. decode
                       needs it with -s then.
      --no-schema      with --exi2: no grammar. Smaller for one short document.

The default body is byte-aligned: ready for zstd, xz or gzip, which do better on it
than on bit-packed EXI or on the XML text. `-c pre` groups values by name first, which
helps those compressors more; `-c compression` is EXI's own DEFLATE.

  exi encode logo.svg | zstd -19 > logo.svg.exi.zst
  zstd -dc logo.svg.exi.zst | exi decode > logo.svg
";

type Res<T> = Result<T, Box<dyn std::error::Error>>;

pub(crate) const CHUNK: usize = 64 * 1024;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("exi: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Res<()> {
    let Some(cmd) = args.first() else {
        return Err(format!("no command given\n\n{USAGE}").into());
    };
    let a = Args::parse(&args[1..])?;
    match cmd.as_str() {
        "encode" => encode(&a),
        "decode" => decode(&a),
        "info" => info(&a),
        "compile" => compile(&a),
        "learn" => learn(&a),
        "exig" => exig_xml(&a),
        "xhtml" => xhtml(&a),
        "xhtml5" => xhtml5(&a),
        "digest" => digest(&a),
        "features" => {
            features();
            Ok(())
        }
        "help" | "-h" | "--help" => {
            print!("{USAGE}");
            Ok(())
        }
        "--version" | "version" => {
            println!("exi {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        other => {
            Err(format!("unknown command `{other}` (try `exi help`)").into())
        }
    }
}

/// A message for a feature this build does not have.
#[allow(dead_code)]
pub(crate) fn needs(feature: &str, what: &str) -> Box<dyn std::error::Error> {
    format!("{what} needs the `{feature}` feature, which this build does not have; build with `cargo build --release --features {feature}`").into()
}
