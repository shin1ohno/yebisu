#!/usr/bin/env bash
# Claude Code against the mock, past every first-run question.
# LAB_VERSION: empty for the installed one, or a version fetch.sh installed.
# Variants: default: as it starts for a new user; inline: "tui": "default", the
# renderer that stays in the main screen; vim: "editorMode": "vim"; suggest: asks
# the model (here the mock) what the person may type next, and shows it in grey.
set -euo pipefail
. "$(dirname "$0")/../lib.sh"
if [ -n "${LAB_VERSION:-}" ]; then
  program=$progs/claude/$LAB_VERSION/node_modules/.bin/claude
else
  program=/opt/node22/bin/claude
fi
[ -x "$program" ] || { echo "no Claude Code at $program (see fetch.sh)" >&2; exit 2; }
tui=
editor=normal
quiet=(CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1)
case ${variant:=default} in
default) ;;
inline) tui='"tui": "default", ' ;;
vim) editor=vim ;;
suggest) quiet=(CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION=1) ;;
*) lab_unknown ;;
esac
lab_git_project

# A made-up key; Claude Code asks once about a key it finds unless the last 20
# characters are listed as approved.
key=sk-ant-api03-typing-lab-not-a-real-key-0000000000000000
version=${LAB_VERSION:-2.1.358}
mkdir -p "$home/.claude"
cat >"$home/.claude.json" <<JSON
{
  "autoUpdates": false,
  "editorMode": "$editor",
  "customApiKeyResponses": { "approved": ["${key: -20}"], "rejected": [] },
  "hasCompletedOnboarding": true,
  "hasResetAutoModeOptInForDefaultOffer": true,
  "hasSeenAutoDefaultNudge": true,
  "lastOnboardingVersion": "$version",
  "lastReleaseNotesSeen": "$version",
  "numStartups": 50,
  "officialMarketplaceAutoInstallAttempted": true,
  "officialMarketplaceAutoInstalled": true,
  "projects": {
    "$work": {
      "allowedTools": [],
      "hasCompletedProjectOnboarding": true,
      "hasTrustDialogAccepted": true,
      "projectOnboardingSeenCount": 5
    }
  },
  "theme": "dark"
}
JSON
cat >"$home/.claude/settings.json" <<JSON
{ $tui"theme": "dark", "permissions": { "defaultMode": "default" } }
JSON
lab_exec \
  ANTHROPIC_API_KEY="$key" \
  ANTHROPIC_BASE_URL="$mock" \
  "${quiet[@]}" \
  DISABLE_AUTOUPDATER=1 \
  DISABLE_ERROR_REPORTING=1 \
  DISABLE_TELEMETRY=1 \
  "$program"
