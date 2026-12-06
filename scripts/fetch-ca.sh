#!/usr/bin/env bash
# 从你的服务器拉取 Caddy 内部 CA 根证书到 Agent 资源（TLS 固定信任）
# 前置：config.sh 已填写；服务器已按 docs/setup.md 部署 Caddy
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
source "$ROOT/config.sh"
DEST="$ROOT/agent/app/src/main/res/raw/caddy_root.crt"
mkdir -p "$(dirname "$DEST")"
scp -i "$MK_SSH_KEY" "$MK_SERVER:/opt/monitorkids/caddy-data/caddy/pki/authorities/local/root.crt" "$DEST"
echo "CA 证书已就位: $DEST"