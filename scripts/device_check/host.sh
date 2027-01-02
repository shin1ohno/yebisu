#!/usr/bin/env bash
# The throw-away host for the visit with a prepared host (docs/device-session.md,
# "The prepared host"). Everything is in scripts/device_check/host.py; this is the name
# that the documents use.
#
#   host.sh prepare [--key FILE]... [--address A] [--out FILE]
#   host.sh status
#   host.sh log [--into DIR]
#   host.sh remove
set -euo pipefail
exec python3 -I -B "$(cd "$(dirname "$0")" && pwd)/host.py" "$@"
