#!/usr/bin/env python3
"""Prints the values in vectors.json, computed with another cryptographic library.

The byte layouts are written here a second time from docs/bell-contract.md, so a
slip in the Rust version does not repeat itself. Needs the `cryptography`
package; only needed when the contract changes:

    python3 crates/yebisu-bell-trial/tests/vectors.py \
        > crates/yebisu-bell-trial/tests/vectors.json
"""

import base64
import hashlib
import json

from cryptography.hazmat.primitives import hashes
from cryptography.hazmat.primitives.asymmetric import ec, utils
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
from cryptography.hazmat.primitives.kdf.hkdf import HKDF
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat


def framed(label, *fields):
    out = label.encode() + b"\0"
    for field in fields:
        out += len(field).to_bytes(4, "big") + field
    return out


def u8(value):
    return bytes([value])


def u64(value):
    return value.to_bytes(8, "big")


def b64(value):
    return base64.urlsafe_b64encode(value).rstrip(b"=").decode()


def key(number):
    return ec.derive_private_key(number, ec.SECP256R1())


def point(private):
    return private.public_key().public_bytes(Encoding.X962, PublicFormat.UncompressedPoint)


def sign(private, message):
    r, s = utils.decode_dss_signature(private.sign(message, ec.ECDSA(hashes.SHA256())))
    return r.to_bytes(32, "big") + s.to_bytes(32, "big")


def card_digest(card):
    fields = [
        bytes.fromhex(card["question"]),
        bytes.fromhex(card["host"]),
        *(card[name].encode() for name in ("host_name", "agent", "place", "kind", "title", "body")),
        u8(card["body_cut"]),
        u8(len(card["parts"])),
    ]
    for part in card["parts"]:
        fields += [part["header"].encode(), part["text"].encode()]
        fields += [u8(part["multi"]), u8(part["custom"]), u8(len(part["choices"]))]
        for choice in part["choices"]:
            fields += [choice[name].encode() for name in ("id", "label", "effect", "need")]
    fields += [card["reply"].encode(), bytes.fromhex(card["evidence"])]
    fields += [u64(card["asked_ms"]), u64(card["expires_ms"])]
    return hashlib.sha256(framed("yebisu-bell-card-v1", *fields)).hexdigest()


def optional(text):
    return [u8(text is not None), (text or "").encode()]


def answer_bytes(answer):
    fields = [
        bytes.fromhex(answer["host"]),
        bytes.fromhex(answer["device"]),
        answer["level"].encode(),
        bytes.fromhex(answer["question"]),
        bytes.fromhex(answer["digest"]),
        u8(len(answer["answers"])),
    ]
    for part in answer["answers"]:
        fields.append(u8(len(part["choices"])))
        fields += [choice.encode() for choice in part["choices"]]
        fields += optional(part["text"])
    fields += optional(answer["reply"])
    fields += [bytes.fromhex(answer["request"]), u64(answer["sent_ms"])]
    fields.append(answer["surface"].encode())
    return framed("yebisu-bell-answer-v1", *fields)


def seal(device, info, plain, ephemeral, nonce):
    shared = ephemeral.exchange(ec.ECDH(), device.public_key())
    salt = point(ephemeral) + point(device)
    secret = HKDF(hashes.SHA256(), 32, salt, info.encode()).derive(shared)
    return point(ephemeral) + nonce + AESGCM(secret).encrypt(nonce, plain, info.encode())


def main():
    everyday, sealing, ephemeral = key(0x1111), key(0x2222), key(0x3333)
    question, host = "0f" * 16, "a1" * 32
    choices = [
        {"id": "c1", "label": "許可", "effect": "allow", "need": "unlocked"},
        {"id": "c2", "label": "Deny", "effect": "deny", "need": "locked"},
    ]
    card = {
        "v": 1, "question": question, "host": host, "host_name": "pro-dev",
        "agent": "claude", "place": "yebisu", "kind": "approval", "title": "Bash",
        "body": "git push origin main", "body_cut": True,
        "parts": [
            {"header": "", "text": "Allow this command?", "multi": False, "custom": False,
             "choices": choices},
            {"header": "Checks", "text": "Which?", "multi": True, "custom": True, "choices": []},
        ],
        "reply": "unlocked", "evidence": hashlib.sha256(b"git push origin main").hexdigest(),
        "asked_ms": 1798104297000, "expires_ms": 1798190697000,
    }
    card["digest"] = card_digest(card)
    answer = {
        "v": 1, "device": "2b" * 16, "level": "unlocked", "question": question, "host": host,
        "digest": card["digest"],
        "answers": [{"choices": ["c1", "c2"], "text": None}, {"choices": [], "text": "はい\nyes"}],
        "reply": None, "request": "3c" * 16, "sent_ms": 1798104301000, "surface": "watch",
    }
    answer["signature"] = b64(sign(everyday, answer_bytes(answer)))
    receipts = '[{"push":"' + "4d" * 16 + '","event":"received"}]'
    receipt_message = framed(
        "yebisu-bell-receipt-v1", bytes.fromhex(host), bytes.fromhex(answer["device"]),
        hashlib.sha256(receipts.encode()).digest(),
    )
    collapse = b64(
        hashlib.sha256(framed("yebisu-bell-card-v1", bytes.fromhex(question))).digest()
    )[:32]
    plain = '{"v":1,"text":"エージェント"}'
    print(json.dumps({
        "everyday_secret": (0x1111).to_bytes(32, "big").hex(),
        "everyday_public": b64(point(everyday)),
        "sealing_secret": (0x2222).to_bytes(32, "big").hex(),
        "card": card,
        "answer": answer,
        "answer_message_sha256": hashlib.sha256(answer_bytes(answer)).hexdigest(),
        "receipts": receipts,
        "receipt_signature": b64(sign(everyday, receipt_message)),
        "collapse": collapse,
        "plain": plain,
        "sealed": b64(
            seal(sealing, "yebisu-bell-alert-v1", plain.encode(), ephemeral, bytes(range(12)))
        ),
    }, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
