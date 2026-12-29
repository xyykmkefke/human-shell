#!/usr/bin/env bash
# winit-smoke 键位 / 命令面板 / 平铺回归（WSL2 Xvfb + xdotool）
#
# 用法：
#   ./regression.sh                      # 纯键位回归（无 MCP，4s 退出）
#   WINIT_SMOKE_MCP=... WINIT_SMOKE_BRIDGE=... WINIT_SMOKE_SPOOL=... ./regression.sh
#                                        # 追加 Handoff Dock + handoff.release 控制面闭环断言
set -uo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
BIN="${WINIT_SMOKE_BIN:-$HERE/target/debug/winit-smoke}"
DISPLAY_NUM="${WINIT_SMOKE_DISPLAY:-:99}"
LOG="${WINIT_SMOKE_LOG:-/tmp/winit-smoke-regression.log}"

if [ ! -x "$BIN" ]; then
  echo "winit-smoke binary not found: $BIN" >&2
  exit 1
fi

XVFB_PID=""
if ! xdpyinfo -display "$DISPLAY_NUM" >/dev/null 2>&1; then
  Xvfb "$DISPLAY_NUM" -screen 0 1024x768x24 >/dev/null 2>&1 &
  XVFB_PID=$!
  sleep 1
fi
export DISPLAY="$DISPLAY_NUM"
unset WAYLAND_DISPLAY

"$BIN" > "$LOG" 2>&1 &
APP_PID=$!

WID=""
for _ in $(seq 1 60); do
  WID="$(xdotool search --name "human-shell winit smoke" 2>/dev/null | head -1 || true)"
  [ -n "$WID" ] && break
  sleep 0.1
done

if [ -z "$WID" ]; then
  echo "window not found; log tail:" >&2
  tail -20 "$LOG" >&2
  kill "$APP_PID" 2>/dev/null || true
  [ -n "$XVFB_PID" ] && kill "$XVFB_PID" 2>/dev/null || true
  exit 1
fi

xdotool windowfocus --sync "$WID" 2>/dev/null || true
sleep 0.2
for chord in ctrl+shift+h ctrl+shift+v alt+h ctrl+shift+p ctrl+shift+w; do
  xdotool key "$chord"
  sleep 0.25
done

wait "$APP_PID"
APP_EXIT=$?
[ -n "$XVFB_PID" ] && kill "$XVFB_PID" 2>/dev/null || true

FAIL=0
check() {
  if grep -qF "$1" "$LOG"; then
    echo "PASS: $1"
  else
    echo "FAIL: $1"
    FAIL=1
  fi
}

check "key Ctrl+Shift+H -> SplitHorizontal ok=true"
check "key Ctrl+Shift+V -> SplitVertical ok=true"
check "key Alt+H -> FocusLeft ok=true"
check "key Ctrl+Shift+P -> TogglePalette ok=true"
check "key Ctrl+Shift+W -> ClosePane ok=true"
check "[winit-smoke] frames="
check "fences_ok="

if [ -n "${WINIT_SMOKE_MCP:-}" ]; then
  check 'mcp navigate title="Winit Shell E2E"'
  check "handoff.release released=true"
  check "restored=true"
  check "dock renderer frames="
fi

if [ "$APP_EXIT" -ne 0 ]; then
  echo "FAIL: winit-smoke exit code $APP_EXIT"
  FAIL=1
fi

echo "log: $LOG"
echo "REGRESSION_EXIT=$FAIL"
exit "$FAIL"
