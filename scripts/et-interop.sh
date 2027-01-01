#!/usr/bin/env bash
# E1d: yebisu-et against a real etserver 7.1.1 (docs/et-transport.md). CI's
# et-interop job runs it on an ephemeral Ubuntu 24.04 runner: it installs a
# root daemon from a pinned package, so it refuses to run anywhere else.
#
#   et-interop.sh install            # etserver 7.1.1 from the pinned .deb
#   et-interop.sh test               # tests/interop.rs and tests/hijack.rs, then the log audit
#   et-interop.sh negative-controls  # each check must fail once its property is broken
#   et-interop.sh diagnose           # etserver's state and log tail, after a failure

set -euo pipefail

# The PPA's noble build of et-v7.1.1, pinned by digest (T14): a new upload
# changes the digest and fails the install instead of testing another build.
ET_DEB_URL=https://ppa.launchpadcontent.net/jgmath2000/et/ubuntu/pool/main/e/et/et_7.1.1-noble1_amd64.deb
ET_DEB_SHA256=88a80052002d833b5384679c1a841380972280ca8a0c9f7a9287c5ca061c5d54
ET_PACKAGE_VERSION=7.1.1-noble1
ET_PORT=2022

cd "$(git rev-parse --show-toplevel)"

if [[ "${GITHUB_ACTIONS:-}" != true || -z "${RUNNER_TEMP:-}" ]]; then
  echo "et-interop.sh installs and starts a root etserver; it runs only in CI's et-interop job" >&2
  exit 2
fi

WORK="$RUNNER_TEMP/et-interop"
export YEBISU_ET_INTEROP_HOME="$WORK/home"
export YEBISU_ET_INTEROP_RECORDS="$WORK/secrets/sessions"
export YEBISU_ET_INTEROP_PORT="$ET_PORT"
ET_LOG_DIR="$YEBISU_ET_INTEROP_HOME/.local/state/yebisu-et"
# How long the audit waits for a session's client id in etserver's log.
ID_WAIT_SECONDS=20
# Not a client id (those are 16 letters or digits), so no log can hold it.
NEVER_ISSUED_ID=yebisu-never-issued

fail() {
  echo "::error::$*" >&2
  exit 1
}

wait_for_port() {
  local tries=0
  until (exec 3<>"/dev/tcp/127.0.0.1/$ET_PORT") 2>/dev/null; do
    tries=$((tries + 1))
    ((tries < 100)) || fail "etserver does not listen on $ET_PORT"
    sleep 0.1
  done
}

install_etserver() {
  local deb="$RUNNER_TEMP/et.deb"
  # The PPA answers 503 now and then; the checksum decides what is accepted.
  curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 \
    --retry 6 --retry-delay 10 --retry-max-time 180 -o "$deb" "$ET_DEB_URL"
  echo "$ET_DEB_SHA256  $deb" | sha256sum --check --strict
  # The package's postinst would start et.service with the shipped et.cfg,
  # whose telemetry is on: keep it stopped until telemetry is off.
  printf '#!/bin/sh\nexit 101\n' | sudo tee /usr/sbin/policy-rc.d >/dev/null
  sudo chmod 755 /usr/sbin/policy-rc.d
  sudo apt-get update -qq
  sudo apt-get install -y --no-install-recommends "$deb"
  sudo rm -f /usr/sbin/policy-rc.d
  [[ "$(dpkg-query -W -f '${Version}' et)" == "$ET_PACKAGE_VERSION" ]] ||
    fail "et is $(dpkg-query -W -f '${Version}' et), not $ET_PACKAGE_VERSION"
  sudo sed -i 's/^telemetry = true$/telemetry = false/' /etc/et.cfg
  grep -qx 'telemetry = false' /etc/et.cfg || fail "telemetry is still on in /etc/et.cfg"
  sudo systemctl restart et
  wait_for_port
  etserver --version
  etserver --version | grep -q '7\.1\.1' || fail "etserver is not 7.1.1"
  systemctl show et --property=MainPID,ActiveState,ExecMainStartTimestamp
}

prepare() {
  rm -rf "$WORK"
  mkdir -p "$YEBISU_ET_INTEROP_HOME" "$YEBISU_ET_INTEROP_RECORDS"
  chmod 700 "$WORK" "$YEBISU_ET_INTEROP_HOME" "$(dirname "$YEBISU_ET_INTEROP_RECORDS")" \
    "$YEBISU_ET_INTEROP_RECORDS"
}

run_tests() {
  prepare
  cargo test --locked -p yebisu-et --test interop --test hijack -- --ignored
  audit_logs
}

# Whether etserver's logs (the remaining arguments) hold the id $1 within $2
# seconds. etserver flushes every log line (ET:src/base/LogHandler.cpp:27), so
# a logged id is found at the first try; the wait only bounds a slow write.
server_logs_hold() {
  local id=$1 seconds=$2 tries=0
  shift 2
  until sudo grep -qF -- "$id" "$@"; do
    tries=$((tries + 1))
    ((tries < seconds * 10)) || return 1
    sleep 0.1
  done
}

# T1, T2, T10: etterminal's log stays in the private `-l` directory, no log
# holds a passkey, and etserver's log mode is recorded. The id grep is the
# control that shows the passkey grep reads the right files.
audit_logs() {
  local mode loose server_logs records record name id passkey extra
  mode=$(stat -c %a "$ET_LOG_DIR")
  echo "etterminal log directory: $mode $ET_LOG_DIR"
  [[ "$mode" == 700 ]] || fail "etterminal's log directory is $mode, not 700"
  loose=$(find "$ET_LOG_DIR" -type f -perm /077)
  [[ -z "$loose" ]] || fail "etterminal logs readable by others: $loose"
  find "$ET_LOG_DIR" -type f -exec stat -c '%a %U %n' {} +
  mapfile -t server_logs < <(sudo find /tmp -maxdepth 1 -type f -name 'etserver*' | sort)
  ((${#server_logs[@]} > 0)) || fail "no etserver log under /tmp"
  echo "etserver logs (mode, owner, path):"
  sudo stat -c '%a %U %n' "${server_logs[@]}"
  # One file per session, named after its client id (tests/support/etserver.rs).
  mapfile -t records < <(find "$YEBISU_ET_INTEROP_RECORDS" -type f | sort)
  ((${#records[@]} >= 6)) || fail "only ${#records[@]} sessions were recorded"
  for record in "${records[@]}"; do
    name=$(basename "$record")
    id='' passkey='' extra=''
    read -r id passkey extra <"$record" || true
    # A malformed record would make every check below meaningless; the
    # passkey is never printed.
    [[ "$id" =~ ^[A-Za-z0-9]{16}$ && "$passkey" =~ ^[A-Za-z0-9]{32}$ &&
      -z "$extra" && "$id" == "$name" ]] || fail "malformed session record $name"
    server_logs_hold "$id" "$ID_WAIT_SECONDS" "${server_logs[@]}" ||
      fail "control: client id $id is not in etserver's log after ${ID_WAIT_SECONDS}s"
    compgen -G "$ET_LOG_DIR/*$id*" >/dev/null ||
      fail "control: no etterminal log is named after client id $id"
    if sudo grep -rqF -- "$passkey" "${server_logs[@]}" "$ET_LOG_DIR"; then
      fail "a passkey appears in a log"
    fi
  done
  # The id control must be able to fail: an id no session used is not found.
  if server_logs_hold "$NEVER_ISSUED_ID" 1 "${server_logs[@]}"; then
    fail "control: etserver's log holds $NEVER_ISSUED_ID, which no session used"
  fi
  echo "log audit: ${#records[@]} sessions; every id found, an unused id not found, no passkey in etserver's or etterminal's logs"
}

# Each case breaks one property, then the test that guards it must fail
# (`test NAME ... FAILED`); a compile error does not count. The file is
# restored byte for byte, also on an interrupt.
negative_case() {
  local label=$1 file=$2 before=$3 after=$4 test_file=$5 test=$6 output status
  # Outside $WORK, which prepare() empties.
  local backup="$RUNNER_TEMP/et-interop-backup"
  cp "$file" "$backup"
  trap 'cp "$RUNNER_TEMP/et-interop-backup" "'"$file"'"' EXIT INT TERM
  python3 -I - "$file" "$before" "$after" <<'PYTHON'
import sys
path, before, after = sys.argv[1:4]
text = open(path).read()
if text.count(before) != 1:
    sys.exit(f"{path} holds the snippet {text.count(before)} times, not once")
open(path, "w").write(text.replace(before, after, 1))
PYTHON
  prepare
  set +e
  output=$(cargo test --locked -p yebisu-et --test "$test_file" -- --ignored --exact "$test" 2>&1)
  status=$?
  set -e
  cp "$backup" "$file"
  trap - EXIT INT TERM
  if ((status != 0)) && [[ "$output" != *"error["* ]] &&
    [[ "$output" == *"test $test ... FAILED"* ]]; then
    echo "ET_INTEROP_NEGATIVE $label: $test_file::$test failed as required"
    printf '%s\n' "$output" | grep -E -A3 'panicked at|^Error:' | head -n 12
  else
    printf '%s\n' "$output" | tail -n 40
    fail "negative control $label: $test_file::$test did not fail (exit $status)"
  fi
}

negative_controls() {
  local before_digest
  before_digest=$(git diff --stat)
  # The input path changes one byte value: the 256-value check must see it.
  negative_case input-byte crates/yebisu-et/src/proto.rs \
    'buffer: Some(bytes.to_vec()),' \
    'buffer: Some(bytes.iter().map(|byte| byte.wrapping_add(u8::from(*byte == 0xff))).collect()),' \
    interop all_256_byte_values_cross_both_ways
  # A reconnection claims one packet more than it opened, so etserver's
  # catchup skips one: the no-loss check must see it.
  negative_case sequence-claim crates/yebisu-et/src/backed.rs \
    'let sequence_number = i32::try_from(opened).map_err(|_| Error::CounterExhausted)?;' \
    'let sequence_number = i32::try_from(opened + 1).map_err(|_| Error::CounterExhausted)?;' \
    interop output_sent_into_a_silent_link_comes_back_in_the_catchup
  # The "wrong" passkey is the right one: the refusal check must see that
  # etserver accepted it.
  negative_case wrong-passkey crates/yebisu-et/tests/interop.rs \
    "*first = if *first == b'a' { b'b' } else { b'a' };" \
    'let _ = first;' \
    interop a_wrong_passkey_is_refused_and_the_session_goes_on
  # The attacker opens its capture with a wrong passkey: the check that the
  # capture is the session's own sealed traffic must see it.
  negative_case capture-key crates/yebisu-et/tests/hijack.rs \
    'let opened = open_capture(&takeover, credentials.passkey.as_bytes())?;' \
    "let opened = open_capture(&takeover, &[b'a'; 32])?;" \
    hijack a_legacy_request_takes_the_connection_and_the_client_takes_it_back
  [[ "$(git diff --stat)" == "$before_digest" ]] || fail "a mutated file was not restored"
  git diff --exit-code -- crates/yebisu-et || fail "a mutated file was not restored"
  echo "ET_INTEROP_NEGATIVE: 4/4 failed as required; every file restored"
}

diagnose() {
  systemctl status et --no-pager || true
  sudo ss -Htnp "( sport = :$ET_PORT )" || true
  local log
  for log in $(sudo find /tmp -maxdepth 1 -type f -name 'etserver*' | sort); do
    echo "== $log (last 80 lines)"
    sudo tail -n 80 "$log"
  done
}

case "${1:-}" in
  install) install_etserver ;;
  test) run_tests ;;
  negative-controls) negative_controls ;;
  diagnose) diagnose ;;
  *)
    echo "usage: $0 install|test|negative-controls|diagnose" >&2
    exit 2
    ;;
esac
