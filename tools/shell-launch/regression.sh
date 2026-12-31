#!/usr/bin/env bash
# shell-launch 回归（WSL2 Xvfb + xdotool）：地址栏 / 页内查找 / 命令面板 / 平铺键位 / 工作区持久化 / 可选 Handoff Dock。
#
# 用法：
#   ./regression.sh
#   SHELL_LAUNCH_MCP=/root/g3/bin/browserd-mcp SHELL_LAUNCH_BRIDGE=/root/g3/bin/servo-bridge \
#   SHELL_LAUNCH_SPOOL=/tmp/shell-launch-spool ./regression.sh    # 追加 Handoff Dock + handoff.release 断言
set -uo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
if [ -z "${SHELL_LAUNCH_BIN:-}" ]; then
  if [ -x "$HERE/target/debug/shell-launch" ]; then
    BIN="$HERE/target/debug/shell-launch"
  else
    BIN="/root/g0c/target-linux/debug/shell-launch"
  fi
else
  BIN="$SHELL_LAUNCH_BIN"
fi
DISPLAY_NUM="${SHELL_LAUNCH_DISPLAY:-:98}"
LOG="${SHELL_LAUNCH_LOG:-/tmp/shell-launch-regression.log}"
LOG2="${SHELL_LAUNCH_LOG2:-/tmp/shell-launch-regression-restore.log}"
WS="${SHELL_LAUNCH_WORKSPACE:-/tmp/shell-launch-workspace.json}"
PORT="${SHELL_LAUNCH_PORT:-8796}"

if [ ! -x "$BIN" ]; then
  echo "shell-launch binary not found: $BIN" >&2
  exit 1
fi

PAGE_DIR="$(mktemp -d)"
cat > "$PAGE_DIR/index.html" <<'HTML'
<!doctype html><html><head><title>Shell Launch Regression</title></head>
<body><h1>shell-launch 回归页</h1><p>find-target here</p></body></html>
HTML

python3 -m http.server "$PORT" --bind 127.0.0.1 --directory "$PAGE_DIR" >/dev/null 2>&1 &
HTTP_PID=$!
sleep 0.5

XVFB_PID=""
if ! xdpyinfo -display "$DISPLAY_NUM" >/dev/null 2>&1; then
  Xvfb "$DISPLAY_NUM" -screen 0 1024x768x24 >/dev/null 2>&1 &
  XVFB_PID=$!
  sleep 1
fi
export DISPLAY="$DISPLAY_NUM"
unset WAYLAND_DISPLAY

rm -f "$WS" "$LOG" "$LOG2"
ARGS=("http://127.0.0.1:$PORT/index.html" --frames 30 --seconds 14 --workspace "$WS")
if [ -n "${SHELL_LAUNCH_MCP:-}" ]; then
  ARGS+=(--mcp "$SHELL_LAUNCH_MCP" --bridge "${SHELL_LAUNCH_BRIDGE:-/root/g3/bin/servo-bridge}" --spool "${SHELL_LAUNCH_SPOOL:-/tmp/shell-launch-spool}")
fi
"$BIN" "${ARGS[@]}" > "$LOG" 2>&1 &
APP_PID=$!

WID=""
for _ in $(seq 1 80); do
  WID="$(xdotool search --name "shell-launch" 2>/dev/null | head -1 || true)"
  [ -n "$WID" ] && break
  sleep 0.1
done

if [ -z "$WID" ]; then
  echo "window not found; log tail:" >&2
  tail -20 "$LOG" >&2
  kill "$APP_PID" 2>/dev/null || true
  kill "$HTTP_PID" 2>/dev/null || true
  [ -n "$XVFB_PID" ] && kill "$XVFB_PID" 2>/dev/null || true
  exit 1
fi

xdotool windowfocus --sync "$WID" 2>/dev/null || true
sleep 0.8

# M2: 页内查找
xdotool key ctrl+f
sleep 0.2
xdotool type --delay 30 "find-target"
sleep 0.2
xdotool key Return
sleep 0.6

# M2: 命令面板 → Split Horizontal
xdotool key ctrl+shift+p
sleep 0.3
xdotool type --delay 30 "split"
sleep 0.2
xdotool key Return
sleep 0.4

# M3: 平铺键位
xdotool key ctrl+shift+v
sleep 0.3
xdotool key alt+h
sleep 0.3
xdotool key ctrl+shift+w
sleep 0.3

# M2: 地址栏导航（无 scheme 的本地地址 → http://）
xdotool key ctrl+l
sleep 0.2
xdotool type --delay 20 "127.0.0.1:$PORT/index.html"
sleep 0.2
xdotool key Return
sleep 1.0

wait "$APP_PID"
APP_EXIT=$?

# M3: 用同一 workspace 重启，检查恢复
"$BIN" about:blank --frames 5 --seconds 2 --workspace "$WS" > "$LOG2" 2>&1
RESTORE_EXIT=$?

kill "$HTTP_PID" 2>/dev/null || true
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
check2() {
  if grep -qF "$1" "$LOG2"; then
    echo "PASS(restore): $1"
  else
    echo "FAIL(restore): $1"
    FAIL=1
  fi
}

check "address open"
check 'find query="find-target" matches=1'
check "palette open"
check "palette exec cmd:split-h"
check "key Ctrl+Shift+V -> SplitVertical ok=true"
check "key Alt+H -> FocusLeft ok=true"
check "key Ctrl+Shift+W -> ClosePane ok=true"
check "navigate url=http://127.0.0.1:$PORT/index.html"
check "workspace saved"
check "[shell-launch] frames="
check "fences_ok="

check2 "workspace restored"
check2 "[shell-launch] frames="

SAVED="$(grep -o 'workspace saved path=[^ ]* panes=[0-9]* focused=[0-9]*' "$LOG" | head -1)"
RESTORED="$(grep -o 'workspace restored path=[^ ]* panes=[0-9]* focused=[0-9]*' "$LOG2" | head -1)"
SAVED_STATE="$(printf '%s' "$SAVED" | grep -o 'panes=[0-9]* focused=[0-9]*' | head -1)"
RESTORED_STATE="$(printf '%s' "$RESTORED" | grep -o 'panes=[0-9]* focused=[0-9]*' | head -1)"
if [ -n "$SAVED_STATE" ] && [ "$SAVED_STATE" = "$RESTORED_STATE" ]; then
  echo "PASS: workspace roundtrip ($SAVED_STATE)"
else
  echo "FAIL: workspace roundtrip saved='$SAVED_STATE' restored='$RESTORED_STATE'"
  FAIL=1
fi

if [ -n "${SHELL_LAUNCH_MCP:-}" ]; then
  check "dock window created"
  check "dock release action="
  check "dock window closed"
  check "handoff.release released=true"
  check "restored=true"
fi

if [ "$APP_EXIT" -ne 0 ]; then
  echo "FAIL: shell-launch exit code $APP_EXIT"
  FAIL=1
fi
if [ "$RESTORE_EXIT" -ne 0 ]; then
  echo "FAIL: shell-launch restore exit code $RESTORE_EXIT"
  FAIL=1
fi

echo "log: $LOG"
echo "restore log: $LOG2"
echo "LAUNCH_REGRESSION_EXIT=$FAIL"
exit "$FAIL"
