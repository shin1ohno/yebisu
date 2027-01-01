"""What lies in the examiner's directory cannot be read without the words that
only its owner types: the programs under examination run under the same
account, so file modes alone do not keep them out.

The standard library has no cipher. A keyed SHAKE-256 stream with a new nonce
for every piece, and a keyed BLAKE2b tag over the place and the piece, need
nothing else.
"""

import hashlib
import hmac
import os

ROUNDS = 600_000
NONCE, TAG = 16, 16


class Broken(Exception):
    """The piece was changed, moved, or sealed with other words."""


class Plain:
    """For generated recordings, which are nobody's secret."""

    def seal(self, _, data):
        return data

    def open(self, _, data):
        return data


class Sealer:
    def __init__(self, words, salt, rounds=ROUNDS):
        key = hashlib.pbkdf2_hmac("sha256", words.encode(), salt, rounds, 64)
        self._stream, self._tag = key[:32], key[32:]

    def _mixed(self, nonce, data):
        pad = hashlib.shake_256(self._stream + nonce).digest(len(data))
        return (int.from_bytes(data, "little") ^ int.from_bytes(pad, "little")).to_bytes(len(data), "little")

    def _sign(self, place, nonce, data):
        name = place.encode()
        return hashlib.blake2b(len(name).to_bytes(4, "big") + name + nonce + data, key=self._tag, digest_size=TAG).digest()

    def seal(self, place, data):
        """`place` says where the piece belongs; it opens nowhere else."""
        nonce = os.urandom(NONCE)
        mixed = self._mixed(nonce, data)
        return nonce + self._sign(place, nonce, mixed) + mixed

    def open(self, place, data):
        nonce, tag, mixed = data[:NONCE], data[NONCE:NONCE + TAG], data[NONCE + TAG:]
        if len(tag) < TAG or not hmac.compare_digest(tag, self._sign(place, nonce, mixed)):
            raise Broken
        return self._mixed(nonce, mixed)
