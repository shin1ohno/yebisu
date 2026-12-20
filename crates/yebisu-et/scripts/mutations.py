#!/usr/bin/env python3
"""Negative controls for yebisu-et's checks: each case breaks one property in
the source, and the test that guards it must then fail, for that reason.

    python3 crates/yebisu-et/scripts/mutations.py                 # every case
    python3 crates/yebisu-et/scripts/mutations.py LABEL [LABEL]   # some cases
    python3 crates/yebisu-et/scripts/mutations.py --check-anchors # no cargo

A case replaces one snippet, which must occur exactly once, and runs
`cargo test --locked -p yebisu-et --test FILE -- --exact TEST`. It counts only
when cargo reports `test TEST ... FAILED`: a compile error is not a failure
of the test, except in the case whose check is itself a compile-time
assertion, which must fail to compile at that assertion. The `lint` case runs
clippy instead and requires the workspace's unwrap_used lint to fire. Every
file is restored byte for byte, also on an interrupt, and the restored crate's
whole test suite must pass at the end.
"""
import hashlib
from pathlib import Path
import signal
import subprocess
import sys

CRATE = Path(__file__).resolve().parent.parent
ROOT = CRATE.parent.parent

# (label, source file, before, after, test file, test name, expectation)
# The expectation is "FAILED", "ambiguous" (the not-implemented assertion
# turns into rustc's "type annotations needed"), or "clippy::unwrap_used".
CASES = [
    # tests/secret.rs
    ("secret-drop-glue", "src/secret.rs",
     "type KeyBytes = Zeroizing<[u8; PASSKEY_LEN]>;",
     "type KeyBytes = [u8; PASSKEY_LEN];",
     "secret", "secrets_have_drop_glue", "FAILED"),
    ("secret-alphabet", "src/secret.rs",
     "if text.len() != PASSKEY_LEN || !text.iter().all(u8::is_ascii_alphanumeric) {",
     "if text.len() != PASSKEY_LEN || !text.iter().all(u8::is_ascii) {",
     "secret", "passkey_refuses_bytes_outside_the_alphabet", "FAILED"),
    ("secret-length", "src/secret.rs",
     "if text.len() != PASSKEY_LEN || !text.iter().all(u8::is_ascii_alphanumeric) {",
     "if text.len() < PASSKEY_LEN || !text.iter().all(u8::is_ascii_alphanumeric) {",
     "secret", "passkey_refuses_other_lengths", "FAILED"),
    ("secret-client-id", "src/secret.rs",
     "if text.len() != CLIENT_ID_LEN || !text.iter().all(u8::is_ascii_alphanumeric) {",
     "if text.len() > CLIENT_ID_LEN || !text.iter().all(u8::is_ascii_alphanumeric) {",
     "secret", "client_id_refuses_other_shapes", "FAILED"),
    # The no-Debug check is a compile-time assertion: a Debug passkey must
    # make the assertion in tests/secret.rs ambiguous, not merely different.
    ("secret-debug", "src/secret.rs",
     "pub struct Passkey {",
     "#[derive(Debug)]\npub struct Passkey {",
     "secret", "secrets_have_drop_glue", "ambiguous"),
    # tests/proto.rs
    ("proto-tag", "src/proto.rs",
     '#[prost(bool, optional, tag = "4")]\n    pub supports_challenge',
     '#[prost(bool, optional, tag = "5")]\n    pub supports_challenge',
     "proto", "connect_request_encodes_as_upstream", "FAILED"),
    ("proto-type-byte", "src/proto.rs",
     "12 => Ok(Self::TerminalExitStatus),",
     "11 => Ok(Self::TerminalExitStatus),",
     "proto", "packet_types_match_upstream", "FAILED"),
    ("proto-stderr", "src/proto.rs",
     "Some(true) => Self::Stderr(bytes),",
     "Some(true) => Self::Stdout(bytes),",
     "proto", "server_packets_decode", "FAILED"),
    ("proto-keep-alive", "src/proto.rs",
     "other => Err(Error::KeepAlivePayload(other.len())),",
     "_ => Ok(Self::KeepAlive),",
     "proto", "keep_alive_with_other_payload_is_refused", "FAILED"),
    ("proto-missing-field", "src/proto.rs",
     "let bytes = decoded.buffer.ok_or(Error::MissingField {\n"
     '                    message: "TerminalBuffer",\n'
     '                    field: "buffer",\n'
     "                })?;",
     "let bytes = decoded.buffer.unwrap_or_default();",
     "proto", "payloads_without_their_field_are_refused", "FAILED"),
    ("proto-client-only", "src/proto.rs",
     "PacketType::TerminalInfo | PacketType::InitialPayload => {\n"
     "                Err(Error::UnexpectedPacket(kind.byte()))\n"
     "            }",
     "PacketType::TerminalInfo | PacketType::InitialPayload => Ok(Self::KeepAlive),",
     "proto", "client_only_types_from_the_server_are_refused", "FAILED"),
    ("proto-debug-id", "src/proto.rs",
     '.field("version", &self.version)',
     '.field("version", &self.client_id)',
     "proto", "connect_request_debug_hides_the_client_id", "FAILED"),
    ("proto-panic", "src/proto.rs",
     "other => Err(Error::KeepAlivePayload(other.len())),",
     "other => Err(Error::KeepAlivePayload(usize::from(other[40]))),",
     "proto", "random_payloads_never_panic", "FAILED"),
    # tests/wire.rs
    ("wire-endianness", "src/wire.rs",
     "let length = u32::from_be_bytes(*prefix);",
     "let length = u32::from_le_bytes(*prefix);",
     "wire", "server_frame_opens_to_terminal_output", "FAILED"),
    ("wire-message-limit", "src/wire.rs",
     ".filter(|declared| *declared <= max)",
     ".filter(|declared| *declared <= max + 1)",
     "wire", "message_lengths_outside_the_limit_are_refused_at_once", "FAILED"),
    ("wire-packet-minimum", "src/wire.rs",
     ".filter(|declared| (PACKET_HEADER_LEN..=MAX_PACKET_LEN).contains(declared))",
     ".filter(|declared| (0..=MAX_PACKET_LEN).contains(declared))",
     "wire", "packet_lengths_outside_the_bounds_are_refused_at_once", "FAILED"),
    ("wire-partial-frame", "src/wire.rs",
     "Ok(match rest.get(..declared) {\n"
     "        Some(body) => Split::Frame {\n"
     "            body,\n"
     "            used: MESSAGE_PREFIX_LEN + declared,",
     "Ok(match rest.get(..declared.min(rest.len())) {\n"
     "        Some(body) => Split::Frame {\n"
     "            body,\n"
     "            used: MESSAGE_PREFIX_LEN + declared,",
     "wire", "split_message_waits_for_the_whole_frame", "FAILED"),
    ("wire-flag", "src/wire.rs",
     "if flag != 1 {",
     "if flag > 1 {",
     "wire", "parse_refuses_malformed_packets", "FAILED"),
    ("wire-panic", "src/wire.rs",
     "Ok(match rest.get(..declared) {\n"
     "        Some(body) => Split::Frame {\n"
     "            body,\n"
     "            used: PACKET_PREFIX_LEN + declared,",
     "Ok(match Some(&rest[..declared]) {\n"
     "        Some(body) => Split::Frame {\n"
     "            body,\n"
     "            used: PACKET_PREFIX_LEN + declared,",
     "wire", "random_input_never_panics", "FAILED"),
    # tests/crypto.rs
    ("crypto-direction-byte", "src/crypto.rs",
     "Self::ServerToClient => 1,",
     "Self::ServerToClient => 2,",
     "crypto", "opened_packets_match_upstream", "FAILED"),
    ("crypto-nonce-order", "src/crypto.rs",
     "for (byte, value) in nonce.iter_mut().zip(counter.to_le_bytes()) {",
     "for (byte, value) in nonce.iter_mut().zip(counter.to_be_bytes()) {",
     "crypto", "packet_nonce_follows_the_upstream_increment", "FAILED"),
    ("crypto-keyed-hash", "src/crypto.rs",
     "let digest = keyed_mac(key)?\n        .chain_update(message)\n",
     "let digest = keyed_mac(key)?\n        .chain_update(message)\n        .chain_update(b\"x\")\n",
     "crypto", "keyed_hash_matches_libsodium", "FAILED"),
    ("crypto-seal-start", "src/crypto.rs",
     "direction: send,\n                counter: 0,",
     "direction: send,\n                counter: 1,",
     "crypto", "sealed_packets_match_upstream", "FAILED"),
    ("crypto-nonce-reuse", "src/crypto.rs",
     "        self.counter = counter;\n"
     "        let nonce = Nonce::from(packet_nonce(self.direction, counter));\n",
     "        let nonce = Nonce::from(packet_nonce(self.direction, counter));\n",
     "crypto", "nonces_are_never_reused", "FAILED"),
    ("crypto-opener-advance", "src/crypto.rs",
     "        let nonce = Nonce::from(packet_nonce(self.direction, counter));\n"
     "        let plaintext = self\n",
     "        self.counter = counter;\n"
     "        let nonce = Nonce::from(packet_nonce(self.direction, counter));\n"
     "        let plaintext = self\n",
     "crypto", "tampered_packets_fail_without_moving_the_opener", "FAILED"),
    ("crypto-reflection", "src/crypto.rs",
     "Role::Client => (Direction::ClientToServer, Direction::ServerToClient),",
     "Role::Client => (Direction::ClientToServer, Direction::ClientToServer),",
     "crypto", "wrong_direction_and_wrong_key_fail", "FAILED"),
    ("crypto-connect-proof", "src/crypto.rs",
     'b"0",\n',
     'b"1",\n',
     "crypto", "connection_proof_matches_upstream", "FAILED"),
    ("crypto-proof-bypass", "src/crypto.rs",
     ".verify_slice(proof)\n            .map_err(|_| Error::ResetProof)",
     ".verify_slice(proof)\n            .or(Ok(()))",
     "crypto", "reset_decision_proof_binds_every_field", "FAILED"),
    ("crypto-salt-rule", "src/crypto.rs",
     "} else {\n            salt.is_empty()\n        };",
     "} else {\n            true\n        };",
     "crypto", "reset_salt_must_fit_the_decision", "FAILED"),
    ("crypto-challenge-length", "src/crypto.rs",
     "if challenge.len() == CHALLENGE_LEN {",
     "if !challenge.is_empty() {",
     "crypto", "challenges_must_be_32_bytes", "FAILED"),
    # The workspace lints reach this crate: an unwrap must fail clippy.
    ("lint-unwrap", "src/secret.rs",
     "let text = String::from_utf8(text.to_vec()).map_err(|_| Error::ClientId)?;",
     "let text = String::from_utf8(text.to_vec()).unwrap();",
     None, None, "clippy::unwrap_used"),
]


def anchor_errors():
    errors = []
    for label, path, before, after, *_ in CASES:
        text = (CRATE / path).read_text()
        count = text.count(before)
        if count != 1:
            errors.append(f"{label}: {path} holds its snippet {count} times, not once")
        if before == after:
            errors.append(f"{label}: the mutation changes nothing")
    labels = [case[0] for case in CASES]
    if len(set(labels)) != len(labels):
        errors.append("duplicate labels")
    return errors


def run(command):
    print("$ " + " ".join(command), flush=True)
    result = subprocess.run(command, cwd=ROOT, capture_output=True, text=True)
    return result.returncode, result.stdout + result.stderr


def verdict(case, code, output):
    label, _, _, _, test_file, test, expect = case
    if expect == "clippy::unwrap_used":
        # clippy names the lint "clippy::unwrap-used" in its note and
        # "#unwrap_used" in the lint index link; the underscore form with the
        # clippy:: prefix never appears.
        return (code != 0 and "used `unwrap()`" in output
                and ("clippy::unwrap-used" in output or "#unwrap_used" in output))
    if expect == "ambiguous":
        return (code != 0 and "AmbiguousIfImpl" in output
                and ("error[E0283]" in output or "error[E0282]" in output))
    if "error[E" in output or "could not compile" in output:
        return False
    return code != 0 and f"test {test} ... FAILED" in output and "running 1 test" in output


def run_case(case):
    label, path, before, after, test_file, test, expect = case
    file = CRATE / path
    original = file.read_bytes()
    try:
        file.write_text(original.decode().replace(before, after, 1))
        if expect == "clippy::unwrap_used":
            command = ["cargo", "clippy", "--locked", "-p", "yebisu-et", "--all-targets",
                       "--", "-D", "warnings"]
        else:
            command = ["cargo", "test", "--locked", "-p", "yebisu-et", "--test", test_file,
                       "--", "--exact", test]
        code, output = run(command)
    finally:
        file.write_bytes(original)
    passed = verdict(case, code, output)
    where = "clippy" if test_file is None else f"tests/{test_file}.rs::{test}"
    if passed:
        print(f"ET_MUTATION {label}: {where} failed as required ({expect})", flush=True)
    else:
        print(f"ET_MUTATION {label}: {where} did NOT fail as required ({expect}); output:")
        print(output[-4000:], flush=True)
    return passed


def digest():
    return {path: hashlib.sha256(path.read_bytes()).hexdigest()
            for path in sorted((CRATE / "src").glob("*.rs"))}


def main(argv):
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    errors = anchor_errors()
    for error in errors:
        print(f"FAIL: {error}")
    if errors:
        return 1
    if argv == ["--check-anchors"]:
        print(f"anchors: {len(CASES)} cases, each snippet found once")
        return 0
    chosen = [case for case in CASES if not argv or case[0] in argv]
    unknown = set(argv) - {case[0] for case in CASES}
    if unknown:
        print(f"FAIL: unknown cases {sorted(unknown)}")
        return 1
    before = digest()
    results = [run_case(case) for case in chosen]
    if digest() != before:
        print("FAIL: a source file was not restored byte for byte")
        return 1
    code, output = run(["cargo", "test", "--locked", "-p", "yebisu-et"])
    if code != 0:
        print(output[-4000:])
        print("FAIL: the restored crate's tests do not pass")
        return 1
    failed = len(results) - sum(results)
    print(f"ET_MUTATIONS: {sum(results)}/{len(results)} failed as required; "
          "the restored crate's tests pass", flush=True)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
