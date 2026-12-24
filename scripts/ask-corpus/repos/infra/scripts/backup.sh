#!/usr/bin/env bash
# Nightly dump of the orders database. Keeps 14 files.
set -euo pipefail
out=/var/backups/orders
mkdir -p "$out"
file="$out/orders-$(date +%F).dump"
pg_dump --format=custom "$DATABASE_URL" > "$file"
aws s3 cp "$file" s3://example-prod-backups/orders/
ls -1t "$out"/orders-*.dump | tail -n +15 | xargs -r rm --
