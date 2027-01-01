"""Which Claude Code versions the helper trusts with what. The one place to change it.

To move a limit: record the version with scripts/ask-corpus, run host/tests/live
against it (docs/answer-deck-host.md), and only then change the number here.
"""

import re

# The hook is installed from this version on: the oldest that passes the whole live suite.
OLDEST = (2, 1, 195)

# A version below this one drops the owner's whole settings file when it does not know an event in it.
HARMED = (2, 0, 45)

# A Yes that carries a rule or a mode is offered only to versions recorded to drop a late one whole.
# In 2.1.27 to 2.1.267 a late one ran the agent's next question unasked, and the ones after it.
LASTING_FROM, LASTING_TO = (2, 1, 286), (2, 1, 358)

# From this version on `claude -p` runs the hook too, so that `install` can see it run.
CHECKED_FROM = (2, 1, 286)


def parsed(text):
    """(2, 1, 358) of "2.1.358", None for anything else."""
    found = re.match(r"(\d+)\.(\d+)\.(\d+)$", text or "")
    return tuple(map(int, found.groups())) if found else None


def shown(version):
    return ".".join(map(str, version))


def takes_lasting(versions):
    """Whether every version an agent was seen to report is inside the limits. Unknown is outside."""
    found = [parsed(version) for version in versions if version]
    return bool(found) and all(one is not None and LASTING_FROM <= one <= LASTING_TO for one in found)
