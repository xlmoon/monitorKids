#!/usr/bin/env bash
# monitorKids 部署脚本：同步 → 远端构建 → mv 原子替换 → 重启 → 健康检查
# 前置：cp config.example.sh config.sh 并填写；服务器侧配置见 docs/setup.md
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
if [[ ! -f "$ROOT/config.sh" ]]; then
  echo "缺少 config.sh：请先 cp config.example.sh config.sh 并填写" >&2
  exit 1
fi
# shellcheck disable=SC1091
source "$ROOT/config.sh"
: "${MK_SSH_KEY:?MK_SSH_KEY 未设置}" "${MK_SERVER:?MK_SERVER 未设置}"

SSH="ssh -i $MK_SSH_KEY"
REMOTE=/opt/monitorkids

echo "==> 同步源码"
tar czf - -C "$ROOT/server" --exclude target --exclude data . 2>/dev/null | \
  $SSH "$MK_SERVER" "mkdir -p $REMOTE/src && tar xzf - -C $REMOTE/src 2>/dev/null"

if [[ "${1:-}" != "--no-build" ]]; then
  echo "==> 远端构建（增量）"
  $SSH "$MK_SERVER" '. ~/.cargo/env && cd '"$REMOTE"'/src && { cargo build --release > /tmp/mk-build.log 2>&1 || { tail -30 /tmp/mk-build.log; exit 1; }; } && tail -2 /tmp/mk-build.log'
  echo "==> 安装二进制（mv 原子替换，保留上一版用于回滚）"
  $SSH "$MK_SERVER" "mkdir -p $REMOTE/bin && \
    [ -f $REMOTE/bin/monitorkids-server ] && cp $REMOTE/bin/monitorkids-server $REMOTE/bin/monitorkids-server.prev || true; \
    cp $REMOTE/src/target/release/monitorkids-server $REMOTE/bin/.new-server && \
    mv $REMOTE/bin/.new-server $REMOTE/bin/monitorkids-server && \
    cp $REMOTE/src/target/release/simulate $REMOTE/bin/.new-sim && \
    mv $REMOTE/bin/.new-sim $REMOTE/bin/simulate"
fi

echo "==> 重启服务"
$SSH "$MK_SERVER" 'systemctl restart monitorkids && sleep 1 && systemctl is-active monitorkids'

echo "==> 健康检查"
$SSH "$MK_SERVER" 'curl -sf -o /dev/null -w "login page HTTP %{http_code}\n" http://127.0.0.1:8080/login'
echo "==> 完成"