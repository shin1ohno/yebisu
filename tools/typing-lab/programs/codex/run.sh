#!/usr/bin/env bash
# OpenAI Codex CLI against the mock, past login, trust and update questions.
# LAB_VERSION: empty for 0.180.0, or a version fetch.sh installed.
# Variants: default; inline: --no-alt-screen.
set -euo pipefail
. "$(dirname "$0")/../lib.sh"
program=$progs/codex${LAB_VERSION:+-$LAB_VERSION}/node_modules/.bin/codex
if [ "${LAB_VERSION:-}" = 0.180.0 ]; then program=$progs/codex/node_modules/.bin/codex; fi
[ -x "$program" ] || { echo "no Codex at $program (see fetch.sh)" >&2; exit 2; }
# A name each version knows, so that it neither warns nor offers a newer one.
case ${LAB_VERSION:-0.180.0} in
0.1[0-5]*) model=gpt-5.6-sol ;;
*) model=gpt-6.2-sol ;;
esac
extra=()
case ${variant:=default} in
default) ;;
inline) extra=(--no-alt-screen) ;;
*) lab_unknown ;;
esac
lab_git_project

mkdir -p "$home/.codex"
cat >"$home/.codex/config.toml" <<TOML
model = "$model"
model_provider = "lab"
approval_policy = "on-request"
sandbox_mode = "workspace-write"
check_for_update_on_startup = false

[analytics]
enabled = false

[feedback]
enabled = false

# The daemon would outlive the terminal; the others only fetch things.
[features]
apps = false
daemon_auto_start = false
daemon_updates = false
plugins = false

[model_providers.lab]
name = "lab"
base_url = "$mock/v1"
env_key = "LAB_API_KEY"
wire_api = "responses"
request_max_retries = 0
supports_websockets = false

[projects."$work"]
trust_level = "trusted"
TOML
lab_exec CODEX_HOME="$home/.codex" LAB_API_KEY=typing-lab-not-a-real-key "$program" ${extra[@]+"${extra[@]}"}
