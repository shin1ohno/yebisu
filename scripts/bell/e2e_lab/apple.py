"""A fake push service on loopback. It keeps the time at which each push was
complete, refuses what Apple would refuse, and hands the rest to the phone."""

from __future__ import annotations

import json
import secrets
import time
from typing import Any, Callable

from .curve import Key, verify
from .http2 import Server
from .wire import push_id, unb64

Json = dict[str, Any]
TEAM, KEY_ID = "TEAM000000", "KEY0000000"
TOPIC = "com.shin1ohno.yebisu.phone"


class Apple:
    def __init__(self) -> None:
        self.provider = Key()
        self.phones: dict[str, Callable[[Json], None]] = {}
        self.known: set[str] = set()  # provider tokens that were checked before
        self.refused: list[str] = []
        self.accepted = 0
        self.server = Server(self._answer)
        self.url = f"http://127.0.0.1:{self.server.port}"

    def register(self, deliver: Callable[[Json], None]) -> str:
        """A device token; ``deliver`` gets each accepted push and must not block."""
        token = secrets.token_hex(32)
        self.phones[token] = deliver
        return token

    def _answer(self, headers: dict[str, str], body: bytes) -> tuple[int, dict[str, str], bytes]:
        when = time.time_ns()
        deliver = self.phones.get(headers.get(":path", "").removeprefix("/3/device/"))
        reason = self.refusal(headers, body, when // 1_000_000_000)
        if not reason and not deliver:
            reason = "BadDeviceToken"
        if reason:
            self.refused.append(reason)
            return 400, {}, json.dumps({"reason": reason}).encode()
        self.accepted += 1
        assert deliver is not None
        deliver({"t": when, "headers": headers, "payload": json.loads(body), "bytes": len(body)})
        return 200, {"apns-id": headers["apns-id"]}, b""

    def refusal(self, headers: dict[str, str], body: bytes, now: int) -> str | None:
        """The word with which Apple refuses this request, whatever the device."""
        try:
            json.loads(body)
        except ValueError:
            return "PayloadEmpty"
        checks = (
            (headers.get(":method") == "POST", "MethodNotAllowed"),
            (len(body) <= 4096, "PayloadTooLarge"),
            (headers.get("apns-topic") == TOPIC, "TopicDisallowed"),
            (headers.get("apns-push-type") == "alert", "InvalidPushType"),
            (headers.get("apns-priority") == "10", "BadPriority"),
            (headers.get("apns-expiration", "").isdigit(), "BadExpirationDate"),
            (0 < len(headers.get("apns-collapse-id", "")) <= 64, "BadCollapseId"),
            (push_id(headers.get("apns-id", "")) is not None, "BadMessageId"),
        )
        for fine, reason in checks:
            if not fine:
                return reason
        token = headers.get("authorization", "")
        if token in self.known:
            return None
        if not self._is_signed(token, now):
            return "InvalidProviderToken"
        self.known.add(token)
        return None

    def _is_signed(self, authorization: str, now: int) -> bool:
        try:
            head, claims, signature = authorization.removeprefix("bearer ").split(".")
            said, about = json.loads(unb64(head)), json.loads(unb64(claims))
            return (said["alg"] == "ES256" and said["kid"] == KEY_ID and about["iss"] == TEAM
                    and -60 <= now - about["iat"] <= 3600
                    and verify(self.provider.public, f"{head}.{claims}".encode(), unb64(signature)))
        except (ValueError, KeyError, TypeError):
            return False

    def close(self) -> None:
        self.server.close()
