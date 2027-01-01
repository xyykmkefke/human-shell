#!/usr/bin/env bash
# shell-launch 回归（WSL2 Xvfb + xdotool）：
#   - 窗口上屏（widget surface + CPU 合成缓冲上传，`present frames=… red=… blue=…`）与自绘文字顶栏/查找高亮
#   - 鼠标滚轮/点击/键盘输入路由到真实 WebView（页面标题回显 `Scroll:…` / `Typed:abc`）
#   - 页内查找（3 处命中，DOM `<mark>` 高亮 + scrollIntoView，Enter 下一个命中）
#   - 命令面板 / 平铺键位 / 每窗格独立 WebView 多窗格合成（红/蓝两页分屏）/ 工作区持久化 / 可选 Handoff Dock 自绘。
#   - 窗口缩放 1000x700 重排重绘、历史后退/前进/重载、交互模式事件驱动循环 + Ctrl+Q 退出。
#   - embedder controls：<select> 下拉 / <input type=color> / <input type=file> / alert·confirm·prompt / img alt tooltip。
#   - 历史面板（Ctrl+H）/ 书签（Ctrl+D、Ctrl+B）/ 标签页（Ctrl+T、Ctrl+Tab、Ctrl+Shift+Tab、Ctrl+W）。
#   - 可选（SHELL_LAUNCH_BG_CLI 指向 bg-cli 时）：导航写入 Spool → bg-cli ingest → Ctrl+G 图谱搜索并打开命中。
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
<select id="sel2" style="position:fixed;top:230px;left:20px;font-size:16px;width:160px" onchange="document.title='Select:'+this.value">
  <option value="alpha">Alpha</option>
  <option value="beta">Beta</option>
  <option value="gamma" disabled>Gamma</option>
</select>
<input id="color" type="color" value="#ff0000" style="position:fixed;top:270px;left:20px;width:48px;height:24px" onchange="document.title='Color:'+this.value">
<input id="file" type="file" style="position:fixed;top:300px;left:20px;font-size:14px" onchange="document.title='File:'+(this.files[0]?this.files[0].name:'none')">
<button id="alert" style="position:fixed;top:340px;left:20px;width:70px;height:26px" onclick="alert('hi');document.title='AlertDone'">alert</button>
<button id="confirm" style="position:fixed;top:340px;left:100px;width:70px;height:26px" onclick="document.title='Confirm:'+confirm('ok?')">confirm</button>
<button id="prompt" style="position:fixed;top:340px;left:180px;width:70px;height:26px" onclick="document.title='Prompt:'+prompt('nm?','d')">prompt</button>
<img id="tip" alt="tip-text" width="60" height="26" style="position:fixed;top:340px;left:270px;background:#4488cc" src="data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7">
<button id="probe" style="position:fixed;top:380px;left:20px;width:110px;height:24px" onclick="document.title='Probe:'+document.getElementById('color').value">probe</button>
<a id="dl" download="report.txt" href="download.txt" style="position:fixed;top:420px;left:20px;font-size:20px;padding:4px;background:#eef;z-index:10">dl</a>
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

printf 'download-payload' > "$PAGE_DIR/download.txt"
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

echo "upload-payload" > /tmp/shell-launch-regression-upload.txt
rm -f "$WS" "$WS.history.json" "$WS.bookmarks.json" "$WS.tabs.json" /tmp/report.txt "$LOG" "$LOG2" "$LOG3"
ARGS=("http://127.0.0.1:$PORT/index.html" --frames 30 --seconds 112 --workspace "$WS")
if [ -n "${SHELL_LAUNCH_MCP:-}" ]; then
  ARGS+=(--mcp "$SHELL_LAUNCH_MCP" --bridge "${SHELL_LAUNCH_BRIDGE:-/root/g3/bin/servo-bridge}" --spool "${SHELL_LAUNCH_SPOOL:-/tmp/shell-launch-spool}")
fi
GSPOOL="${SHELL_LAUNCH_GRAPH_SPOOL:-/tmp/shell-launch-graph-spool}"
GDATA="${SHELL_LAUNCH_GRAPH_ROOT:-/tmp/shell-launch-graph-data}"
if [ -n "${SHELL_LAUNCH_BG_CLI:-}" ]; then
  rm -rf "$GSPOOL" "$GDATA"
  ARGS+=(--graph-spool "$GSPOOL" --graph-root "$GDATA" --bg-cli "$SHELL_LAUNCH_BG_CLI")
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
xdotool key shift+Return
sleep 0.7
xdotool key Escape
sleep 0.2

# 大小写不敏感查找：大写查询仍命中 3 处；随后换回小写查询恢复 find_last
xdotool key ctrl+f
sleep 0.2
xdotool type --delay 30 "NEEDLE-ITEM"
sleep 0.2
xdotool key Return
sleep 0.7
xdotool key Return
sleep 0.8
xdotool key Escape
sleep 0.2
xdotool key ctrl+f
sleep 0.2
xdotool type --delay 30 "needle-item"
sleep 0.2
xdotool key Return
sleep 0.7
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

# 页面缩放（Ctrl+= 放大 / Ctrl+- 缩小 / Ctrl+0 复位）
xdotool key ctrl+equal
sleep 0.3
xdotool key ctrl+minus
sleep 0.3
xdotool key ctrl+minus
sleep 0.3
xdotool key ctrl+0
sleep 0.3

# 另存页面（Ctrl+S → HTML 写到 workspace 所在目录）
xdotool key ctrl+s
sleep 0.6

# 下载（<a download> → 注入钩子 fetch → 落盘到 workspace 目录）
xdotool mousemove --window "$WID" 34 432
sleep 0.1
xdotool click 1
sleep 0.9

# 地址栏自动补全（历史命中：键入 red → Down 选中 → Enter 打开；再回 index）
xdotool key ctrl+l
sleep 0.2
xdotool type --delay 20 "red"
sleep 0.3
xdotool key Down
sleep 0.2
xdotool key Return
sleep 1.2
xdotool key ctrl+l
sleep 0.2
xdotool type --delay 20 "127.0.0.1:$PORT/index.html"
sleep 0.2
xdotool key Return
sleep 1.2

# embedder controls：<select> 下拉（Down → Enter 选 Beta）
xdotool mousemove --window "$WID" 50 245
sleep 0.1
xdotool click 1
sleep 0.6
xdotool key Down
sleep 0.2
xdotool key Return
sleep 0.6

# <input type=color>：右移选 #00ff00 → Enter
xdotool mousemove --window "$WID" 44 282
sleep 0.1
xdotool click 1
sleep 0.6
xdotool key Right
sleep 0.2
xdotool key Return
sleep 0.6

# 点击 probe 按钮读取 color input 当前值（Servo 颜色选择响应不派发 change 事件）
xdotool mousemove --window "$WID" 70 392
sleep 0.1
xdotool click 1
sleep 0.6

# <input type=file>：输入路径 → Enter
xdotool mousemove --window "$WID" 60 312
sleep 0.1
xdotool click 1
sleep 0.6
xdotool type --delay 20 "/tmp/shell-launch-regression-upload.txt"
sleep 0.3
xdotool key Return
sleep 0.8

# alert / confirm（Esc 取消 → Enter 确认）/ prompt（键入 z）
xdotool mousemove --window "$WID" 55 353
sleep 0.1
xdotool click 1
sleep 0.6
xdotool key Return
sleep 0.6
xdotool mousemove --window "$WID" 135 353
sleep 0.1
xdotool click 1
sleep 0.6
xdotool key Escape
sleep 0.6
xdotool mousemove --window "$WID" 135 353
sleep 0.1
xdotool click 1
sleep 0.6
xdotool key Return
sleep 0.6
xdotool mousemove --window "$WID" 215 353
sleep 0.1
xdotool click 1
sleep 0.6
xdotool type --delay 30 "z"
sleep 0.2
xdotool key Return
sleep 0.6

# tooltip（img alt 悬停显示 → 移开隐藏）
xdotool mousemove --window "$WID" 300 353
sleep 1.5
xdotool mousemove --window "$WID" 500 420
sleep 0.6

# 重新载入首页恢复标题 → 书签 Ctrl+D 添加 index
xdotool key ctrl+r
sleep 1.0
xdotool key ctrl+d
sleep 0.4

# 导航到 red 并添加书签 → Ctrl+B 书签面板 → Enter 打开 index
xdotool key ctrl+l
sleep 0.2
xdotool type --delay 20 "127.0.0.1:$PORT/red.html"
sleep 0.2
xdotool key Return
sleep 1.4
xdotool key ctrl+d
sleep 0.4
xdotool key ctrl+b
sleep 0.5
xdotool key Return
sleep 1.5

# 历史面板 Ctrl+H → Down → Enter（red）
xdotool key ctrl+h
sleep 0.5
xdotool key Down
sleep 0.2
xdotool key Return
sleep 1.5

# 标签页：Ctrl+T 新标签 → 导航 blue → Ctrl+Tab 切回 → Ctrl+Shift+Tab → Ctrl+W 关闭
xdotool key ctrl+t
sleep 1.0
xdotool key ctrl+l
sleep 0.2
xdotool type --delay 20 "127.0.0.1:$PORT/blue.html"
sleep 0.2
xdotool key Return
sleep 1.5
xdotool key ctrl+Tab
sleep 1.5
xdotool key ctrl+shift+Tab
sleep 1.5
xdotool key ctrl+w
sleep 1.5

# 重开刚关闭的标签（Ctrl+Shift+T → Blue Pane）后再关闭
xdotool key ctrl+shift+t
sleep 1.3
xdotool key ctrl+w
sleep 1.3

# 书签改名（Ctrl+B → F2 → 键入 x → Enter）与删除（Delete）→ Esc
xdotool key ctrl+b
sleep 0.5
xdotool key F2
sleep 0.2
xdotool type --delay 30 "x"
sleep 0.2
xdotool key Return
sleep 0.3
xdotool key Delete
sleep 0.3
xdotool key Escape
sleep 0.3

# 历史删除（Ctrl+H → Down → Delete）→ Esc
xdotool key ctrl+h
sleep 0.5
xdotool key Down
sleep 0.2
xdotool key Delete
sleep 0.3
xdotool key Escape
sleep 0.3

if [ -n "${SHELL_LAUNCH_BG_CLI:-}" ]; then
  # 图谱搜索：Ctrl+G → 键入 needle → Enter 搜索 → Enter 打开命中（index.html）
  xdotool key ctrl+g
  sleep 0.5
  xdotool type --delay 30 "needle"
  sleep 0.3
  xdotool key Return
  sleep 1.0
  xdotool key Return
  sleep 1.6
fi

# 末尾放大当前窗格（Ctrl+= → 1.10）：退出时随工作区持久化，重启后断言缩放恢复
xdotool key ctrl+equal
sleep 0.3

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
check "zoom factor=1.10 pane=1"
check "zoom factor=0.91 pane=1"
check_re 'zoom factor=1\.00 pane=1'
check_re 'page saved path=.* bytes=[1-9][0-9]*'
SAVED_PAGE="$(grep -o 'page saved path=[^ ]*' "$LOG" | head -1 | cut -d= -f2)"
if [ -n "$SAVED_PAGE" ] && [ -f "$SAVED_PAGE" ] && grep -qF "href=\"http://127.0.0.1:$PORT/red.html\"" "$SAVED_PAGE" && grep -qF 'src="data:image/gif' "$SAVED_PAGE" && ! grep -qF 'href="red.html"' "$SAVED_PAGE"; then
  echo "PASS: saved page absolute urls"
else
  echo "FAIL: saved page absolute urls (path='$SAVED_PAGE')"
  FAIL=1
fi
check_re 'download saved path=.* bytes=16 name="report\.txt" mime="text/plain" pane=1'
DL_PATH="$(grep -o 'download saved path=[^ ]*' "$LOG" | head -1 | cut -d= -f2)"
if [ -n "$DL_PATH" ] && [ -f "$DL_PATH" ] && [ "$(cat "$DL_PATH")" = "download-payload" ]; then
  echo "PASS: downloaded file content"
else
  echo "FAIL: downloaded file content (path='$DL_PATH')"
  FAIL=1
fi
check_re 'address select url=http://127\.0\.0\.1:[0-9]+/red\.html source=history index=0'
check 'find query="needle-item" count=3 index=0'
check 'find query="needle-item" count=3 index=1'
check_re 'find query="needle-item" count=3 index=1 scrollY=[1-9][0-9]* rect=\([0-9]+,[0-9]+,[1-9][0-9]*,[1-9][0-9]*\) dir=next'
check_re 'find query="needle-item" count=3 index=0 scrollY=0 rect=\([0-9]+,[0-9]+,[1-9][0-9]*,[1-9][0-9]*\) dir=prev'
check 'find query="NEEDLE-ITEM" count=3 index=0'
check_re 'find query="NEEDLE-ITEM" count=3 index=1 scrollY=[1-9][0-9]* rect=\([0-9]+,[0-9]+,[1-9][0-9]*,[1-9][0-9]*\) dir=next'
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
check_re 'select open pane=1 options=3 selected=0 multiple=false labels=\["Alpha", "Beta", "Gamma"\]'
check 'select submit pane=1 ids=[1] index=1 label="Beta"'
check 'page title="Select:beta"'
check 'color picker open pane=1 value=#ff0000'
check 'color picker submit pane=1 value=#00ff00 rgb=(0,255,0)'
check 'page title="Probe:#00ff00"'
check 'file picker open pane=1 multiple=false directory=false filters=[]'
check 'file picker submit pane=1 multiple=false directory=false paths=["/tmp/shell-launch-regression-upload.txt"]'
check 'page title="File:shell-launch-regression-upload.txt"'
check 'dialog open pane=1 kind=Alert message="hi"'
check 'dialog confirm pane=1 kind=Alert value=""'
check 'page title="AlertDone"'
check 'dialog dismiss pane=1 kind=Confirm'
check 'page title="Confirm:false"'
check 'dialog confirm pane=1 kind=Confirm value=""'
check 'page title="Confirm:true"'
check 'dialog open pane=1 kind=Prompt message="nm?" input="d"'
check 'dialog confirm pane=1 kind=Prompt value="dz"'
check 'page title="Prompt:dz"'
check 'tooltip show pane=1 text="tip-text"'
check 'tooltip hide pane=1'
check 'tab init index=1/1 panes=1 focused=1'
check "bookmark add url=http://127.0.0.1:$PORT/index.html title=\"Shell Launch Regression\" count=1"
check "bookmark add url=http://127.0.0.1:$PORT/red.html title=\"Red Pane\" count=2"
check 'bookmarks open entries=2'
check_re 'bookmark rename open url=http://127\.0\.0\.1:[0-9]+/index\.html title="Shell Launch Regression"'
check_re 'bookmark rename url=http://127\.0\.0\.1:[0-9]+/index\.html title="Shell Launch Regressionx"'
check_re 'bookmark remove url=http://127\.0\.0\.1:[0-9]+/index\.html count=1'
check_re 'history remove url=http://127\.0\.0\.1:[0-9]+/(index|red|blue)\.html count=[0-9]+'
check 'tabs saved path='
check "bookmark select url=http://127.0.0.1:$PORT/index.html"
check 'history open entries='
check "history select url=http://127.0.0.1:$PORT/red.html"
check_re 'tab new index=2/2 title="New Tab" focused=1 urls=\["about:blank", "about:blank"\]'
check 'tab title index=2/2 title="Blue Pane"'
check_re 'tab switch index=1/2 title="Red Pane" focused=1 urls=\["http://127.0.0.1:[0-9]+/red.html", "http://127.0.0.1:[0-9]+/blue.html"\]'
check_re 'tab switch index=2/2 title="Blue Pane" focused=1 urls=\["http://127.0.0.1:[0-9]+/blue.html", "about:blank"\]'
check 'tab closed title="Blue Pane" remaining=1'
check_re 'tab reopen index=2/2 title="Blue Pane"'
check 'tab reopen count=2'
check_re 'tab closed title="Blue Pane" remaining=1'
check_re 'tab close index=1/1 title="Red Pane" focused=1'
check 'history saved path='
check 'bookmarks saved path='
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
check2 "zoom restored factor=1.10 pane=1"
check2 "tabs restored path="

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

if grep -qF '"zoom":1.1' "$WS"; then
  echo "PASS: workspace zoom persisted"
else
  echo "FAIL: workspace zoom persisted ($(grep -o '"zoom":[0-9.]*' "$WS" | tr '
' ' '))"
  FAIL=1
fi

if [ -n "${SHELL_LAUNCH_BG_CLI:-}" ]; then
  check_re 'graph spool ready dir=.* stream=shell-launch epoch=1 next_seq=1'
  check_re 'graph spool visit stream=shell-launch epoch=1 seq=[0-9]+ node=n-0001-[0-9]+ url=http://127.0.0.1:[0-9]+/index.html title="Shell Launch Regression" text_len=[1-9][0-9]* parent=none edge=LINK_CLICK'
  check_re 'graph ingest status=Some\(0\) output="ingest: events=[1-9][0-9]* visits=[1-9][0-9]*.*crc_fail=0 bad_lines=0 unknown_kind=0'
  check_re 'graph search query="needle" hits=[1-9][0-9]*'
  check_re 'graph hit index=0 node=n-0001-[0-9]+ title="Shell Launch Regression" url=http://127.0.0.1:[0-9]+/index.html'
  check "graph select url=http://127.0.0.1:$PORT/index.html"
  check 'edge=REOPEN_FROM_GRAPH'
  STATS="$("$SHELL_LAUNCH_BG_CLI" --root "$GDATA" stats 2>&1 || true)"
  if printf '%s' "$STATS" | grep -qE 'nodes=[1-9][0-9]* edges=[1-9][0-9]*'; then
    echo "PASS: graph stats ($STATS)"
  else
    echo "FAIL: graph stats ($STATS)"
    FAIL=1
  fi
  GSEARCH="$("$SHELL_LAUNCH_BG_CLI" --root "$GDATA" search --json needle 2>&1 || true)"
  if printf '%s' "$GSEARCH" | grep -qF '"title":"Shell Launch Regression"'; then
    echo "PASS: graph search json"
  else
    echo "FAIL: graph search json ($GSEARCH)"
    FAIL=1
  fi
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
