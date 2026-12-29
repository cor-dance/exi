#!/usr/bin/env python3
"""Generates synthetic XMPP sessions for benches/codecs.rs: one stanza per line.

    python3 benches/xmpp/gen_sessions.py          # writes benches/xmpp/*.xml

Three kinds of session, each as a training file (for zstd dictionaries and inferred
schemas) and a test file (measured), made with different seeds, users and devices:

| Session  | Stanzas |
|----------|---------|
| chat     | one-to-one chat (XEP-0085 chat states, XEP-0184 receipts, XEP-0333 markers, XEP-0359 ids), carbons (XEP-0280), presence with caps (XEP-0115), pings (XEP-0199) |
| iot      | sensor readouts (XEP-0323), control (XEP-0325), presence |
| commands | ad-hoc commands (XEP-0050) with data forms (XEP-0004), service discovery (XEP-0030) |

The data is synthetic: message text is drawn from a list of common English words with a
Zipf distribution, sensor values follow random walks. Real logged sessions can replace
these files: one stanza per line, newlines inside a stanza written as &#10;.
"""
import base64
import hashlib
import os
import random
import time
import uuid

HERE = os.path.dirname(os.path.abspath(__file__))
N = 1500

WORDS = """the i you to a and it is that of in what for me my have on this be so just
not do are can with we no but know like your was all get if at it's i'm yeah will
go up out about how don't think one now then there good see time ok right want
would back when they them been here really well oh lol from was going he she too
yes did more got some had an could why sure today need thanks work make day only
much sorry also tomorrow tonight people let call because said thing still way say
come look should take something maybe very great love new last any home who night
after first two over even say before find give hey nice tell where off feel little
which most use try down wait am week again long happy over doing other our those
said being every never always around next lunch dinner meeting later early late
soon morning evening weekend friday monday train bus car office coffee phone file
photo link send sent check send update fix bug build test release review merge
branch server client code project plan idea email message problem question answer
""".split()

EMOJI = ["\U0001F600", "\U0001F44D", "\U0001F602", "❤️", "\U0001F389", "\U0001F914"]


def zipf_word(r):
    # Rank-frequency 1/k over the list.
    k = int(len(WORDS) ** r.random())
    return WORDS[min(k, len(WORDS) - 1)]


def sentence(r):
    n = max(1, int(r.lognormvariate(1.7, 0.7)))
    words = [zipf_word(r) for _ in range(n)]
    s = " ".join(words)
    s = s[0].upper() + s[1:]
    if r.random() < 0.1:
        s += " https://example.com/" + "/".join(zipf_word(r) for _ in range(r.randint(1, 3)))
    if r.random() < 0.15:
        s += " " + r.choice(EMOJI)
    return s + r.choice([".", "!", "?", "", ""])


def esc(s):
    return s.replace("&", "&amp;").replace("<", "&lt;").replace("'", "&apos;").replace("\n", "&#10;")


def sid(r):
    return "".join(r.choice("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789") for _ in range(12))


def uid(r):
    return str(uuid.UUID(int=r.getrandbits(128), version=4))


def caps_ver(r):
    return base64.b64encode(hashlib.sha1(str(r.random()).encode()).digest()).decode()


# ----- chat -----

def chat(seed, a, b):
    r = random.Random(seed)
    ra, rb = a + "/" + r.choice(["phone", "laptop", "Conversations.x7k"]), b + "/" + r.choice(["desktop", "Gajim.3f9", "tablet"])
    node = r.choice(["https://conversations.im", "https://gajim.org", "https://dino.im"])
    ver = caps_ver(r)
    out = []
    pending = []
    while len(out) < N:
        frm, to = (ra, rb) if r.random() < 0.5 else (rb, ra)
        x = r.random()
        if x < 0.45:
            mid = uid(r)
            body = esc(sentence(r))
            extra = "<active xmlns='http://jabber.org/protocol/chatstates'/>" if r.random() < 0.7 else ""
            out.append(f"<message xmlns='jabber:client' from='{frm}' to='{to.split('/')[0]}' type='chat' id='{mid}'>"
                       f"<body>{body}</body>{extra}<request xmlns='urn:xmpp:receipts'/>"
                       f"<markable xmlns='urn:xmpp:chat-markers:0'/><origin-id xmlns='urn:xmpp:sid:0' id='{mid}'/></message>")
            pending.append((frm, to, mid, body))
        elif x < 0.6:
            state = r.choice(["composing", "paused", "composing", "inactive"])
            out.append(f"<message xmlns='jabber:client' from='{frm}' to='{to.split('/')[0]}' type='chat' id='{uid(r)}'>"
                       f"<{state} xmlns='http://jabber.org/protocol/chatstates'/><no-store xmlns='urn:xmpp:hints'/></message>")
        elif x < 0.75 and pending:
            f, t, mid, _ = pending.pop(0)
            kind = "<received xmlns='urn:xmpp:receipts' id='{0}'/>" if r.random() < 0.6 else "<displayed xmlns='urn:xmpp:chat-markers:0' id='{0}'/>"
            out.append(f"<message xmlns='jabber:client' from='{t}' to='{f.split('/')[0]}' id='{uid(r)}'>{kind.format(mid)}</message>")
        elif x < 0.83 and pending:
            # A carbon of a message sent from another device.
            f, t, mid, body = pending[-1]
            me = ra.split('/')[0]
            out.append(f"<message xmlns='jabber:client' from='{me}' to='{ra}' type='chat'><sent xmlns='urn:xmpp:carbons:2'>"
                       f"<forwarded xmlns='urn:xmpp:forward:0'><message xmlns='jabber:client' from='{me}/web' to='{b}' type='chat' id='{uid(r)}'>"
                       f"<body>{esc(sentence(r))}</body><active xmlns='http://jabber.org/protocol/chatstates'/></message></forwarded></sent></message>")
        elif x < 0.91:
            show = r.choice(["", "<show>away</show>", "<show>dnd</show>", "<show>xa</show>", "<show>chat</show>"])
            status = f"<status>{esc(sentence(r))}</status>" if r.random() < 0.4 else ""
            out.append(f"<presence xmlns='jabber:client' from='{frm}' to='{to.split('/')[0]}'>{show}{status}"
                       f"<priority>{r.choice([0, 5, 10, 50])}</priority>"
                       f"<c xmlns='http://jabber.org/protocol/caps' hash='sha-1' node='{node}' ver='{ver}'/></presence>")
        else:
            i = sid(r)
            server = frm.split('@')[1].split('/')[0]
            out.append(f"<iq xmlns='jabber:client' from='{frm}' to='{server}' type='get' id='{i}'><ping xmlns='urn:xmpp:ping'/></iq>")
            out.append(f"<iq xmlns='jabber:client' from='{server}' to='{frm}' type='result' id='{i}'/>")
    return out[:N]


# ----- IoT: XEP-0323 sensor data, XEP-0325 control -----

FIELDS = [("Temperature", "°C", 21.0, 0.2, 1), ("Humidity", "%", 45.0, 0.8, 0), ("Pressure", "hPa", 1013.0, 0.3, 1),
          ("CO2", "ppm", 600.0, 12.0, 0), ("Light", "lx", 300.0, 25.0, 0), ("Power", "W", 120.0, 6.0, 1),
          ("Energy", "kWh", 1532.0, 0.05, 2), ("Voltage", "V", 230.0, 0.6, 1)]


def iot(seed, app, devices):
    r = random.Random(seed)
    state = {d: [f[2] + r.uniform(-2, 2) for f in FIELDS] for d in devices}
    relay = {d: False for d in devices}
    t = 1_763_830_000 + r.randint(0, 10_000_000)
    seq = r.randint(1, 1000)
    out = []
    while len(out) < N:
        d = r.choice(devices)
        x = r.random()
        t += r.randint(5, 60)
        if x < 0.75:
            seq += 1
            out.append(f"<iq xmlns='jabber:client' type='get' from='{app}' to='{d}' id='S{seq:05}'>"
                       f"<req xmlns='urn:xmpp:iot:sensordata' seqnr='{seq}' momentary='true'/></iq>")
            out.append(f"<iq xmlns='jabber:client' type='result' from='{d}' to='{app}' id='S{seq:05}'>"
                       f"<accepted xmlns='urn:xmpp:iot:sensordata' seqnr='{seq}'/></iq>")
            ts = time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime(t))
            vals = []
            for i, (name, unit, _, step, dec) in enumerate(FIELDS):
                state[d][i] += r.gauss(0, step)
                if r.random() < 0.85:
                    vals.append(f"<numeric name='{name}' momentary='true' automaticReadout='true' value='{state[d][i]:.{dec}f}' unit='{unit}'/>")
            vals.append(f"<boolean name='Relay' momentary='true' automaticReadout='true' value='{str(relay[d]).lower()}'/>")
            if r.random() < 0.1:
                vals.append(f"<string name='Status' momentary='true' value='{r.choice(['OK', 'OK', 'Warning: filter', 'Calibrating'])}'/>")
            node = d.split('/')[1]
            out.append(f"<message xmlns='jabber:client' from='{d}' to='{app}'><fields xmlns='urn:xmpp:iot:sensordata' seqnr='{seq}' done='true'>"
                       f"<node nodeId='{node}'><timestamp value='{ts}'>{''.join(vals)}</timestamp></node></fields></message>")
        elif x < 0.92:
            relay[d] = not relay[d]
            i = sid(r)
            out.append(f"<iq xmlns='jabber:client' type='set' from='{app}' to='{d}' id='{i}'>"
                       f"<set xmlns='urn:xmpp:iot:control'><boolean name='Relay' value='{str(relay[d]).lower()}'/></set></iq>")
            out.append(f"<iq xmlns='jabber:client' type='result' from='{d}' to='{app}' id='{i}'><setResponse xmlns='urn:xmpp:iot:control'/></iq>")
        else:
            out.append(f"<presence xmlns='jabber:client' from='{d}'><show>{r.choice(['chat', 'away', 'dnd'])}</show>"
                       f"<c xmlns='http://jabber.org/protocol/caps' hash='sha-1' node='http://waher.se/iot' ver='{caps_ver(r)}'/></presence>")
    return out[:N]


# ----- ad-hoc commands with data forms -----

COMMANDS = [
    ("add-user", "Add a User", [("accountjid", "jid-single", "The Jabber ID for the account to be added"),
                                ("password", "text-private", "The password for this account"),
                                ("password-verify", "text-private", "Retype password"),
                                ("email", "text-single", "Email address"),
                                ("given_name", "text-single", "Given name"),
                                ("surname", "text-single", "Family name")]),
    ("delete-user", "Delete User", [("accountjids", "jid-multi", "The Jabber ID(s) to delete")]),
    ("get-user-lastlogin", "Get User Last Login Time", [("accountjid", "jid-single", "The Jabber ID for which to retrieve the last login time")]),
    ("change-user-password", "Change User Password", [("accountjid", "jid-single", "The Jabber ID for this account"),
                                                      ("password", "text-private", "The password for this account")]),
    ("announce", "Send Announcement to Online Users", [("subject", "text-single", "Subject"),
                                                       ("announcement", "text-multi", "Announcement")]),
    ("edit-blacklist", "Edit Blacklist", [("blacklistjids", "jid-multi", "The blacklist")]),
]


def commands(seed, admin, server, domain):
    r = random.Random(seed)
    users = [f"{zipf_word(r)}{r.randint(1, 999)}@{domain}" for _ in range(200)]
    out = []
    while len(out) < N:
        x = r.random()
        if x < 0.15:
            i = sid(r)
            out.append(f"<iq xmlns='jabber:client' type='get' from='{admin}' to='{server}' id='{i}'>"
                       f"<query xmlns='http://jabber.org/protocol/disco#items' node='http://jabber.org/protocol/commands'/></iq>")
            items = "".join(f"<item jid='{server}' node='http://jabber.org/protocol/admin#{c[0]}' name='{c[1]}'/>" for c in COMMANDS)
            out.append(f"<iq xmlns='jabber:client' type='result' from='{server}' to='{admin}' id='{i}'>"
                       f"<query xmlns='http://jabber.org/protocol/disco#items' node='http://jabber.org/protocol/commands'>{items}</query></iq>")
            continue
        name, title, fields = r.choice(COMMANDS)
        node = f"http://jabber.org/protocol/admin#{name}"
        sess = uid(r)
        i = sid(r)
        out.append(f"<iq xmlns='jabber:client' type='set' from='{admin}' to='{server}' id='{i}'>"
                   f"<command xmlns='http://jabber.org/protocol/commands' node='{node}' action='execute'/></iq>")
        form = "".join(f"<field type='{t}' label='{esc(l)}' var='{v}'>{'<required/>' if t != 'text-multi' else ''}</field>" for v, t, l in fields)
        out.append(f"<iq xmlns='jabber:client' type='result' from='{server}' to='{admin}' id='{i}'>"
                   f"<command xmlns='http://jabber.org/protocol/commands' node='{node}' sessionid='{sess}' status='executing'>"
                   f"<actions execute='complete'><complete/></actions><x xmlns='jabber:x:data' type='form'><title>{title}</title>"
                   f"<instructions>Fill out this form to {title.lower()}.</instructions>"
                   f"<field type='hidden' var='FORM_TYPE'><value>http://jabber.org/protocol/admin</value></field>{form}</x></command></iq>")
        vals = []
        for v, t, _ in fields:
            if t == "jid-single":
                vals.append(f"<field var='{v}'><value>{r.choice(users)}</value></field>")
            elif t == "jid-multi":
                vals.append(f"<field var='{v}'>" + "".join(f"<value>{u}</value>" for u in r.sample(users, r.randint(1, 12))) + "</field>")
            elif t == "text-private":
                vals.append(f"<field var='{v}'><value>{sid(r)}</value></field>")
            else:
                vals.append(f"<field var='{v}'><value>{esc(sentence(r))}</value></field>")
        i = sid(r)
        out.append(f"<iq xmlns='jabber:client' type='set' from='{admin}' to='{server}' id='{i}'>"
                   f"<command xmlns='http://jabber.org/protocol/commands' node='{node}' sessionid='{sess}'>"
                   f"<x xmlns='jabber:x:data' type='submit'><field type='hidden' var='FORM_TYPE'><value>http://jabber.org/protocol/admin</value></field>"
                   f"{''.join(vals)}</x></command></iq>")
        out.append(f"<iq xmlns='jabber:client' type='result' from='{server}' to='{admin}' id='{i}'>"
                   f"<command xmlns='http://jabber.org/protocol/commands' node='{node}' sessionid='{sess}' status='completed'>"
                   f"<note type='info'>{r.choice(['Operation successful.', 'Done.', 'The account was updated.'])}</note></command></iq>")
    return out[:N]


def write(name, stanzas):
    with open(os.path.join(HERE, name), "w", encoding="utf-8") as f:
        for s in stanzas:
            assert "\n" not in s
            f.write(s + "\n")


if __name__ == "__main__":
    write("chat-train.xml", chat(1, "alice@example.org", "bob@example.net"))
    write("chat-test.xml", chat(2, "carol@jabber.example", "dave@chat.example"))
    devs_a = [f"sensor{i}@iot.example.org/Device{i:02}" for i in range(1, 6)]
    devs_b = [f"meter{i}@things.example.com/Unit{i:02}" for i in range(1, 9)]
    write("iot-train.xml", iot(3, "dashboard@example.org/app", devs_a))
    write("iot-test.xml", iot(4, "controller@example.com/hub", devs_b))
    write("commands-train.xml", commands(5, "admin@example.org/console", "example.org", "example.org"))
    write("commands-test.xml", commands(6, "root@chat.example/term", "chat.example", "chat.example"))
