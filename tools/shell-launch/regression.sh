#!/usr/bin/env bash
# shell-launch 回归（WSL2 Xvfb + xdotool）：
#   - 窗口上屏（widget surface + CPU 合成缓冲上传，`present frames=… red=… blue=…`）与自绘文字顶栏/查找高亮
#   - 鼠标滚轮/点击/键盘输入路由到真实 WebView（页面标题回显 `Scroll:…` / `Typed:abc`）
#   - 页内查找（3 处命中，DOM `<mark>` 高亮 + scrollIntoView，Enter 下一个命中）
#   - 命令面板 / 平铺键位 / 每窗格独立 WebView 多窗格合成（红/蓝两页分屏）/ 工作区持久化 / 可选 Handoff Dock 自绘。
#   - 窗口缩放 1000x700 重排重绘、历史后退/前进/重载、交互模式事件驱动循环 + Ctrl+Q 退出。
#
# 用法：
#   ./regression.sh
#   SHELL_LAUNCH_MCP=/root/g3/bin/browserd-mcp SHELL_LAUNCH_BRIDGE=/root/g3/bin/servo-bridge \
#   SHELL_LAUNCH_SPOOL=/tmp/shell-launch-spool ./regression.sh    # 追加 Handoff Dock 自绘 + handoff.release 断言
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
LOG3="${SHELL_LAUNCH_LOG3:-/tmp/shell-launch-regression-interactive.log}"
WS="${SHELL_LAUNCH_WORKSPACE:-/tmp/shell-launch-workspace.json}"
PORT="${SHELL_LAUNCH_PORT:-8796}"

if [ ! -x "$BIN" ]; then
  echo "shell-launch binary not found: $BIN" >&2
  exit 1
fi

PAGE_DIR="$(mktemp -d)"
cat > "$PAGE_DIR/index.html" <<'HTML'
<!doctype html><html><head><title>Shell Launch Regression</title>
<style>body{margin:0;font-family:sans-serif}div.blk{height:1200px}p{margin:20px}#q{position:fixed;top:40px;left:20px;width:240px;height:30px;font-size:16px;z-index:10}#sel{position:fixed;top:100px;left:0;font-size:32px;z-index:10}#link{position:fixed;top:170px;left:20px;font-size:24px;z-index:10}</style></head>
<body>
<input id="q" oninput="document.title='Typed:'+this.value">
<div id="sel">select-me-text more words</div>
<a id="link" href="red.html">go red</a>
<div class="blk"><p>first needle-item here</p></div>
<div class="blk"><p>second needle-item here</p></div>
<div class="blk"><p>third needle-item here</p></div>
<script>window.addEventListener('scroll', () => { if (!document.title.startsWith('Typed:')) document.title = 'Scroll:' + Math.round(window.scrollY); });</script>
</body></html>
HTML
cat > "$PAGE_DIR/red.html" <<'HTML'
<!doctype html><html><head><title>Red Pane</title></head>
<body style="margin:0;background:#ff0000"><h1 style="color:#ffffff">RED</h1></body></html>
HTML
cat > "$PAGE_DIR/blue.html" <<'HTML'
<!doctype html><html><head><title>Blue Pane</title></head>
<body style="margin:0;background:#0000ff"><h1 style="color:#ffffff">BLUE</h1></body></html>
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

rm -f "$WS" "$LOG" "$LOG2" "$LOG3"
ARGS=("http://127.0.0.1:$PORT/index.html" --frames 30 --seconds 34 --workspace "$WS")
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
sleep 1.0

# 点击页面链接 → 导航到 red.html；Alt+Left 回到 index.html
xdotool mousemove --window "$WID" 40 185
sleep 0.1
xdotool click 1
sleep 1.2
xdotool key alt+Left
sleep 1.0

# 鼠标滚轮 → 页面滚动（onscroll 把 scrollY 写进 title）
xdotool mousemove --window "$WID" 400 300
sleep 0.2
xdotool click 5
sleep 0.25
xdotool click 5
sleep 0.7

# 鼠标点击输入框 + 键盘输入 → 页面 input 收到字符（title 回显 Typed:abc）
xdotool mousemove --window "$WID" 80 55
sleep 0.2
xdotool click 1
sleep 0.4
xdotool type --delay 40 "abc"
sleep 0.8

# 拖选文本 → Ctrl+C 复制 → 点击输入框 Ctrl+V 粘贴（系统剪贴板 + 拖选）
xdotool mousemove --window "$WID" 30 115
sleep 0.1
xdotool mousedown 1
sleep 0.1
for x in 60 100 150 200 260 300; do
  xdotool mousemove --window "$WID" "$x" 115
  sleep 0.06
done
xdotool mouseup 1
sleep 0.4
xdotool key ctrl+c
sleep 0.5
xdotool mousemove --window "$WID" 100 55
sleep 0.1
xdotool click 1
sleep 0.4
xdotool key ctrl+v
sleep 0.6

# 右键菜单（Servo ContextMenu → 自绘菜单；Esc 关闭）
xdotool mousemove --window "$WID" 400 300
sleep 0.1
xdotool click 3
sleep 0.8
xdotool key Escape
sleep 0.5

# 点击页面空白处让 input 失焦，再进入查找
xdotool mousemove --window "$WID" 500 400
sleep 0.1
xdotool click 1
sleep 0.3

# 页内查找（3 处命中；Enter 滚动到第 1 处，再 Enter 到第 2 处并滚动）
xdotool key ctrl+f
sleep 0.2
xdotool type --delay 30 "needle-item"
sleep 0.2
xdotool key Return
sleep 0.7
xdotool key Return
sleep 0.8
xdotool key Escape
sleep 0.2

# 窗口缩放 → 画布与窗格按新尺寸重排（1000x700）
xdotool windowsize "$WID" 1000 700
sleep 1.0

# 命令面板 → Split Horizontal（2 窗格，新窗格获得焦点）
xdotool key ctrl+shift+p
sleep 0.3
xdotool type --delay 30 "split"
sleep 0.2
xdotool key Return
sleep 0.8

# 右窗格导航到蓝色页
xdotool key ctrl+l
sleep 0.2
xdotool type --delay 20 "127.0.0.1:$PORT/blue.html"
sleep 0.2
xdotool key Return
sleep 1.2

# 聚焦左窗格并导航到红色页 → 两窗格同时可见（红/蓝合成 + 上屏）
xdotool key alt+h
sleep 0.3
xdotool key ctrl+l
sleep 0.2
xdotool type --delay 20 "127.0.0.1:$PORT/red.html"
sleep 0.2
xdotool key Return
sleep 1.6

# 平铺键位（split-v → 3 窗格，聚焦左，关闭 → 2 窗格）
xdotool key ctrl+shift+v
sleep 0.5
xdotool key alt+h
sleep 0.3
xdotool key ctrl+shift+w
sleep 0.5

# 地址栏导航（无 scheme 的本地地址 → http://）
xdotool key ctrl+l
sleep 0.2
xdotool type --delay 20 "127.0.0.1:$PORT/index.html"
sleep 0.2
xdotool key Return
sleep 1.2

# 历史后退 / 前进 / 重载（Alt+Left / Alt+Right / Ctrl+R）
xdotool key alt+Left
sleep 0.9
xdotool key alt+Right
sleep 0.9
xdotool key ctrl+r
sleep 0.9

wait "$APP_PID"
APP_EXIT=$?

# 用同一 workspace 重启，检查恢复（2 窗格 → 2 个 WebView + 上屏）
"$BIN" about:blank --frames 5 --seconds 2 --workspace "$WS" > "$LOG2" 2>&1
RESTORE_EXIT=$?

# 交互模式（无 --frames/--seconds）：事件驱动循环 + Ctrl+Q 退出
"$BIN" "http://127.0.0.1:$PORT/index.html" > "$LOG3" 2>&1 &
IAPP_PID=$!
IWID=""
for _ in $(seq 1 80); do
  IWID="$(xdotool search --name "shell-launch" 2>/dev/null | head -1 || true)"
  [ -n "$IWID" ] && break
  sleep 0.1
done
xdotool windowfocus --sync "$IWID" 2>/dev/null || true
sleep 1.2
xdotool key ctrl+q
for _ in $(seq 1 50); do kill -0 "$IAPP_PID" 2>/dev/null || break; sleep 0.1; done
if kill -0 "$IAPP_PID" 2>/dev/null; then kill "$IAPP_PID" 2>/dev/null || true; fi
wait "$IAPP_PID" 2>/dev/null
INTERACTIVE_EXIT=$?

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
check_re() {
  if grep -qE "$1" "$LOG"; then
    echo "PASS(re): $1"
  else
    echo "FAIL(re): $1"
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
check3() {
  if grep -qF "$1" "$LOG3"; then
    echo "PASS(interactive): $1"
  else
    echo "FAIL(interactive): $1"
    FAIL=1
  fi
}
check3_re() {
  if grep -qE "$1" "$LOG3"; then
    echo "PASS(interactive,re): $1"
  else
    echo "FAIL(interactive,re): $1"
    FAIL=1
  fi
}

check "presenter ready size=800x600 canvas=800x600"
check_re '^\[shell-launch\] present frames=1 size=800x600 canvas=800x600 red=0 blue=0 bright=[1-9][0-9]* total=480000$'
check_re 'page title="Scroll:[1-9][0-9]*"'
check "mouse wheel dy=-76 mode=DeltaLine pane=1"
check "mouse button=Primary action=Down pane=1 x=80 y=55"
check "page title=\"Typed:abc\""
check "ime control pane=1 type=Text position=(20,40,246,34)"
check "ime cursor area x=20 y=40 w=246 h=34"
check "clipboard set text_len=15"
check "clipboard get text_len=15"
check "page title=\"Typed:abclect-me-text mo\""
check_re 'context menu open pane=1 items=7 labels=\["Cut", "Copy", "Paste", "Select All", "Back", "Forward", "Reload"\]'
check "context menu dismiss pane=1"
check "page title=\"Red Pane\""
check "address open"
check 'find query="needle-item" count=3 index=0'
check 'find query="needle-item" count=3 index=1'
check_re 'find query="needle-item" count=3 index=1 scrollY=[1-9][0-9]* rect=\([0-9]+,[0-9]+,[1-9][0-9]*,[1-9][0-9]*\)'
check "find cancel"
check_re 'presenter resized physical=1000x700 canvas=1000x700'
check "view resized pane=1 size=1000x700"
check_re 'present frames=[0-9]+ size=1000x700 canvas=1000x700 red=0 blue=[0-9]+ bright=[1-9][0-9]* total=700000'
check "palette open"
check "palette exec cmd:split-h"
check "view created pane=2"
check "key Ctrl+Shift+V -> SplitVertical ok=true"
check "view created pane=3"
check "key Alt+H -> FocusLeft ok=true"
check_re 'key Ctrl\+Shift\+W -> ClosePane ok=true panes=2'
check "navigate url=http://127.0.0.1:$PORT/blue.html"
check "navigate url=http://127.0.0.1:$PORT/red.html"
check_re 'composite views=2 panes=2 composited=2 pixels=700000 non_blank=[1-9][0-9]* red=[1-9][0-9]* blue=[1-9][0-9]*'
check_re 'present frames=[0-9]+ size=1000x700 canvas=1000x700 red=[1-9][0-9]* blue=[1-9][0-9]* bright=[1-9][0-9]* total=700000'
check "navigate url=http://127.0.0.1:$PORT/index.html"
check "history back can=true"
check "history forward can=true"
check_re 'reload pane=[0-9]+'
check "workspace saved"
check_re '^\[shell-launch\] frames=[0-9]+ fences_ok=[0-9]+ gl_fences_ok=[0-9]+ panes=2 views=2 focused=[0-9]+ active_surfaces=2 pixels=700000 non_blank=[1-9][0-9]* red=[0-9]+ blue=[0-9]+ complete=true .* find=needle-item=3 .* present=[1-9][0-9]* exit=0$'
check "fences_ok="

check3 "present frames=1 size=800x600 canvas=800x600"
check3 "key Ctrl+Q -> quit"
check3_re '^\[shell-launch\] frames=[1-9][0-9]* fences_ok=[0-9]+ gl_fences_ok=[0-9]+ panes=1 views=1 focused=1 .* complete=true title="Shell Launch Regression".* exit=0$'

check2 "workspace restored"
check2 "view created pane=2"
check2 "composite views=2 panes=2 composited=2"
check2 "present frames=1 size=800x600 canvas=800x600"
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
  check_re 'dock presenter ready size=[0-9]+x[0-9]+ canvas=360x120'
  check_re 'dock present size=[0-9]+x[0-9]+ canvas=360x120 highlight_pixels=[1-9][0-9]* total_pixels=[1-9][0-9]*'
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
if [ "$INTERACTIVE_EXIT" -ne 0 ]; then
  echo "FAIL: shell-launch interactive exit code $INTERACTIVE_EXIT"
  FAIL=1
fi

echo "log: $LOG"
echo "restore log: $LOG2"
echo "interactive log: $LOG3"
echo "LAUNCH_REGRESSION_EXIT=$FAIL"
exit "$FAIL"
