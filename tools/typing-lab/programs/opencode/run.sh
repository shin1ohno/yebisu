#!/usr/bin/env bash
# OpenCode with one provider, the mock.
set -euo pipefail
. "$(dirname "$0")/../lib.sh"
program=$progs/other/opencode/node_modules/.bin/opencode
[ -x "$program" ] || { echo "no OpenCode at $program" >&2; exit 2; }
case ${variant:=default} in default) ;; *) lab_unknown ;; esac
lab_git_project
mkdir -p "$home/.config/opencode"
cat >"$home/.config/opencode/opencode.json" <<JSON
{
  "autoupdate": false,
  "share": "disabled",
  "model": "lab/mock",
  "provider": {
    "lab": {
      "npm": "@ai-sdk/openai-compatible",
      "name": "lab",
      "options": { "baseURL": "$mock/v1", "apiKey": "typing-lab-not-a-real-key" },
      "models": { "mock": { "name": "mock" } }
    }
  }
}
JSON
lab_exec OPENCODE_DISABLE_AUTOUPDATE=1 OPENCODE_DISABLE_MODELS_FETCH=1 "$program"
