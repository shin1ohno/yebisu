"""The bytes of docs/bell-contract.md, written down from that document."""

from __future__ import annotations

import base64
import hashlib
import json
import uuid
from typing import Any

from .curve import Key, hkdf, open_gcm

Json = dict[str, Any]
ALERT = "yebisu-bell-alert-v1"


def b64(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


def unb64(text: str) -> bytes:
    return base64.b64decode(text + "=" * (-len(text) % 4), altchars="-_", validate=True)


def framed(label: str, *fields: bytes) -> bytes:
    return label.encode() + b"\0" + b"".join(len(f).to_bytes(4, "big") + f for f in fields)


def u8(value: int) -> bytes:
    return bytes([value])


def u64(value: int) -> bytes:
    return value.to_bytes(8, "big")


def optional(text: str | None) -> list[bytes]:
    return [u8(text is not None), (text or "").encode()]


def card_bytes(card: Json) -> bytes:
    fields = [bytes.fromhex(card["question"]), bytes.fromhex(card["host"])]
    fields += [card[name].encode() for name in ("host_name", "agent", "place", "kind", "title", "body")]
    fields += [u8(card["body_cut"]), u8(len(card["parts"]))]
    for part in card["parts"]:
        fields += [part["header"].encode(), part["text"].encode()]
        fields += [u8(part["multi"]), u8(part["custom"]), u8(len(part["choices"]))]
        for choice in part["choices"]:
            fields += [choice[name].encode() for name in ("id", "label", "effect", "need")]
    fields += [card["reply"].encode(), bytes.fromhex(card["evidence"])]
    return framed("yebisu-bell-card-v1", *fields, u64(card["asked_ms"]), u64(card["expires_ms"]))


def is_genuine(card: Json) -> bool:
    return hashlib.sha256(card_bytes(card)).hexdigest() == card["digest"]


def collapse_id(question: str) -> str:
    return b64(hashlib.sha256(framed("yebisu-bell-card-v1", bytes.fromhex(question))).digest())[:32]


def answer_bytes(answer: Json) -> bytes:
    fields = [bytes.fromhex(answer["host"]), bytes.fromhex(answer["device"]), answer["level"].encode(),
              bytes.fromhex(answer["question"]), bytes.fromhex(answer["digest"]), u8(len(answer["answers"]))]
    for part in answer["answers"]:
        fields += [u8(len(part["choices"])), *(choice.encode() for choice in part["choices"])]
        fields += optional(part["text"])
    fields += [*optional(answer["reply"]), bytes.fromhex(answer["request"]), u64(answer["sent_ms"])]
    return framed("yebisu-bell-answer-v1", *fields, answer["surface"].encode())


def receipt_bytes(hub: str, device: str, receipts: bytes) -> bytes:
    return framed("yebisu-bell-receipt-v1", bytes.fromhex(hub), bytes.fromhex(device),
                  hashlib.sha256(receipts).digest())


def session_bytes(hub: str, device: str, nonce: bytes) -> bytes:
    return framed("yebisu-bell-session-v1", bytes.fromhex(hub), bytes.fromhex(device), nonce)


def six_digits(token: bytes, everyday: bytes, presence: bytes, seal: bytes, nonce: bytes) -> str:
    digest = hashlib.sha256(framed("yebisu-bell-pair-v1", token, everyday, presence, seal, nonce)).digest()
    return f"{int.from_bytes(digest[:4], 'big') % 1_000_000:06}"


def unseal(key: Key, info: str, sealed: bytes) -> bytes | None:
    """``E(65) || nonce(12) || ciphertext || tag``; ``None`` for what is not for this key."""
    point, nonce, rest = sealed[:65], sealed[65:77], sealed[77:]
    try:
        shared = key.shared(point)
    except ValueError:
        return None
    return open_gcm(hkdf(point + key.public, shared, info.encode()), nonce, rest, info.encode())


def push_id(header: str) -> str | None:
    """The push number of an ``apns-id``; Apple takes lower-case UUIDs only."""
    try:
        found = uuid.UUID(header)
    except ValueError:
        return None
    return found.hex if str(found) == header else None


def compact(value: Any) -> bytes:
    return json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode()
