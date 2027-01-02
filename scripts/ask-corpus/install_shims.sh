#!/bin/sh
# Usage: install_shims.sh DIR   One name per tool the recorded commands use.
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$1"; cp "$here/shim.py" "$1/.shim"; chmod 755 "$1/.shim"
for n in alembic ansible-playbook aws black brew bun cargo certbot createdb crontab curl docker docker-compose dropdb \
  eslint flyway gcloud gh go helm journalctl just kubectl mypy mysql npm npx pg_dump pg_restore pip pip3 playwright pnpm \
  poetry prisma psql pytest redis-cli rsync ruff rustup scp sops sqlite3 sqlx ssh sudo swift systemctl terraform tsc \
  uv vault vitest wget xcodebuild xcrun yarn swiftformat agvtool security defaults open hey hyperfine jupyter gsutil duckdb nix nix-collect-garbage nix-store nixos-rebuild pandoc websocat wrk staticcheck gofmt govulncheck shellcheck systemd-run instruments; do ln -sf .shim "$1/$n"; done
