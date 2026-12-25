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
    # Checks the review of W0 and E1a found without a negative control.
    ("proto-unknown-type", "src/proto.rs",
     "other => Err(Error::UnknownPacketType(other)),",
     "_ => Ok(Self::KeepAlive),",
     "proto", "every_other_type_byte_is_refused", "FAILED"),
    ("proto-unknown-status", "src/proto.rs",
     "other => Err(Error::UnknownConnectStatus(other)),",
     "_ => Ok(Self::InvalidKey),",
     "proto", "connect_statuses_match_upstream", "FAILED"),
    ("wire-short-ciphertext", "src/wire.rs",
     "if ciphertext.len() < TAG_LEN {",
     "if ciphertext.len() < TAG_LEN - 1 {",
     "wire", "parse_refuses_malformed_packets", "FAILED"),
    ("wire-oversize", "src/wire.rs",
     "if body.len() > max {",
     "if body.len() > max + 1 {",
     "wire", "frame_message_refuses_oversize", "FAILED"),
    # tests/handshake.rs
    ("handshake-missing-challenge", "src/handshake.rs",
     "return Err(unproven(response.status));",
     "return Ok([0; CHALLENGE_LEN]);",
     "handshake", "answers_without_a_challenge_are_refused", "FAILED"),
    ("handshake-missing-challenge-session", "src/handshake.rs",
     "return Err(unproven(response.status));",
     "return Ok([0; CHALLENGE_LEN]);",
     "handshake", "a_missing_challenge_on_reconnect_ends_the_session", "FAILED"),
    ("handshake-proof-ignored", "src/handshake.rs",
     "prover.verify_reset_decision(client_id, challenge, &decision, &proof)?;",
     "let _ = prover.verify_reset_decision(client_id, challenge, &decision, &proof);",
     "handshake", "a_wrong_reset_proof_is_refused", "FAILED"),
    ("handshake-proof-ignored-session", "src/handshake.rs",
     "prover.verify_reset_decision(client_id, challenge, &decision, &proof)?;",
     "let _ = prover.verify_reset_decision(client_id, challenge, &decision, &proof);",
     "handshake", "a_wrong_reset_proof_on_reconnect_ends_the_session", "FAILED"),
    ("handshake-new-client", "src/handshake.rs",
     "if status != attempt.expected() || reset_required {",
     "if reset_required {",
     "handshake", "new_client_on_reconnect_is_refused", "FAILED"),
    ("handshake-new-client-session", "src/handshake.rs",
     "if status != attempt.expected() || reset_required {",
     "if reset_required {",
     "handshake", "new_client_on_reconnect_ends_before_anything_is_sealed", "FAILED"),
    ("handshake-reset", "src/handshake.rs",
     "if status != attempt.expected() || reset_required {",
     "if status != attempt.expected() {",
     "handshake", "reset_on_reconnect_is_refused", "FAILED"),
    ("handshake-reset-session", "src/handshake.rs",
     "if status != attempt.expected() || reset_required {",
     "if status != attempt.expected() {",
     "handshake", "reset_on_reconnect_ends_before_anything_is_sealed", "FAILED"),
    # A recovery that counts itself confirmed lets a replay pass (T3).
    ("handshake-replay", "src/session.rs",
     "                    self.phase = Phase::Live;\n"
     "                    // Only a packet etserver seals",
     "                    self.phase = Phase::Live;\n"
     "                    self.live = true;\n"
     "                    // Only a packet etserver seals",
     "handshake", "a_replayed_handshake_never_counts_as_connected", "FAILED"),
    # tests/backed.rs
    ("backed-data-cap", "src/backed.rs",
     "let length = usize::try_from(u32::from_be_bytes(*prefix)).unwrap_or(usize::MAX);\n"
     "        if length > MAX_DATA_PACKET {",
     "let length = usize::try_from(u32::from_be_bytes(*prefix)).unwrap_or(usize::MAX);\n"
     "        if length > MAX_DATA_PACKET * 128 {",
     "backed", "data_packets_above_the_cap_are_refused_at_once", "FAILED"),
    ("backed-catchup-budget", "src/backed.rs",
     "        && length > CATCHUP_BUDGET\n",
     "        && length > CATCHUP_BUDGET * 4\n",
     "backed", "catchups_above_the_budget_are_refused_at_once", "FAILED"),
    ("backed-catchup-entry-cap", "src/backed.rs",
     "let length = usize::try_from(length).map_err(|_| Error::CatchupEncoding)?;\n"
     "    if length > MAX_DATA_PACKET {",
     "let length = usize::try_from(length).map_err(|_| Error::CatchupEncoding)?;\n"
     "    if length > MAX_DATA_PACKET * 128 {",
     "backed", "malformed_catchups_are_refused", "FAILED"),
    ("backed-sequence-reset", "src/backed.rs",
     "if header.reset.unwrap_or(false) || header.reset_salt",
     "if header.reset_salt",
     "backed", "sequence_headers_round_trip_and_refuse_resets", "FAILED"),
    ("backed-sequence-reset-session", "src/backed.rs",
     "if header.reset.unwrap_or(false) || header.reset_salt",
     "if header.reset_salt",
     "session", "a_sequence_reset_ends_the_session", "FAILED"),
    ("backed-sequence-ahead", "src/backed.rs",
     ".ok_or(Error::SequenceAhead { claimed, sent })?;",
     ".unwrap_or(0);",
     "backed", "a_peer_ahead_is_refused", "FAILED"),
    ("backed-catchup-unavailable", "src/backed.rs",
     "let skip = kept.checked_sub(missing).ok_or(",
     "let skip = Some(kept.saturating_sub(missing)).ok_or(",
     "backed", "the_backup_stays_bounded", "FAILED"),
    ("backed-backup-trim", "src/backed.rs",
     "while self.bytes > BACKUP_LIMIT\n",
     "while self.bytes > BACKUP_LIMIT * 2\n",
     "backed", "the_backup_stays_bounded", "FAILED"),
    ("backed-backup-trim-session", "src/backed.rs",
     "while self.bytes > BACKUP_LIMIT\n",
     "while self.bytes > BACKUP_LIMIT * 2\n",
     "session", "the_backup_stays_bounded", "FAILED"),
    ("backed-catchup-skip", "src/backed.rs",
     "buffer: self.packets.iter().skip(skip).cloned().collect(),",
     "buffer: self.packets.iter().skip(skip + 1).cloned().collect(),",
     "session", "a_cut_connection_resumes_without_loss_or_duplication", "FAILED"),
    ("backed-initial-first", "src/backed.rs",
     "if initial == started {",
     "if initial && started {",
     "backed", "the_first_packet_must_be_the_initial_response", "FAILED"),
    ("backed-initial-once", "src/backed.rs",
     "if initial == started {",
     "if !initial && !started {",
     "backed", "a_second_initial_response_is_out_of_order", "FAILED"),
    # T15: a packet counts only once it decodes as its type.
    ("backed-type-rewrite", "src/crypto.rs",
     "        let accepted = accept(&plaintext)?;\n        self.counter = counter;\n",
     "        self.counter = counter;\n        let accepted = accept(&plaintext)?;\n",
     "backed", "a_rewritten_type_leaves_the_count", "FAILED"),
    ("backed-flag", "src/wire.rs",
     "if flag != 1 {",
     "if flag > 1 {",
     "backed", "a_rewritten_flag_leaves_the_count", "FAILED"),
    # tests/keepalive.rs
    ("keepalive-missed", "src/keepalive.rs",
     "if self.waiting {",
     "if false {",
     "keepalive", "an_unanswered_probe_is_missed", "FAILED"),
    ("keepalive-probe-deadline", "src/keepalive.rs",
     "self.probe = Some(now + wait);",
     "self.waiting = true;\n            let _ = (now, wait);",
     "keepalive", "a_probe_near_the_deadline_gets_its_full_wait", "FAILED"),
    ("keepalive-probe-missed", "src/keepalive.rs",
     "            self.probe = None;\n            return Due::Missed;",
     "            self.probe = None;",
     "keepalive", "an_extra_probe_is_awaited", "FAILED"),
    ("keepalive-poll-extends", "src/keepalive.rs",
     "            _ => Due::Wait,",
     "            _ => {\n"
     "                self.deadline = self.deadline.map(|_| now + self.interval);\n"
     "                Due::Wait\n"
     "            }",
     "keepalive", "sending_never_extends_the_clock", "FAILED"),
    # tests/session.rs
    ("session-role", "src/session.rs",
     "} = Endpoint::new(passkey, Role::Client)?;",
     "} = Endpoint::new(passkey, Role::Server)?;",
     "session", "a_session_starts_with_its_initial_payload", "FAILED"),
    ("session-start-order", "src/session.rs",
     "        if !self.live {\n            return Ok(());\n        }\n"
     "        match self.keepalive.poll(now) {",
     "        match self.keepalive.poll(now) {",
     "session", "nothing_but_the_initial_payload_before_its_response", "FAILED"),
    ("session-first-loss", "src/session.rs",
     "if !self.receiver.started() || ends_session(&error) {",
     "if ends_session(&error) {",
     "session", "a_lost_first_connection_ends_the_session", "FAILED"),
    ("session-stderr-apart", "src/session.rs",
     "            ServerPacket::Stderr(bytes) => {\n",
     "            ServerPacket::Stderr(bytes) => {\n"
     "                self.output.extend(bytes.iter().copied());\n",
     "session", "stdout_and_stderr_stay_apart", "FAILED"),
    ("session-stderr-bound", "src/session.rs",
     ".saturating_sub(STDERR_LIMIT);",
     ".saturating_sub(STDERR_LIMIT * 2);",
     "session", "stderr_keeps_only_its_last_64_kib", "FAILED"),
    ("session-sequence-dup", "src/session.rs",
     "backed::sequence_header(self.receiver.opened())?;",
     "backed::sequence_header(self.receiver.opened().saturating_sub(1))?;",
     "session", "a_cut_connection_resumes_without_loss_or_duplication", "FAILED"),
    ("session-handshake-timeout", "src/session.rs",
     "            return Err(Error::HandshakeTimeout);",
     "            return Ok(());",
     "session", "a_60_second_stall_loses_nothing", "FAILED"),
    ("session-keepalive-missed", "src/session.rs",
     "Due::Missed => return Err(Error::KeepAliveMissed),",
     "Due::Missed => {}",
     "session", "an_unanswered_keep_alive_loses_the_connection", "FAILED"),
    ("session-keepalive-missed-600", "src/session.rs",
     "Due::Missed => return Err(Error::KeepAliveMissed),",
     "Due::Missed => {}",
     "session", "a_600_second_stall_loses_nothing", "FAILED"),
    ("session-input-bound", "src/session.rs",
     ".min(INPUT_LIMIT.saturating_sub(self.input.len()));",
     ".min(INPUT_LIMIT * 2);",
     "session", "input_waits_in_a_bounded_buffer", "FAILED"),
    ("session-output-bound", "src/session.rs",
     "while self.output.len() < OUTPUT_LIMIT && matches!(self.phase, Phase::Live) {",
     "while matches!(self.phase, Phase::Live) {",
     "session", "output_waits_for_its_reader", "FAILED"),
    # A session that runs its clocks while its reader holds the output
    # misses the echo it has stopped reading.
    ("session-reader-stall", "src/session.rs",
     "        if self.output.len() >= OUTPUT_LIMIT {\n            // The session waits",
     "        if false {\n            // The session waits",
     "session", "output_waits_for_its_reader", "FAILED"),
    ("session-catchup-progress", "src/session.rs",
     "if !bytes.is_empty() && !self.live && self.deadline.is_some() {",
     "if false {",
     "session", "a_slow_catchup_completes", "FAILED"),
    ("session-retry-limit", "src/session.rs",
     "if self.retry_later >= RETRY_LATER_LIMIT {",
     "if self.retry_later >= RETRY_LATER_LIMIT * 100 {",
     "session", "retry_later_is_retried_a_bounded_number_of_times", "FAILED"),
    # tests/stream.rs
    ("stream-redial", "src/stream.rs",
     "        *socket = None;\n        *next_dial = now + timing.retry;",
     "        *next_dial = now + timing.retry;",
     "stream", "an_unanswered_keep_alive_reconnects", "FAILED"),
    # Work that must not wait for the worker's next deadline.
    ("stream-write-rings", "src/stream.rs",
     "                drop(state);\n                self.shared.wake.ring();\n",
     "                drop(state);\n",
     "nudge", "a_long_batch_is_written_without_further_nudges", "FAILED"),
    ("stream-check-rings", "src/stream.rs",
     "        state.session.probe();\n        self.shared.wake.ring();\n",
     "        state.session.probe();\n",
     "stream", "a_check_and_a_kill_are_sent_at_once", "FAILED"),
    ("stream-kill-rings", "src/stream.rs",
     "        state.session.kill();\n        self.shared.wake.ring();\n",
     "        state.session.kill();\n",
     "stream", "a_check_and_a_kill_are_sent_at_once", "FAILED"),
    ("stream-drop-rings", "src/stream.rs",
     "            state.closing = true;\n        }\n        self.shared.wake.ring();\n",
     "            state.closing = true;\n        }\n",
     "stream", "a_dropped_stream_closes_its_socket_at_once", "FAILED"),
    ("stream-drained-rings", "src/stream.rs",
     "            if drained {\n",
     "            if false {\n",
     "stream", "a_full_output_flows_on_once_it_is_read", "FAILED"),
    ("stream-full-socket", "src/stream.rs",
     "let waited = turn.read.then_some(&*stream);",
     "let waited = Some(&*stream);",
     "stream", "a_full_output_hides_a_closed_socket", "FAILED"),
    ("wake-once", "src/wake.rs",
     "        if self.rung.swap(true, Ordering::AcqRel) {\n            return;\n        }\n",
     "",
     "nudge", "rings_do_not_pile_up", "FAILED"),
    ("wake-again", "src/wake.rs",
     "            Ok(_) => {\n                self.rung.store(false, Ordering::Release);\n",
     "            Ok(_) => {\n",
     "nudge", "a_long_batch_is_written_without_further_nudges", "FAILED"),
    # What returns a read, and what must not.
    ("stream-batch", "src/stream.rs",
     "                self.shared.bell.return_once();\n                return Ok(count);\n",
     "                return Ok(count);\n",
     "nudge", "a_long_batch_is_written_without_further_nudges", "FAILED"),
    ("stream-refused-dial", "src/stream.rs",
     "                        shared.bell.return_once();\n",
     "",
     "nudge", "a_refused_dial_returns_the_read_at_once", "FAILED"),
    ("bell-nudge-rings", "src/bell.rs",
     "        flags.nudges = true;\n        flags.nudged = true;\n"
     "        self.rung.notify_all();\n",
     "        flags.nudges = true;\n        flags.nudged = true;\n",
     "nudge", "a_nudge_returns_the_read_in_progress", "FAILED"),
    ("bell-nudge-sticks", "src/bell.rs",
     "        self.flags().ready = false;\n",
     "        let mut flags = self.flags();\n        flags.ready = false;\n"
     "        flags.nudged = false;\n",
     "nudge", "a_nudge_before_the_read_sticks", "FAILED"),
    ("bell-output-rings", "src/bell.rs",
     "        if !std::mem::replace(&mut self.flags().ready, true) {\n"
     "            self.rung.notify_all();\n        }\n",
     "        self.flags().ready = true;\n",
     "nudge", "output_returns_a_long_read", "FAILED"),
    ("bell-idle", "src/bell.rs",
     "let longest = if flags.nudges && flags.lively == 0 {",
     "let longest = if false {",
     "nudge", "a_nudge_returns_the_read_in_progress", "FAILED"),
    ("bell-first-nudge", "src/bell.rs",
     "let longest = if flags.nudges && flags.lively == 0 {",
     "let longest = if flags.lively == 0 {",
     "nudge", "a_caller_that_never_nudged_keeps_the_short_wait", "FAILED"),
    ("bell-lively", "src/bell.rs",
     "let longest = if flags.nudges && flags.lively == 0 {",
     "let longest = if flags.nudges {",
     "nudge", "a_lively_stream_keeps_its_reads_short", "FAILED"),
    ("bell-lively-count", "src/bell.rs",
     "flags.lively = flags.lively.saturating_sub(1);",
     "flags.lively = 0;",
     "nudge", "a_lively_stream_keeps_its_reads_short", "FAILED"),
    ("bell-lively-rings", "src/bell.rs",
     "        // A long wait in progress becomes a short one.\n"
     "        self.rung.notify_all();\n",
     "",
     "nudge", "a_guard_shortens_the_read_in_progress", "FAILED"),
    # tests/deadlines.rs: the worker sleeps until the session's next deadline.
    ("session-deadline-clock", "src/session.rs",
     "            .chain(self.keepalive.deadline())\n",
     "",
     "deadlines", "an_idle_connection_is_kept_by_its_deadlines_alone", "FAILED"),
    ("session-deadline-handshake", "src/session.rs",
     "        self.deadline\n            .into_iter()\n"
     "            .chain(self.keepalive.deadline())\n            .min()\n",
     "        self.keepalive.deadline()\n",
     "deadlines", "a_silent_handshake_times_out_at_its_deadline", "FAILED"),
    ("session-drained-clocks", "src/session.rs",
     "        if drained {\n",
     "        if false {\n",
     "deadlines", "a_reader_that_drains_just_before_a_stale_deadline_keeps_the_link",
     "FAILED"),
    ("keepalive-probe-first", "src/keepalive.rs",
     "self.deadline.into_iter().chain(self.probe).min()",
     "self.deadline",
     "keepalive", "the_next_deadline_is_the_probes_when_it_comes_first", "FAILED"),
    ("keepalive-probe-first-session", "src/keepalive.rs",
     "self.deadline.into_iter().chain(self.probe).min()",
     "self.deadline",
     "deadlines", "an_unanswered_probe_is_noticed_at_its_deadline", "FAILED"),
    # tests/bootstrap.rs
    ("bootstrap-suffix", "src/bootstrap.rs",
     "Some(_) => return Err(Error::IdPasskey),",
     "Some(_) => {}",
     "bootstrap", "malformed_lines_are_refused", "FAILED"),
    ("bootstrap-placeholder", "src/bootstrap.rs",
     "if passkey == PLACEHOLDER_PASSKEY {",
     "if passkey.is_empty() {",
     "bootstrap", "malformed_lines_are_refused", "FAILED"),
    ("bootstrap-bound", "src/bootstrap.rs",
     "Ok(None) if self.output.len() >= CAPACITY => {",
     "Ok(None) if self.output.len() > CAPACITY => {",
     "bootstrap", "output_before_the_line_is_bounded", "FAILED"),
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
