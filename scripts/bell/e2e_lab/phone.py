"""A paired iPhone as docs/bell-contract.md describes it: it opens pushes with
its own key, checks each card, and signs answers. It shares no code with the
program or with the Rust test runner."""

from __future__ import annotations

import hashlib
import http.client
import json
import queue
import re
import secrets
import ssl
import threading
import time
from typing import Any, Callable

from .curve import Key
from .terminal import Terminal
from .wire import (ALERT, answer_bytes, b64, collapse_id, compact, is_genuine, push_id, receipt_bytes,
                   session_bytes, six_digits, unb64, unseal)

Json = dict[str, Any]
LINK = re.compile(r"(https://[\w.:\[\]-]+)/pair#t=([\w-]+)&fp=([0-9a-f]{64})\s")


class Fault(Exception):
    """The program did something that the contract does not allow."""


def read_link(text: str) -> tuple[str, str, str] | None:
    """Address, token and fingerprint from what ``yebisu-bell pair`` shows."""
    found = LINK.search(text)
    return (found[1], found[2], found[3]) if found else None


class Phone:
    def __init__(self, name: str = "E2E iPhone"):
        self.name = name
        self.everyday, self.presence, self.seal = Key(), Key(), Key()
        self.device = self.hub = ""
        self.address, self.context = ("", 0), None  # type: ignore[assignment]
        self.token: str | None = None
        self.link = threading.local()
        self.inbox: queue.Queue[Json] = queue.Queue()
        self.cards: dict[str, Json] = {}  # question -> {"card", "t", "seq", "gone"}
        self.order: list[str] = []
        self.receipts: list[Json] = []
        self.faults: list[str] = []
        self.changed = threading.Condition()
        threading.Thread(target=self._receive, daemon=True).start()

    # --- the connection ------------------------------------------------------------------------
    def trust(self, address: str, pin: str) -> None:
        """Takes the certificate authority with this fingerprint, and only that one."""
        host, _, port = address.removeprefix("https://").rpartition(":")
        self.address = host.strip("[]"), int(port)
        blind = ssl.create_default_context()
        blind.check_hostname, blind.verify_mode = False, ssl.CERT_NONE
        first = http.client.HTTPSConnection(*self.address, context=blind, timeout=5)
        first.connect()
        chain = [bytes(part) if isinstance(part, bytes) else ssl.PEM_cert_to_DER_cert(part.public_bytes())
                 for part in _chain(first.sock)]
        first.close()
        authority = next((c for c in chain if hashlib.sha256(c).hexdigest() == pin), None)
        if authority is None:
            raise Fault("the pinned authority is not in the hub's chain")
        self.context = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
        self.context.load_verify_locations(cadata=authority)

    def connect(self) -> None:
        """Opens this thread's connection, so that a press does not wait for it."""
        old = getattr(self.link, "http", None)
        if old:
            old.close()
        self.link.http = http.client.HTTPSConnection(*self.address, context=self.context, timeout=30)
        self.link.http.connect()

    def call(self, method: str, path: str, body: Any = None, signed_in: bool = False) -> tuple[int, Json]:
        data = body if isinstance(body, bytes) or body is None else compact(body)
        headers = {"content-type": "application/json"} if data is not None else {}
        if signed_in:
            headers["authorization"] = f"Bearer {self.token or self.sign_in()}"
        if getattr(self.link, "http", None) is None:
            self.connect()
        for attempt in (1, 2):
            try:
                self.link.http.request(method, path, data, headers)
                reply = self.link.http.getresponse()
                text = reply.read()
                return reply.status, json.loads(text) if text else {}
            except (http.client.HTTPException, OSError):
                # The program was restarted, or closed an idle connection. Every
                # call here may be repeated: an answer keeps its request number.
                if attempt == 2:
                    raise
                self.connect()
        raise AssertionError("unreachable")

    def need(self, *arguments: Any, **options: Any) -> Json:
        status, body = self.call(*arguments, **options)
        if not 200 <= status < 300:
            raise Fault(f"{arguments[0]} {arguments[1].split('?')[0]} gave {status}")
        return body

    # --- pairing -------------------------------------------------------------------------------
    def pair(self, terminal: Terminal) -> None:
        """Scans the code in the terminal of ``yebisu-bell pair`` and types the
        digits there, as the owner does."""
        end = time.monotonic() + 10
        while not (link := read_link(terminal.text())):
            if time.monotonic() > end:
                raise Fault("no pairing code was shown")
            time.sleep(0.02)
        address, token, pin = link
        self.trust(address, pin)
        keys = {"everyday": b64(self.everyday.public), "presence": b64(self.presence.public)}
        claimed = self.need("POST", "/v1/pair/claim", {
            "v": 1, "token": token, "name": self.name, "kind": "phone", "keys": keys, "seal": b64(self.seal.public)})
        digits = six_digits(unb64(token), self.everyday.public, self.presence.public, self.seal.public,
                            unb64(claimed["nonce"]))
        if digits != claimed["code"]:
            raise Fault("the six digits are not those of this phone's keys")
        if not terminal.wait("shows six digits", 5):
            raise Fault("the pair command did not ask for the digits")
        terminal.send(digits, "enter")
        while (state := self.need("GET", f"/v1/pair/claim/{claimed['claim']}"))["state"] == "waiting":
            if time.monotonic() > end:
                raise Fault("the claim was never decided")
            time.sleep(0.02)
        if state["state"] != "approved":
            raise Fault(f"the claim is {state['state']}")
        self.device, self.hub = state["device"], state["hub"]

    def sign_in(self) -> str:
        asked = self.need("POST", "/v1/session/challenge", {"device": self.device})
        signature = self.everyday.sign(session_bytes(self.hub, self.device, unb64(asked["nonce"])))
        self.token = self.need("POST", "/v1/session",
                               {"challenge": asked["challenge"], "signature": b64(signature)})["token"]
        return self.token

    def register(self, push_token: str) -> None:
        self.need("PUT", "/v1/push", {"environment": "production", "alert": push_token}, signed_in=True)

    # --- pushes --------------------------------------------------------------------------------
    def _receive(self) -> None:
        while True:
            push = self.inbox.get()
            try:
                self._open(push)
            except Exception as error:  # noqa: BLE001 - any surprise is a finding, not the end
                self.faults.append(f"a push could not be used: {type(error).__name__}")

    def _open(self, push: Json) -> None:
        number = push_id(push["headers"]["apns-id"])
        plain = unseal(self.seal, ALERT, unb64(push["payload"]["sealed"]))
        if plain is None:
            raise Fault("the push does not open with this phone's key")
        said = json.loads(plain)
        question, card = said["question"], said.get("card")
        if said["push"] != number or push["headers"]["apns-collapse-id"] != collapse_id(question):
            self.faults.append("the numbers inside and outside of a push differ")
        if said["type"] == "ask" and card is None:
            # Too large for a push: the app loads it when it opens.
            card = self.need("GET", f"/v1/questions/{question}", signed_in=True)["card"]
        if card and (card["question"] != question or not is_genuine(card)):
            self.faults.append("a card and its digest differ")
            return
        self.receipts.append({"push": number, "question": question, "event": "received",
                              "at_ms": time.time_ns() // 1_000_000, "opened": True, "surface": "extension"})
        with self.changed:
            seen = self.cards.setdefault(question, {"card": card, "t": push["t"], "seq": 0, "gone": None})
            if said["seq"] > seen["seq"]:
                seen["seq"] = said["seq"]
                if said["type"] == "gone":
                    seen["gone"] = said["result"]
            if question not in self.order and card:
                self.order.append(question)
            self.changed.notify_all()

    def wait_card(self, fits: Callable[[Json], bool], timeout: float = 15.0) -> Json | None:
        """The newest notice whose card fits, with the time Apple had its push."""
        def find() -> Json | None:
            for question in reversed(self.order):
                if fits(self.cards[question]["card"]):
                    return self.cards[question]
            return None
        with self.changed:
            self.changed.wait_for(lambda: find() is not None, timeout)
            return find()

    def wait_gone(self, question: str, timeout: float = 5.0) -> str | None:
        with self.changed:
            self.changed.wait_for(lambda: self.cards[question]["gone"], timeout)
            return self.cards[question]["gone"]

    # --- answers -------------------------------------------------------------------------------
    def envelope(self, card: Json, answers: list[Json], reply: str | None, level: str) -> bytes:
        answer = {"v": 1, "device": self.device, "level": level, "question": card["question"], "host": card["host"],
                  "digest": card["digest"], "answers": answers, "reply": reply, "request": secrets.token_hex(16),
                  "sent_ms": time.time_ns() // 1_000_000, "surface": "notice" if level != "presence" else "app"}
        key = self.presence if level == "presence" else self.everyday
        return compact({**answer, "signature": b64(key.sign(answer_bytes(answer)))})

    def send(self, envelope: bytes) -> Json:
        """Sends a signed answer. Adds ``sent`` and ``told``: when the first byte
        left and when the verdict was here (ns)."""
        sent = time.time_ns()
        status, verdict = self.call("POST", "/v1/answer", envelope)
        if status != 200:
            raise Fault(f"an answer gave {status}")
        return {**verdict, "sent": sent, "told": time.time_ns()}

    def press(self, card: Json, pick: "Pick") -> Json:
        return self.send(self.envelope(card, *pick(card)))

    def report(self) -> int:
        """Hands in the receipts and returns their number."""
        batch, self.receipts = self.receipts[:64], self.receipts[64:]
        if not batch:
            return 0
        asked = time.time_ns()
        hub_ms = self.need("GET", "/v1/ping")["now_ms"]
        trip = (time.time_ns() - asked) // 1_000_000
        listed = compact(batch)
        signature = b64(self.everyday.sign(receipt_bytes(self.hub, self.device, listed)))
        clock = compact({"sent_ms": asked // 1_000_000, "hub_ms": hub_ms, "round_trip_ms": trip})
        self.need("POST", "/v1/receipts", b'{"v":1,"device":"%s","receipts":%s,"clock":%s,"signature":"%s"}' % (
            self.device.encode(), listed, clock, signature.encode()))
        return len(batch) + self.report()


Pick = Callable[[Json], tuple[list[Json], "str | None", str]]


def _chain(sock: Any) -> list[Any]:
    if hasattr(sock, "get_unverified_chain"):  # Python 3.13
        return sock.get_unverified_chain()
    return sock._sslobj.get_unverified_chain()  # noqa: SLF001 - 3.10 to 3.12 have it here only


# --- what a person does with a card ------------------------------------------------------------

def choose(effect: str) -> Pick:
    """The button that allows, or the one that denies."""
    def pick(card: Json) -> tuple[list[Json], None, str]:
        choice = next(c for c in card["parts"][0]["choices"] if c["effect"] == effect)
        return [{"choices": [choice["id"]], "text": None}], None, choice["need"]
    return pick


def say(words: str) -> Pick:
    """Free text for the question as a whole, as dictated on the watch."""
    def pick(card: Json) -> tuple[list[Json], str, str]:
        if card["reply"] == "none":
            raise Fault("the card takes no free text")
        return [], words, card["reply"]
    return pick


def fill(*parts: tuple[list[str], str | None]) -> Pick:
    """Labels and own words for each part of an agent's question."""
    def pick(card: Json) -> tuple[list[Json], None, str]:
        answers, need = [], "locked"
        for part, (labels, own) in zip(card["parts"], parts, strict=True):
            chosen = [next(c for c in part["choices"] if c["label"] == label) for label in labels]
            need = "unlocked" if own is not None or any(c["need"] != "locked" for c in chosen) else need
            answers.append({"choices": [c["id"] for c in chosen], "text": own})
        return answers, None, need
    return pick
