"""Whether the screen of a program that stopped leaves something to the person who
reads it. An agent that asks at the end of its turn tells the core that it is
done, so its word alone does not say who waits.

There are three answers, and only two of them are used: a question or a rule
about it stands on what is certain.
"""

import re

LAST = 6  # lines of the closing words in which a question is one for the reader
RULE = re.compile(r"^\s*[─━╌┄-]{20,}")
INPUT = re.compile(r"^\s*(?:[│┃|]\s*)?[❯›>](?:\s|$)")
# What an agent draws below its words: how long it took, and what it would do next.
FOOT = re.compile(r"^\s*(?:[✻✶✢✽✳·∗*∷]\s|⏵|⏸|⎿|[●⏺]\s*$)")
SPEAKS = re.compile(r"^\s*[●⏺•]\s")
PANE = re.compile(r"(?<=.{20})\s*[│┃].*$")
ASKS = re.compile(r"[?？](?=[\s」』）)\"'”*]|$)|(?:ます|です|でしょう|ません|した)か[。\s]|(?:ます|です|でしょう|ません|した)か$")
MAYBE = re.compile(
    r"\b(?:let me know|shall i|should i|would you|do you|if you(?:'d| would) (?:like|rather|prefer)|say (?:if|so|the word)|tell me"
    r"|decide|decision|choose|choice|which (?:one|option)|waiting (?:for|on)|up to you|confirm|approv\w*|your (?:call|answer|input|go))\b"
    r"|判断|決め|選ん|選択|教えて|知らせ|どちら|どれに|承認|許可|待っています|お願いし|いかが|よろし|指示", re.IGNORECASE)
PROMPT = re.compile(r"(?:\[[yn]/[yn]\]|\((?:y|yes)/(?:n|no)\)|[?？]|password[^\n]*:)\s*$", re.IGNORECASE)


def words(screen):
    """The lines of what an agent said last, without its frame, its input line and
    what stands beside it."""
    lines = [PANE.sub("", line).rstrip() for line in screen.split("\n")]
    for at in range(len(lines) - 1, -1, -1):
        # The input line stands between two rules; what is in it is the reader's.
        if INPUT.match(lines[at]) and any(RULE.match(line) for line in lines[max(0, at - 2):at]):
            lines = lines[:at]
            break
    while lines and (not lines[-1].strip() or RULE.match(lines[-1]) or FOOT.match(lines[-1])):
        lines.pop()
    begin = next((at for at in range(len(lines) - 1, -1, -1) if SPEAKS.match(lines[at]) or INPUT.match(lines[at])), 0)
    return [line for line in lines[begin:] if line.strip()]


def asks(screen):
    """True: it ends with a question. False: nothing in it is one. None: somebody
    has to read it."""
    said = words(screen)
    if not said:
        return None if screen.strip() else False
    if any(ASKS.search(line) for line in said[-LAST:]):
        return True
    return None if any(ASKS.search(line) or MAYBE.search(line) for line in said) else False


def prompts(screen):
    """Whether a program that says nothing of itself may be waiting for a key."""
    last = next((line for line in reversed(screen.split("\n")) if line.strip()), "")
    return bool(PROMPT.search(last))
