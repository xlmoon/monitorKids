#!/usr/bin/env bash
# 在 ECS 上运行：SQLite 热备份，保留 7 份
set -euo pipefail
DATA=/opt/monitorkids/data
mkdir -p "$DATA/backups"
sqlite3 "$DATA/monitorkids.db" ".backup '$DATA/backups/mk-$(date +%Y%m%d).db'"
ls -1t "$DATA"/backups/mk-*.db 2>/dev/null | tail -n +8 | xargs -r rm -f
echo "backup ok: $(date)"