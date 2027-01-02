"""The app's side of the desk without an app: a pretended iPhone reads the same
orders as phone/UITests/HostTests.swift and carries them out over the real API.

It checks everything of the host half on a machine without a Simulator. It keeps
the card of the page it "shows" and sends exactly that one's answer, also when
the question is long over: a worse device than the app, which is what the host
has to withstand.
"""

from __future__ import annotations

import base64
import threading
import time
from pathlib import Path
from typing import Any

from e2e_lab.phone import Fault, Phone, choose, fill, read_link, say
from e2e_lab.wire import b64, six_digits, unb64

from .desk import Stuck, put, take

Json = dict[str, Any]
TITLES = {"applied": "回答しました", "started": "回答しました", "lost": "回答は使われませんでした",
          "closed": "回答は使われませんでした", "unknown": "結果を確認できません"}


def texts(card: Json) -> str:
    return "\n".join([card["title"], card["body"], *(part["text"] for part in card["parts"])])


class PretendedApp:
    def __init__(self, folder: Path):
        self.folder, self.phone = folder, Phone("Pretended iPhone")
        self.card: Json | None = None
        self.verdict: Json | None = None
        self.sending: threading.Thread | None = None
        self.claim = self.token = ""
        self.failure: Exception | None = None
        self.thread = threading.Thread(target=self._run, daemon=True)

    def start(self) -> None:
        self.thread.start()

    def is_alive(self) -> bool:
        return self.thread.is_alive()

    def _run(self) -> None:
        put(self.folder / "seen-0.json", {})
        number, do = 0, ""
        try:
            while do != "end":
                number += 1
                order = take(self.folder / f"order-{number}.json", 120, lambda: True)
                do = order.pop("do")
                put(self.folder / f"seen-{number}.json", getattr(self, f"do_{do}")(**order) or {})
        except (Fault, Stuck, OSError, KeyError, ValueError) as error:
            self.failure = error

    # --- the orders, as in HostTests.swift -----------------------------------------------------
    def do_start(self, token: str) -> Json:
        self.token, self.phone.token = token, None
        if self.phone.device:
            self._register()
        return {"status": "settings" if self.phone.device else "pairing.scan"}

    def do_pair(self, link: str) -> Json:
        found = read_link(link + "\n")
        if found is None:
            raise Fault("this is no pairing code")
        address, secret, pin = found
        phone = self.phone
        phone.trust(address, pin)
        claimed = phone.need("POST", "/v1/pair/claim", {
            "v": 1, "token": secret, "name": phone.name, "kind": "phone", "seal": b64(phone.seal.public),
            "keys": {"everyday": b64(phone.everyday.public), "presence": b64(phone.presence.public)}})
        digits = six_digits(unb64(secret), phone.everyday.public, phone.presence.public, phone.seal.public,
                            unb64(claimed["nonce"]))
        if digits != claimed["code"]:
            raise Fault("somebody has swapped a key")
        self.claim = claimed["claim"]
        return {"digits": f"確認番号 {' '.join(digits)}"}

    def do_list(self) -> Json:
        phone, end = self.phone, time.monotonic() + 30
        while (state := phone.need("GET", f"/v1/pair/claim/{self.claim}"))["state"] == "waiting":
            if time.monotonic() > end:
                raise Fault("nobody typed the digits")
            time.sleep(0.05)
        if state["state"] != "approved":
            raise Fault(f"the pairing is {state['state']}")
        phone.device, phone.hub = state["device"], state["hub"]
        self._register()
        return {}

    def _register(self) -> None:
        self.phone.register(base64.b64decode(self.token).hex())

    def do_open(self, mark: str) -> Json:
        end = time.monotonic() + 15
        while not (cards := [card for card in self._cards() if mark in texts(card)]):
            if time.monotonic() > end:
                raise Fault("the question is not in the list")
            time.sleep(0.05)
        self.card, self.verdict, self.sending = cards[0], None, None
        choices = [choice for part in self.card["parts"] for choice in part["choices"]]
        needs = any(choice["need"] == "presence" for choice in choices)
        return {"buttons": [choice["label"] for choice in choices],
                "hints": ["許可するには本人確認が必要です。"] if needs else []}

    def _cards(self) -> list[Json]:
        return self.phone.need("GET", "/v1/state", signed_in=True)["cards"]

    def do_press(self, tap: str = "", words: str = "") -> Json:
        self._send(tap, words)
        return self.do_status()

    def do_strike(self, tap: str) -> Json:
        """Only starts the press, like a finger that does not wait for the reply."""
        self.sending = threading.Thread(target=self._send, args=(tap, ""), daemon=True)
        self.sending.start()
        return {}

    def _send(self, tap: str, words: str) -> None:
        card = self.card
        if card is None:
            raise Fault("no question is open")
        if card["kind"] == "choice":
            pick = fill(([tap] if tap else [], words or None))
        else:
            pick = say(words) if words else choose({"許可": "allow", "拒否": "deny"}[tap])
        self.verdict = self.phone.press(card, pick)

    def do_status(self) -> Json:
        if self.sending:
            self.sending.join(30)
        said = (self.verdict or {}).get("result", "")
        return {"status": TITLES.get(said, "回答できませんでした")}

    def do_leave(self) -> None:
        self.card = None

    def do_notice(self) -> Json:
        return {"texts": []}

    def do_front(self) -> Json:
        return {"status": "待っている質問" if self._cards() else "待っているエージェントはありません。"}

    def do_end(self) -> None:
        pass
