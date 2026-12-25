#!/usr/bin/env bash
# Gemini CLI with a made-up key; its requests go to the mock, which answers them
# with nothing useful: only its input box is of interest.
set -euo pipefail
. "$(dirname "$0")/../lib.sh"
program=$progs/other/gemini/node_modules/.bin/gemini
[ -x "$program" ] || { echo "no Gemini CLI at $program" >&2; exit 2; }
case ${variant:=default} in default) ;; *) lab_unknown ;; esac
lab_git_project
mkdir -p "$home/.gemini"
cat >"$home/.gemini/settings.json" <<JSON
{
  "general": { "enableAutoUpdate": false, "enableAutoUpdateNotification": false },
  "privacy": { "usageStatisticsEnabled": false },
  "security": { "auth": { "selectedType": "gemini-api-key" }, "folderTrust": { "enabled": false } },
  "telemetry": { "enabled": false },
  "ui": { "hideTips": true }
}
JSON
lab_exec GEMINI_API_KEY=typing-lab-not-a-real-key GOOGLE_GEMINI_BASE_URL="$mock" "$program"
