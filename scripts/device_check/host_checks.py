"""What only the prepared host can tell about the visit: which keys it let in, and what
reached it over which connection (`host_log.json` and `host_keys`, which `host.sh log
--into` puts beside the collected session).

The record of the iPad has what yebisu did. These answer what the other end got, so a
text that came late, twice or over an old connection is seen although yebisu believes
otherwise. What nobody saw is `not_observed`, never a pass.
"""
from mac_checks import entry, failed, passed, unseen

LOG = "host_log.json"
KEYS = "host_keys"
OWN_KEY = "key.pub"
# What the owner types in the two halves of the gesture about a lost network
# (host.wifi_on): letters that nobody may get, and the word for the new connection.
LOST = "abc"
SENT = "mikan\r"


def blobs(text):
    """The key itself of each line, without its options and its comment."""
    return {word for line in (text or "").splitlines() for word in line.split()
            if word.startswith("AAAA")}


def registered(visit):
    """The key that yebisu uses is one that the host was told to let in, letter by letter,
    and it let somebody in."""
    own, known = blobs(visit.own_key), blobs(visit.keys)
    if not own or not known:
        return unseen("no key of yebisu's, or no list of the host's, is beside the session")
    if not own <= known:
        return failed("the host was given another key than the one that yebisu uses")
    if not any(visit.connections.values()):
        return unseen("nobody connected to the host")
    return passed()


def by_connection(pieces):
    """The input of x1 as text, by the connection that it came over."""
    found = {}
    for piece in pieces:
        number = piece["connection"]
        found[number] = found.get(number, b"") + bytes.fromhex(piece["hex"])
    return {number: data.decode("utf-8", "replace") for number, data in found.items()}


def only_the_new_text(visit):
    """After the network was back the host got the word once and over a new connection, and
    nothing of what was typed while it was away."""
    got = by_connection(visit.input)
    after = {number: text for number, text in got.items() if "m" in text or SENT[:-1] in text}
    if not after:
        return unseen("the word for the new connection never came")
    last = max(after)
    before = [one for one in visit.connections.get("x1", []) if one["connection"] < last]
    if not before or not any(one.get("closed") for one in before):
        return unseen("no connection to the host was lost before it")
    first = before[-1]["connection"]
    # Over the old one may have come anything while it stood.
    came = "".join(text for number, text in sorted(got.items()) if number > first)
    if any(letter in came.replace(SENT, "") for letter in LOST):
        return failed("a letter that was typed without a connection came later")
    if came != SENT:
        return failed("the host did not get exactly the word and one Return")
    return passed()


# Each with the gesture that it is about.
ITEMS = {
    # keep-sorted start
    "dc-p11-154/P11-2.2": ("host.connect", registered),
    "dc-p5p6/p5-5.3": ("host.wifi_on", only_the_new_text),
    # keep-sorted end
}


class Visit:
    """What lies beside one session."""

    def __init__(self, log, keys, own_key):
        self.connections, self.input = log.get("connections", {}), log.get("input", [])
        self.keys, self.own_key = keys, own_key


def settle(folder, read):
    """The items that the prepared host settles, or none when the session had no such host.
    `read` is how the caller reads a JSON file."""
    log = read(folder / LOG)
    if not log:
        return []

    def text(name):
        path = folder / name
        return path.read_text(encoding="utf-8") if path.is_file() else None
    visit = Visit(log, text(KEYS), text(OWN_KEY))
    return [{**entry(item, check(visit)), "gestures": [gesture]}
            for item, (gesture, check) in ITEMS.items()]
