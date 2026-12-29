"""Writes the streams in kilo.tsv again, with Kilo in KILO_DIR.

    KILO_DIR=../kilo python3 -B fixtures/exi2-stream/make.py

The other columns say what to write, so a new case is a line without a stream.
"""

import os
import subprocess
import sys
from pathlib import Path

KILO = os.environ.get("KILO_DIR", "../kilo")
sys.path.insert(0, KILO)

from kilo import Options, StreamWriter, read_xml  # noqa: E402
from kilo.names import QName  # noqa: E402

HERE = Path(__file__).parent


def stream(grammars, number, options, embed, xml):
    """One document, after the grammars it may use."""
    given = {}
    for option in filter(None, options.split(",")):
        name, _, value = option.partition("=")
        given[name] = int(value) if value else True
    length = not given.pop("streamed", False)
    extensions = {}
    for entry in embed.split():
        name, _, n = entry.rpartition("=")
        uri, _, local = name.lstrip("{").rpartition("}")
        extensions[QName(uri, local)] = int(n)
    out = bytearray()
    writer = StreamWriter(out.extend)
    for name in filter(None, grammars.split(",")):
        data = (HERE / f"{name.rstrip('#')}.exig").read_bytes()
        writer.grammar(data, by_digest=name.endswith("#"))
    events = read_xml(xml.encode(), comments=given.get("comments", False),
                      pis=given.get("pis", False))
    writer.document(events, int(number), Options(**given), length=length,
                    extensions=extensions)
    return out.hex()


path = HERE / "kilo.tsv"
_, *lines = path.read_text().splitlines()
commit = subprocess.check_output(
    ["git", "-C", KILO, "rev-parse", "--short=7", "HEAD"], text=True).strip()
out = [f"# Streams kilo {commit} wrote: name, grammars (# by digest), "
       "grammar number, options, embedded names, document, stream."]
for line in lines:
    name, *case = line.split("\t")[:6]
    out.append("\t".join([name, *case, stream(*case)]))
path.write_text("\n".join(out) + "\n")
