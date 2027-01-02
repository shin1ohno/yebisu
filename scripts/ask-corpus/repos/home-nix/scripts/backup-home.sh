#!/usr/bin/env bash
# Back up the home folder to the NAS. Runs every night from cron.
set -euo pipefail
rsync -a --delete --exclude node_modules --exclude target ~/work/ nas:/backup/work/
