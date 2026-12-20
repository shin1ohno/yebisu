#!/usr/bin/env python3
"""Known-answer vectors for yebisu-et, derived from EternalTerminal's source.

Reads ET at the pinned commit from a local clone (git show, so the clone's
checkout does not matter) and libsodium, the library etserver links:

- message encodings come from field numbers and types parsed out of
  proto/ET.proto and proto/ETerminal.proto, by a proto2 encoder written here;
- every `#[prost(...)]` field of src/proto.rs is compared with those files;
- constants (protocol version, nonce bytes, frame limits, packet types, kill
  ack) are read from the C++ headers;
- ciphertexts come from libsodium's crypto_secretbox_easy, driven by a
  transcription of CryptoHandler's nonce handling (CryptoHandler.cpp:102-116,
  185-225), and proofs from crypto_generichash, cross-checked with hashlib's
  keyed BLAKE2b.

  et-vectors.py           write tests/support/{wire,proto,crypto}_vectors.rs
  et-vectors.py --check   fail unless the committed files match

Options: --et PATH (default ~/ManagedProjects/EternalTerminal), --libsodium
NAME (default: the first of libsodium.so.23, libsodium.dylib that loads).
"""
import argparse
import ctypes
import hashlib
from pathlib import Path
import re
import subprocess
import sys

ET_COMMIT = "a8318ca4598756ca3c5f4711cce12a65faeff57d"  # tag et-v7.1.1
CRATE = Path(__file__).resolve().parent.parent
SUPPORT = CRATE / "tests" / "support"

PASSKEY = b"Xq7Rb2Lm9Tz4Kp1Wc8Vn3Hd6Fs5Jg0Ya"
CLIENT_ID = b"Ab3dE5gH7jK9mN1p"
CHALLENGE = bytes(range(32))
RESET_SALT = bytes(range(100, 132))
FAKE_PROOF = bytes(range(32, 64))
PIPE_COMMAND = "exec hc connect --session default"
SCALARS = {"int32", "int64", "uint32", "uint64", "bool", "string", "bytes"}
# The packet types this client sends or accepts, in src/proto.rs order.
PACKET_TYPES = ["KEEP_ALIVE", "TERMINAL_BUFFER", "TERMINAL_INFO",
                "TERMINAL_EXIT_STATUS", "INITIAL_RESPONSE", "INITIAL_PAYLOAD"]
CONNECT_STATUSES = ["NEW_CLIENT", "RETURNING_CLIENT", "INVALID_KEY",
                    "MISMATCHED_PROTOCOL", "RETRY_LATER"]


def pattern(length):
    """The same filler bytes tests build with `pattern(n)`."""
    return bytes((i * 7 + 3) % 251 for i in range(length))


def et_source(et, path):
    return subprocess.run(["git", "-C", str(et), "show", f"{ET_COMMIT}:{path}"],
                          check=True, capture_output=True, text=True).stdout


def parse_proto(text):
    """{message: {field: (number, type, label)}} and {enum value name: number}."""
    messages, values, enums = {}, {}, set()
    stack = []
    for line in text.splitlines():
        line = line.split("//")[0].strip()
        if not line:
            continue
        opened = re.match(r"(message|enum)\s+(\w+)\s*\{", line)
        if opened:
            stack.append(opened.groups())
            if opened.group(1) == "enum":
                enums.add(opened.group(2))
            else:
                messages[opened.group(2)] = {}
            continue
        if line.startswith("}"):
            stack.pop()
            continue
        field = re.match(r"(optional|repeated|required)\s+([\w.]+)\s+(\w+)\s*=\s*(\d+)", line)
        if field and stack and stack[-1][0] == "message":
            label, kind, name, number = field.groups()
            messages[stack[-1][1]][name] = (int(number), kind, label)
            continue
        value = re.match(r"(\w+)\s*=\s*(-?\d+)\s*;", line)
        if value and stack and stack[-1][0] == "enum":
            values[value.group(1)] = int(value.group(2))
    for fields in messages.values():
        for name, (number, kind, label) in fields.items():
            if kind not in SCALARS:
                fields[name] = (number, "enum" if kind in enums else "message", label)
    return messages, values


def varint(value):
    if value < 0:
        value += 1 << 64
    out = bytearray()
    while True:
        byte = value & 0x7F
        value >>= 7
        if value:
            out.append(byte | 0x80)
        else:
            out.append(byte)
            return bytes(out)


def encode(schema, message, values):
    """A proto2 encoding of `values` (field name to value), in field order."""
    fields = schema[message]
    unknown = set(values) - set(fields)
    if unknown:
        raise SystemExit(f"{message} has no fields {sorted(unknown)}")
    out = b""
    for name, (number, kind, label) in sorted(fields.items(), key=lambda item: item[1][0]):
        if name not in values:
            continue
        items = values[name] if label == "repeated" else [values[name]]
        for item in items:
            if kind in ("int32", "int64", "enum"):
                out += varint(number << 3) + varint(int(item))
            elif kind == "bool":
                out += varint(number << 3) + varint(1 if item else 0)
            elif kind in ("string", "bytes"):
                data = item.encode() if isinstance(item, str) else item
                out += varint(number << 3 | 2) + varint(len(data)) + data
            else:
                raise SystemExit(f"{message}.{name}: {kind} is not encoded here")
    return out


def snake(name):
    return re.sub(r"(?<=[a-z0-9])([A-Z])", r"_\1", name).lower()


def check_prost(schema):
    """Every prost field of src/proto.rs must match ET's .proto field."""
    text = (CRATE / "src" / "proto.rs").read_text()
    errors, checked = [], 0
    for struct, body in re.findall(r"pub struct (\w+) \{(.*?)\n\}", text, re.S):
        if struct not in schema:
            continue
        by_rust = {snake(name): (name, spec) for name, spec in schema[struct].items()}
        for kind, label, tag, field in re.findall(
                r'#\[prost\((\w+)(?: = "vec")?, (optional|repeated), tag = "(\d+)"\)\]\s*pub (\w+):',
                body):
            checked += 1
            if field not in by_rust:
                errors.append(f"{struct}.{field}: not in ET's .proto")
                continue
            name, (number, proto_kind, proto_label) = by_rust[field]
            wire_kind = "int32" if proto_kind == "enum" else proto_kind
            if (int(tag), kind, label) != (number, wire_kind, proto_label):
                errors.append(f"{struct}.{field}: prost ({tag}, {kind}, {label}) but ET {name} "
                              f"({number}, {proto_kind}, {proto_label})")
    if checked == 0:
        errors.append("no prost fields found in src/proto.rs")
    return errors, checked


def header_int(text, name):
    found = re.search(rf"\b{name}\s*=\s*([^;]+);", text)
    if not found:
        raise SystemExit(f"{name} not found")
    expression = found.group(1)
    if not re.fullmatch(r"\s*\d+(\s*\*\s*\d+)*\s*", expression):
        raise SystemExit(f"{name} = {expression} is not a product of integers")
    product = 1
    for factor in expression.split("*"):
        product *= int(factor)
    return product


def header_string(text, name):
    found = re.search(rf'\b{name}\s*=\s*"([^"]*)"\s*;', text)
    if not found:
        raise SystemExit(f"{name} not found")
    return found.group(1).encode()


class Sodium:
    def __init__(self, name):
        names = [name] if name else ["libsodium.so.23", "libsodium.so", "libsodium.dylib"]
        for candidate in names:
            try:
                self.lib = ctypes.CDLL(candidate)
                break
            except OSError:
                continue
        else:
            raise SystemExit(f"libsodium not found: {names}")
        if self.lib.sodium_init() < 0:
            raise SystemExit("sodium_init failed")
        buf, size, ull = ctypes.c_char_p, ctypes.c_size_t, ctypes.c_ulonglong
        self.lib.crypto_secretbox_easy.argtypes = [buf, buf, ull, buf, buf]
        self.lib.crypto_generichash.argtypes = [buf, size, buf, ull, buf, size]

    def secretbox(self, message, nonce, key):
        out = ctypes.create_string_buffer(len(message) + 16)
        if self.lib.crypto_secretbox_easy(out, message, len(message), nonce, key) != 0:
            raise SystemExit("crypto_secretbox_easy failed")
        return out.raw

    def generichash(self, message, key):
        out = ctypes.create_string_buffer(32)
        if self.lib.crypto_generichash(out, 32, message, len(message), key, len(key)) != 0:
            raise SystemExit("crypto_generichash failed")
        digest = out.raw
        if digest != hashlib.blake2b(message, key=key, digest_size=32).digest():
            raise SystemExit("libsodium and hashlib disagree on keyed BLAKE2b")
        return digest


class EtCrypto:
    """CryptoHandler's nonce: zeros, last byte the direction, incremented as a
    little-endian number before every packet (CryptoHandler.cpp:114-115, 216-225)."""

    def __init__(self, sodium, key, msb):
        self.sodium, self.key = sodium, key
        self.nonce = bytearray(24)
        self.nonce[23] = msb

    def increment(self):
        for index in range(24):
            self.nonce[index] = (self.nonce[index] + 1) & 0xFF
            if self.nonce[index]:
                break

    def encrypt(self, message):
        self.increment()
        return self.sodium.secretbox(message, bytes(self.nonce), self.key)


def proof_message(label, parts):
    return label + b"".join(b"\0" + part for part in parts)


def rust_file(title, consts):
    lines = [f"//! {title}", "//! Generated by scripts/et-vectors.py from EternalTerminal",
             f"//! {ET_COMMIT} (et-v7.1.1) and libsodium; do not edit.", ""]
    for name, kind, value in consts:
        if kind == "hex":
            rust_type, literal = "&str", '"' + value.hex() + '"'
        elif kind == "str":
            rust_type, literal = "&str", '"' + value + '"'
        elif kind == "usize":
            rust_type, literal = "usize", f"{value:_}" if value >= 10_000 else str(value)
        elif kind == "i32":
            rust_type, literal = "i32", str(value)
        elif kind == "u8s":
            rust_type, literal = f"[u8; {len(value)}]", "[" + ", ".join(map(str, value)) + "]"
        elif kind == "i32s":
            rust_type, literal = f"[i32; {len(value)}]", "[" + ", ".join(map(str, value)) + "]"
        else:
            raise SystemExit(kind)
        line = f"pub const {name}: {rust_type} = {literal};"
        # rustfmt's layout: one line when it fits or when the literal alone
        # would not fit either, otherwise the literal on its own line.
        if len(line) <= 100 or len(literal) + 5 > 100:
            lines.append(line)
        else:
            lines.append(f"pub const {name}: {rust_type} =")
            lines.append(f"    {literal};")
    return "\n".join(lines) + "\n"


def vectors(et, sodium):
    et_proto, terminal_proto = et_source(et, "proto/ET.proto"), et_source(et, "proto/ETerminal.proto")
    schema, values = parse_proto(et_proto)
    terminal_schema, terminal_values = parse_proto(terminal_proto)
    schema.update(terminal_schema)
    values.update(terminal_values)
    headers = et_source(et, "src/base/Headers.hpp")
    socket = et_source(et, "src/base/SocketHandler.hpp")
    packet = et_source(et, "src/base/Packet.hpp")
    version = header_int(headers, "PROTOCOL_VERSION")
    kill_version = header_int(headers, "SESSION_KILL_COMMAND_VERSION")
    kill_ack = header_string(headers, "SESSION_KILL_ACK")
    client_msb = header_int(headers, "CLIENT_SERVER_NONCE_MSB")
    server_msb = header_int(headers, "SERVER_CLIENT_NONCE_MSB")
    reader_max = re.search(r"messageLength > SocketHandler::(\w+)",
                           et_source(et, "src/base/BackedReader.cpp")).group(1)

    def proto(message, **fields):
        return encode(schema, message, fields)

    connect_request = proto("ConnectRequest", clientId=CLIENT_ID.decode(), version=version,
                            resetIntent=False, supportsChallenge=True)
    keep_alive_c2s = EtCrypto(sodium, PASSKEY, client_msb).encrypt(b"")
    output = proto("TerminalBuffer", buffer=b"hello\n")
    output_s2c = EtCrypto(sodium, PASSKEY, server_msb).encrypt(output)
    packet_byte = values["KEEP_ALIVE"], values["TERMINAL_BUFFER"]
    wire = [
        ("MAX_HANDSHAKE", "usize", header_int(socket, "MAX_HANDSHAKE_PROTO_LENGTH")),
        ("MAX_CATCHUP", "usize", header_int(socket, "MAX_CATCHUP_PROTO_LENGTH")),
        ("MAX_PACKET", "usize", header_int(socket, reader_max)),
        ("PACKET_HEADER", "usize", header_int(packet, "HEADER_SIZE")),
        ("PASSKEY", "str", PASSKEY.decode()),
        ("CONNECT_REQUEST", "hex", connect_request),
        ("MESSAGE_FRAME", "hex", len(connect_request).to_bytes(8, "little") + connect_request),
        ("PACKET_FRAME", "hex", (2 + len(keep_alive_c2s)).to_bytes(4, "big")
         + bytes([1, packet_byte[0]]) + keep_alive_c2s),
        ("SERVER_FRAME", "hex", (2 + len(output_s2c)).to_bytes(4, "big")
         + bytes([1, packet_byte[1]]) + output_s2c),
    ]

    proto_vectors = [
        ("PROTOCOL_VERSION", "i32", version),
        ("KILL_COMMAND_VERSION", "i32", kill_version),
        ("KILL_ACK", "str", kill_ack.decode()),
        ("PACKET_TYPE_BYTES", "u8s", [values[name] for name in PACKET_TYPES]),
        ("CONNECT_STATUSES", "i32s", [values[name] for name in CONNECT_STATUSES]),
        ("CLIENT_ID", "str", CLIENT_ID.decode()),
        ("PIPE_COMMAND", "str", PIPE_COMMAND),
        ("CONNECT_REQUEST", "hex", connect_request),
        ("CONNECT_AUTH", "hex", proto("ConnectAuth", proof=FAKE_PROOF)),
        ("CHALLENGE_RESPONSE", "hex", proto("ConnectResponse", authChallenge=CHALLENGE)),
        ("FINAL_RESPONSE", "hex", proto("ConnectResponse", status=values["NEW_CLIENT"],
                                        resetRequired=False, resetProof=FAKE_PROOF, resetSalt=b"")),
        ("INVALID_RESPONSE", "hex", proto("ConnectResponse", status=values["INVALID_KEY"],
                                          error="Client is not registered")),
        ("SEQUENCE_HEADER", "hex", proto("SequenceHeader", sequenceNumber=42)),
        ("CATCHUP_BUFFER", "hex", proto("CatchupBuffer", buffer=[pattern(18), pattern(40)])),
        ("INITIAL_PAYLOAD", "hex", proto("InitialPayload", no_pty=True, command=PIPE_COMMAND,
                                         supports_exit_status=True, disconnect_timeout_seconds=3600)),
        ("INITIAL_RESPONSE_ERROR", "hex", proto("InitialResponse",
                                                error="no_pty requires a non-empty command")),
        ("INPUT", "hex", proto("TerminalBuffer", buffer=b"ls\r")),
        ("STDERR", "hex", proto("TerminalBuffer", buffer=b"warn\n", is_stderr=True)),
        ("KILL", "hex", proto("TerminalInfo", command=values["KILL_SESSION"],
                              commandversion=kill_version)),
        ("EXIT_STATUS", "hex", proto("TerminalExitStatus", exitcode=130)),
    ]

    c2s = EtCrypto(sodium, PASSKEY, client_msb)
    seals = {}
    plaintexts = {1: b"", 2: b"ls\r", 3: pattern(300)}
    for counter in range(1, 65537):
        seals[counter] = c2s.encrypt(plaintexts.get(counter, b"carry"))
    nonce_256 = EtCrypto(sodium, PASSKEY, server_msb)
    for _ in range(256):
        nonce_256.increment()
    s2c = EtCrypto(sodium, PASSKEY, server_msb)
    opens = [s2c.encrypt(message) for message in (b"", b"hello\n", kill_ack)]

    def connect_proof():
        return sodium.generichash(proof_message(b"EternalTerminal connect auth v2", [
            str(version).encode(), str(len(CLIENT_ID)).encode(), CLIENT_ID,
            str(len(CHALLENGE)).encode(), CHALLENGE, b"0"]), PASSKEY)

    def reset_proof(status, reset, salt):
        return sodium.generichash(proof_message(b"EternalTerminal reset decision v3", [
            str(version).encode(), CLIENT_ID, str(len(CHALLENGE)).encode(), CHALLENGE,
            str(status).encode(), b"1" if reset else b"0", str(len(salt)).encode(), salt]), PASSKEY)

    first_nonce = EtCrypto(sodium, PASSKEY, client_msb)
    first_nonce.increment()
    crypto = [
        ("PASSKEY", "str", PASSKEY.decode()),
        ("CLIENT_ID", "str", CLIENT_ID.decode()),
        ("CLIENT_SERVER_MSB", "i32", client_msb),
        ("SERVER_CLIENT_MSB", "i32", server_msb),
        ("NONCE_C2S_1", "hex", bytes(first_nonce.nonce)),
        ("NONCE_S2C_256", "hex", bytes(nonce_256.nonce)),
        ("HASH_EMPTY", "hex", sodium.generichash(b"", PASSKEY)),
        ("HASH_ABC", "hex", sodium.generichash(b"abc", PASSKEY)),
        ("HASH_PATTERN", "hex", sodium.generichash(pattern(200), PASSKEY)),
        ("CONNECT_PROOF", "hex", connect_proof()),
        ("RESET_PROOF_NEW", "hex", reset_proof(values["NEW_CLIENT"], False, b"")),
        ("RESET_PROOF_RETURNING", "hex", reset_proof(values["RETURNING_CLIENT"], False, b"")),
        ("RESET_PROOF_RESET", "hex", reset_proof(values["RETURNING_CLIENT"], True, RESET_SALT)),
        ("SEAL_1", "hex", seals[1]),
        ("SEAL_2", "hex", seals[2]),
        ("SEAL_3", "hex", seals[3]),
        ("SEAL_256", "hex", seals[256]),
        ("SEAL_257", "hex", seals[257]),
        ("SEAL_65536", "hex", seals[65536]),
        ("OPEN_1", "hex", opens[0]),
        ("OPEN_2", "hex", opens[1]),
        ("OPEN_3", "hex", opens[2]),
    ]
    return schema, {
        "wire_vectors.rs": rust_file("Wire known-answer vectors.", wire),
        "proto_vectors.rs": rust_file("Protobuf known-answer vectors.", proto_vectors),
        "crypto_vectors.rs": rust_file("Crypto known-answer vectors.", crypto),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--et", type=Path, default=Path.home() / "ManagedProjects" / "EternalTerminal")
    parser.add_argument("--libsodium")
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    if len(PASSKEY) != 32 or not PASSKEY.isalnum() or len(CLIENT_ID) != 16:
        raise SystemExit("fixture passkey or client id has the wrong shape")
    schema, files = vectors(args.et, Sodium(args.libsodium))
    errors, checked = check_prost(schema)
    for error in errors:
        print(f"FAIL: {error}")
    print(f"prost fields checked against ET {ET_COMMIT[:7]}: {checked}")
    stale = []
    for name, text in files.items():
        path = SUPPORT / name
        if args.check:
            if not path.exists() or path.read_text() != text:
                stale.append(name)
        else:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)
            print(f"wrote {path.relative_to(CRATE)}")
    for name in stale:
        print(f"FAIL: tests/support/{name} differs from a fresh generation")
    if errors or stale:
        return 1
    print("vectors " + ("match" if args.check else "written"))
    return 0


if __name__ == "__main__":
    sys.exit(main())
