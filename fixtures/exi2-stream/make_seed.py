"""Writes seed.tsv: XMPP messages kilo wrote with a dictionary, in order.

    KILO_DIR=../kilo python3 -B fixtures/exi2-stream/make_seed.py

The rules for what to remember are in kilo's XMPP.md.
"""

import json
import os
import sys
from pathlib import Path

KILO = Path(os.environ.get("KILO_DIR", "../kilo"))
sys.path.insert(0, str(KILO))

from kilo import StreamWriter, read_xml  # noqa: E402
from kilo.names import QName  # noqa: E402
from kilo.xmpp import _Dictionary  # noqa: E402


class Sender:
    """One direction, after authentication."""

    def __init__(self):
        self.out = bytearray()
        self.writer = StreamWriter(self.out.extend)
        self.writer._seed = _Dictionary()
        self.out.clear()

    def send(self, xml):
        events = read_xml(xml)
        self.writer.document(events)
        self.writer._seed.learn(events)
        data = bytes(self.out)
        self.out.clear()
        return data.hex()


lines = ["# Messages kilo wrote with a dictionary: sender, document, item."]
senders = {"client": Sender(), "server": Sender(), "churn": Sender()}
for row in json.loads((KILO / "tests/xmpp/shared.json").read_text()):
    hexed = senders[row["sender"]].send(row["xml"])
    assert hexed == row["hex"], row
    lines.append("\t".join([row["sender"], row["xml"], hexed]))

# More names and values than are kept. Then a value stays when the name it
# came with, `to`, has gone.
names = "".join(f'<x{i} k{i}=""/>' for i in range(150))
for xml in [
    *(f'<iq xmlns="jabber:client" to="u{i}" type="get"/>' for i in range(260)),
    f'<iq xmlns="jabber:client">{names}</iq>',
    '<iq xmlns="jabber:client" type="get" to="u259" from="u258"/>',
    '<iq xmlns="jabber:client" to="u3" from="u259"/>',
]:
    lines.append("\t".join(["churn", xml, senders["churn"].send(xml)]))
    if "<x0" in xml:
        seed = senders["churn"].writer._seed
        assert QName("", "to") not in seed.names and "u259" in seed.values
Path(__file__).with_name("seed.tsv").write_text("\n".join(lines) + "\n")
