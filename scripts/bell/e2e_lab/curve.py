"""P-256 and AES-256-GCM in plain Python, for a pretended phone only.

Written a third time next to the program and its test runner, so that a common
mistake of theirs shows. Nothing here is hardened: variable time, throw-away
keys. The repository's test vectors check it (scripts/tests/test_bell_e2e.py).
"""

from __future__ import annotations

import hashlib
import hmac
import secrets

P = 2**256 - 2**224 + 2**192 + 2**96 - 1
N = 0xFFFFFFFF00000000FFFFFFFFFFFFFFFFBCE6FAADA7179E84F3B9CAC2FC632551
B = 0x5AC635D8AA3A93E7B3EBBD55769886BC651D06B0CC53B0F63BCE3C3E27D2604B
G = (0x6B17D1F2E12C4247F8BCE6E563A440F277037D812DEB33A0F4A13945D898C296,
     0x4FE342E2FE1A7F9B8EE7EB4A7C0F9E162BCE33576B315ECECBB6406837BF51F5)
Point = tuple[int, int]
Jacobian = tuple[int, int, int]  # (0, 1, 0) is the point at infinity


def _double(p: Jacobian) -> Jacobian:
    x, y, z = p
    if not z or not y:
        return 0, 1, 0
    yy = y * y % P
    s = 4 * x * yy % P
    zz = z * z % P
    m = 3 * (x - zz) * (x + zz) % P  # a = -3
    x3 = (m * m - 2 * s) % P
    return x3, (m * (s - x3) - 8 * yy * yy) % P, 2 * y * z % P


def _add(p: Jacobian, q: Jacobian) -> Jacobian:
    if not p[2]:
        return q
    if not q[2]:
        return p
    (x1, y1, z1), (x2, y2, z2) = p, q
    zz1, zz2 = z1 * z1 % P, z2 * z2 % P
    u1, u2 = x1 * zz2 % P, x2 * zz1 % P
    s1, s2 = y1 * zz2 * z2 % P, y2 * zz1 * z1 % P
    if u1 == u2:
        return _double(p) if s1 == s2 else (0, 1, 0)
    h, r = (u2 - u1) % P, (s2 - s1) % P
    hh = h * h % P
    hhh, v = h * hh % P, u1 * hh % P
    x3 = (r * r - hhh - 2 * v) % P
    return x3, (r * (v - x3) - s1 * hhh) % P, z1 * z2 * h % P


def multiply(scalar: int, point: Point) -> Point | None:
    total, step = (0, 1, 0), (point[0], point[1], 1)
    while scalar:
        if scalar & 1:
            total = _add(total, step)
        step, scalar = _double(step), scalar >> 1
    return _flat(total)


def _flat(p: Jacobian) -> Point | None:
    if not p[2]:
        return None
    inverse = pow(p[2], -1, P)
    square = inverse * inverse % P
    return p[0] * square % P, p[1] * square * inverse % P


def encode(point: Point) -> bytes:
    return b"\4" + point[0].to_bytes(32, "big") + point[1].to_bytes(32, "big")


def decode(data: bytes) -> Point:
    """The point of 65 bytes; ``ValueError`` for anything not on the curve."""
    if len(data) != 65 or data[0] != 4:
        raise ValueError("not an uncompressed point")
    x, y = int.from_bytes(data[1:33], "big"), int.from_bytes(data[33:], "big")
    if x >= P or y >= P or (y * y - x * x * x + 3 * x - B) % P:
        raise ValueError("not a point of the curve")
    return x, y


def verify(public: bytes, message: bytes, signature: bytes) -> bool:
    if len(signature) != 64:
        return False
    r, s = int.from_bytes(signature[:32], "big"), int.from_bytes(signature[32:], "big")
    if not (0 < r < N and 0 < s < N):
        return False
    point = decode(public)
    digest = int.from_bytes(hashlib.sha256(message).digest(), "big")
    inverse = pow(s, -1, N)
    first, second = multiply(digest * inverse % N, G), multiply(r * inverse % N, point)
    if first is None or second is None:
        found = first or second
    else:
        found = _flat(_add((*first, 1), (*second, 1)))
    return found is not None and found[0] % N == r


class Key:
    """One private key, for signing or for opening sealed texts."""

    def __init__(self, private: int | None = None):
        self.private = private or secrets.randbelow(N - 1) + 1
        point = multiply(self.private, G)
        assert point is not None  # the scalar is between 1 and N - 1
        self.public = encode(point)

    def sign(self, message: bytes) -> bytes:
        digest = int.from_bytes(hashlib.sha256(message).digest(), "big")
        while True:
            nonce = secrets.randbelow(N - 1) + 1
            point = multiply(nonce, G)
            r = point[0] % N if point else 0
            s = pow(nonce, -1, N) * (digest + r * self.private) % N
            if r and s:
                return r.to_bytes(32, "big") + s.to_bytes(32, "big")

    def shared(self, public: bytes) -> bytes:
        point = multiply(self.private, decode(public))
        if point is None:
            raise ValueError("no shared secret")
        return point[0].to_bytes(32, "big")

    def pem(self) -> str:
        """PKCS#8, the form of Apple's ``AuthKey_….p8``."""
        import base64
        der = (bytes.fromhex("308187020100301306072a8648ce3d020106082a8648ce3d030107046d306b0201010420")
               + self.private.to_bytes(32, "big") + bytes.fromhex("a144034200") + self.public)
        text = base64.b64encode(der).decode()
        lines = "\n".join(text[at:at + 64] for at in range(0, len(text), 64))
        return f"-----BEGIN PRIVATE KEY-----\n{lines}\n-----END PRIVATE KEY-----\n"


def hkdf(salt: bytes, secret: bytes, info: bytes) -> bytes:
    """32 bytes, which is one round of HKDF-SHA256."""
    inner = hmac.digest(salt, secret, "sha256")
    return hmac.digest(inner, info + b"\1", "sha256")


def _sbox() -> bytes:
    box, p, q = bytearray(256), 1, 1
    while True:
        p = p ^ (p << 1 & 255) ^ (0x1B if p & 128 else 0)
        for shift in (1, 2, 4):
            q ^= q << shift & 255
        q ^= 9 if q & 128 else 0
        box[p] = q ^ _turn(q, 1) ^ _turn(q, 2) ^ _turn(q, 3) ^ _turn(q, 4) ^ 0x63
        if p == 1:
            box[0] = 0x63
            return bytes(box)


def _turn(value: int, by: int) -> int:
    return (value << by | value >> 8 - by) & 255


SBOX = _sbox()
DOUBLE = bytes((value << 1 ^ (0x1B if value & 128 else 0)) & 255 for value in range(256))


class Aes256:
    def __init__(self, key: bytes):
        words, constant = [key[at:at + 4] for at in range(0, 32, 4)], 1
        for at in range(8, 60):
            word = words[-1]
            if at % 8 == 0:
                word = bytes(SBOX[b] for b in word[1:] + word[:1])
                word, constant = bytes([word[0] ^ constant]) + word[1:], DOUBLE[constant]
            elif at % 8 == 4:
                word = bytes(SBOX[b] for b in word)
            words.append(bytes(a ^ b for a, b in zip(words[at - 8], word)))
        self.rounds = [b"".join(words[at:at + 4]) for at in range(0, 60, 4)]

    def block(self, data: bytes) -> bytes:
        state = [a ^ b for a, b in zip(data, self.rounds[0])]
        for number, key in enumerate(self.rounds[1:], 1):
            state = [SBOX[state[(at + 4 * (at % 4)) % 16]] for at in range(16)]
            if number < 14:
                mixed = []
                for at in range(0, 16, 4):
                    a, b, c, d = state[at:at + 4]
                    every = a ^ b ^ c ^ d
                    mixed += [a ^ every ^ DOUBLE[a ^ b], b ^ every ^ DOUBLE[b ^ c],
                              c ^ every ^ DOUBLE[c ^ d], d ^ every ^ DOUBLE[d ^ a]]
                state = mixed
            state = [a ^ b for a, b in zip(state, key)]
        return bytes(state)


def _ghash(key: int, data: bytes) -> int:
    total = 0
    for at in range(0, len(data), 16):
        total ^= int.from_bytes(data[at:at + 16], "big")
        product, factor = 0, key
        for bit in range(127, -1, -1):
            if total >> bit & 1:
                product ^= factor
            factor = factor >> 1 ^ (0xE1 << 120 if factor & 1 else 0)
        total = product
    return total


def open_gcm(key: bytes, nonce: bytes, sealed: bytes, about: bytes) -> bytes | None:
    """The plaintext of ``ciphertext || tag``, or ``None`` when the tag is wrong."""
    if len(sealed) < 16 or len(nonce) != 12:
        return None
    text, tag, cipher = sealed[:-16], sealed[-16:], Aes256(key)
    fill = lambda data: data + bytes(-len(data) % 16)
    lengths = (len(about) * 8).to_bytes(8, "big") + (len(text) * 8).to_bytes(8, "big")
    hashed = _ghash(int.from_bytes(cipher.block(bytes(16)), "big"), fill(about) + fill(text) + lengths)
    first = int.from_bytes(cipher.block(nonce + b"\0\0\0\1"), "big")
    if not hmac.compare_digest((hashed ^ first).to_bytes(16, "big"), tag):
        return None
    stream = b"".join(cipher.block(nonce + number.to_bytes(4, "big"))
                      for number in range(2, 2 + (len(text) + 15) // 16))
    return bytes(a ^ b for a, b in zip(text, stream))
