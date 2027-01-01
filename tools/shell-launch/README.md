# shell-launch —— 个人人机共驾浏览器的日常入口

`tools/shell-launch` 是 human-shell 的日常入口可执行文件：一个真实原生窗口（winit）内嵌进程内 Servo（v0.9.0，经 `servo-core` fork 补丁链构建），多窗格平铺、自绘文字 UI、GPU 合成上屏、IME/剪贴板/右键菜单、embedder controls 自绘叠加层、历史/书签/标签页，并可把每次访问写入 `browse-graph` 的 Spool 做本地知识图谱检索。

设计稿与逐轮实跑记录见 [`docs/DAILY_DRIVER.md`](../../docs/DAILY_DRIVER.md)（§4.1–§4.9）。

## 用法

```text
shell-launch [url] [OPTIONS]

位置参数：
  url                     启动时打开的地址（缺省 about:blank）

选项：
  --frames N              渲染 N 帧后退出（测试模式，Poll 循环）
  --seconds S             运行 S 秒后退出（测试模式，Poll 循环）
  --title TEXT            初始窗口标题
  --workspace PATH        平铺工作区 JSON（默认 <cwd>/workspace.json）
  --bookmarks PATH        书签 JSON（默认 <workspace>.bookmarks.json）
  --history PATH          历史 JSON（默认 <workspace>.history.json）
  --mcp PATH              启用 browserd-mcp 接管（Handoff Dock 闭环）
  --bridge PATH           servo-bridge 可执行文件（配合 --mcp）
  --spool DIR             browserd-mcp 的会话 Spool 目录（配合 --mcp）
  --auto-release-ms N     Handoff Dock 自动释放倒计时（毫秒）
  --graph-spool DIR       browse-graph Spool 目录（写入访问事件）
  --graph-stream ID       Spool stream id（默认 shell-launch）
  --graph-root DIR        browse-graph 数据根目录（bg-cli --root）
  --bg-cli PATH           bg-cli 可执行文件（ingest / search）
  --help                  打印帮助
```

交互模式（未传 `--frames`/`--seconds`）为事件驱动循环（`ControlFlow::Wait` + winit waker），空闲时几乎不占 CPU；`Ctrl+Q` 退出并保存工作区/历史/书签，若配置了图谱则同时 ingest。

## 快捷键

| 键 | 作用 |
| --- | --- |
| `Ctrl+L` | 地址栏（无 scheme 的 localhost/127.0.0.1 补 `http://`，其余补 `https://`；`about:`/`data:`/`file:` 原样保留）；输入时按 `↑`/`↓` 在建议中循环选择（`about:`/`file:`/`data:` 查询置顶一条 `[typed] 直接打开`），Enter 打开选中项（未选中时按原样提交 URL） |
| `Ctrl+F` | 页内查找（大小写不敏感的子串匹配；DOM `<mark>` 高亮 + `scrollIntoView`，Enter 下一个命中 / `Shift+Enter` 上一个命中，日志 `find query=… count=… index=… scrollY=… rect=(…) dir=next\|prev\|first`） |
| `Ctrl+Shift+P` | 命令面板（21 命令：平铺/查找/历史/书签/标签页/图谱/缩放/退出/页面缩放/另存页面等） |
| `Ctrl+H` | 历史面板（倒序、最多 8 条、大小写不敏感匹配 url/title；`Delete` 删除选中项并立即写盘，`history remove url=… count=…`） |
| `Ctrl+B` | 书签面板（Enter 打开，Esc 取消；`Delete` 删除选中项，`F2` 改名后 Enter 提交 / Esc 取消，均立即写盘） |
| `Ctrl+D` | 切换当前页书签 |
| `Ctrl+T` | 新标签页（新建一组窗格 URL 快照） |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | 下一个 / 上一个标签页 |
| `Ctrl+W` | 关闭当前标签页（仅剩一个时忽略；关掉的标签进 `closed_tabs` 栈，最多 16 个） |
| `Ctrl+Shift+T` | 重开最近关闭的标签页（`tab reopen index=…/… title=…`、`tab reopen count=N`，栈空记 `tab reopen ignored none`） |
| `Ctrl+G` | browse-graph 图谱搜索面板（Enter 搜索 → Enter 打开命中） |
| `Alt+Left` / `Alt+Right` / `Ctrl+R` | 后退 / 前进 / 重载 |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | 当前焦点窗格页面缩放（×1.1 / ÷1.1 / 复位 1.0，范围 0.5–2.5）；随工作区持久化，重启恢复 |
| `Ctrl+S` | 另存当前页 HTML 到工作区所在目录（`page-<ms>.html`）；子资源 URL 改写为绝对地址 |
| 点击 `<a download>` | 下载到工作区所在目录（`download saved path=… bytes=… name="…" mime="…" pane=…`），不导航离开当前页 |
| `Ctrl+Shift+H/V/W`、`Alt+H/J/K/L`、`Ctrl+Shift+=/-` | 平铺分割 / 关闭 / 焦点 / 缩放比例 |
| `Ctrl+C/V/X/A` | 页面与自绘输入框的剪贴板操作 |
| `Ctrl+Q` | 退出（保存状态） |

文本输入模式下全局 chord 仍生效；`Esc` 关闭面板/菜单/overlay 并回到 Normal。

## 地址栏自动补全 / 页面缩放 / 另存页面

- **地址栏自动补全**：`Ctrl+L` 打开地址栏后，输入前缀会从书签（倒序优先）+ 历史（倒序）里匹配 URL/标题，按 URL 去重、跳过 `about:blank`、最多 8 条；`about:` / `file:` / `data:` 开头的查询另外置顶一条 `source=typed` 的「直接打开」建议（`normalize_url` 对 `about:`/`data:`/`file:` 原样保留，`file:/C:/…` 规范成 `file:///C:/…`），`↑`/`↓` 循环选择（选中行高亮，顶栏显示 `ADDR: <query>  (Enter open  Up/Down pick  Esc cancel)`），Enter 打开选中建议（日志 `address select url=… source=history|bookmark|typed index=…`）。没有按 `↑`/`↓` 时 Enter 仍按原样提交（`address submit raw="…"`），行为与旧版一致。
- **页面缩放**：`Ctrl+=` / `Ctrl+-` / `Ctrl+0` 调原生 `WebView::set_page_zoom`，只作用于焦点窗格，步进 ×1.1，clamp 0.5–2.5，日志 `zoom factor=1.10 pane=1`。缩放值写入 `PaneSession.zoom` 并随 `save_workspace` 持久化到工作区 JSON（`"zoom":1.1`；旧版无该字段的工作区按 1.0 恢复，越界值 clamp 0.5–2.5）；重启恢复时 `create_view` 对非 1.0 的窗格调用 `set_page_zoom` 并记 `zoom restored factor=1.10 pane=1`。命令面板 `cmd:zoom-in` / `cmd:zoom-out` / `cmd:zoom-reset` 等价。
- **另存页面**：`Ctrl+S`（或 `cmd:save-page`）对焦点窗格执行 `SAVE_PAGE_JS`：克隆 `document.documentElement`，把 `a/area/link[href]`、`img/script/iframe/frame/embed/source/track/video/audio[src]`、`video[poster]`、`form[action]`、`input/button[formaction]`、`object[data]`、`use[href]` 与 `[srcset]` 的相对 URL 按 `document.baseURI || location.href` 解析为绝对地址（`data:`/`blob:`/`javascript:`/`about:`/`mailto:`/`tel:`/`#` 原样保留），返回 `<!DOCTYPE html>` 换行 + `outerHTML`；写到 `--workspace` 所在目录（未传时写到当前目录）的 `page-<毫秒时间戳>.html`，日志 `page saved path=… bytes=…`；页面为空时 `page save skipped empty`，写盘失败 `page save failed …`。只保存 HTML 文本（不抓子资源内容/iframe 内部 DOM，但外链地址已是可直接解析的绝对 URL）。
- **下载（`<a download>` / `<area download>`）**：Servo 0.9.0 没有下载管线，`shell-launch` 用 `UserContentManager` 给每个 `WebView` 注入 `DOWNLOAD_HOOK_JS`：捕获阶段拦截 `a[download],area[download]` 点击并 `preventDefault()`，页面内 `fetch(href, {credentials:'include'})` 取字节（`data:`/`blob:`/同源/带 CORS 的跨源可用，上限 16 MiB），把 `{name, mime, url, b64}` 通过 `window.alert("\\u0001SLDL:" + JSON)` 回传 embedder（`LaunchDelegate` 识别哨兵后不入对话框队列，而是放进 `PaneControls.downloads`，`poll_controls` 落盘后 `dismiss()`）。落盘目录同另存页面（`--workspace` 所在目录或当前目录），文件名取 `download` 属性（清洗 `/\\:*?"<>|` 与控制字符、截断 120 字符），缺省取 URL 末段，空则 `download.bin`，已存在则加 `<ms>-` 前缀；日志 `download saved path=… bytes=… name="…" mime="…" pane=…`。页面 `fetch` 失败（如无 CORS 的跨源）时回退到 embedder 侧纯 `http://` GET（`http_get`，HTTP/1.0 + `Connection: close`），`https://` 跨源失败记 `download failed pane=… url=… reason=…`。**`Content-Disposition: attachment` 响应不支持**（引擎无下载管线，会把响应当普通文档渲染）。

## embedder controls（自绘叠加层）

`LaunchDelegate::show_embedder_control` 处理 Servo 的全部 7 种 `EmbedderControl` 变体，状态机复用 `crates/shell-widgets`（`SelectPopup` / `ColorPicker` / `SimpleDialog` / `FilePicker` / `Tooltip`），由 `App::overlay` 在画布叠加层自绘并拦截键鼠：

| 控件 | 键鼠 | 提交语义 | 日志 |
| --- | --- | --- | --- |
| `<select>`（单选/多选） | ↑↓ 移动，Space 多选切换，Enter 提交，Esc 取消 | `select(option.id)` + `submit()`（id 为扁平化索引，与 Servo `list_of_options().enumerate()` 一致） | `select open pane=… options=N …` / `select submit pane=… ids=[…] index=… label="…"` |
| `<input type=color>` | 方向键在 16 色调色板移动，Enter 提交，Esc 取消 | `select(Some("#rrggbb"))` + `submit()`；取消 `select(None)` + `submit()` | `color picker control pane=… color=#rrggbb` / `color picker submit pane=… value=#rrggbb rgb=(r,g,b)` |
| `<input type=file>` | 输入路径（`;` 分隔多个），Enter 提交，Esc 取消 | `select(&paths)` + `submit()` | `file picker control pane=… multiple=… directory=… filters=[…]` / `file picker submit pane=… paths=[…]` |
| `alert()` / `confirm()` / `prompt()` | Enter / Esc，prompt 可先输入文本 | `confirm()` / `dismiss()`；prompt 先 `set_current_value` 再 `confirm()` | `dialog control pane=… kind=Alert\|Confirm\|Prompt message="…"` / `dialog confirm pane=… kind=Prompt value="…"` |
| tooltip（`<img alt>` 悬停） | 鼠标移出自动隐藏 | — | `tooltip control pane=… text="…"` / `tooltip show …` / `tooltip hide …` |

说明：

- Servo `EmbedderControl::Tooltip` 只由 `<img alt>` 悬停触发（`title` 属性不触发）。
- Servo 的 `<input type=color>` 选择响应只 `set_value`、不派发 `change` 事件，页面需读 `input.value`（回归脚本用 probe 按钮验证）。
- Servo v0.9.0 的 `<select>` 有个 fork 修掉的 bug：`HTMLSelectElement::handle_event` 写成 `!= "blur"`，导致 `show_menu` 后紧跟的 focus 事件立刻把下拉控件隐藏；补丁见 `servo-core/fork/0006-gate3-select-hide-control-on-blur.patch`（上游 main 已改为 `== "blur"`）。

## 历史 / 书签 / 标签页

- 文件位置：`--history` / `--bookmarks` 显式指定，或由 `--workspace` 派生 `<workspace>.history.json` / `<workspace>.bookmarks.json` / `<workspace>.tabs.json`。
- 历史：`record_visit` 每帧按当前 URL 去重记录，标题异步回填（`history title url=… title="…"`）；`pending_nav`（900ms）守卫避免导航/切标签瞬间的旧 URL/旧标题污染历史与标签标题。`Ctrl+H` 面板里 `Delete` 删除选中项（`history remove url=… count=…`）并立即写盘。
- 书签：`Ctrl+D` 切换，`Ctrl+B` 面板选择；面板里 `Delete` 删除（`bookmark remove url=… count=…`）、`F2` 改名（`bookmark rename open url=… title="…"` → 输入缓冲 → Enter `bookmark rename url=… title="…"` / Esc `bookmark rename cancel`），两者都立即写盘。
- 标签页：`TabState { title, urls: Vec<(PaneId, String)>, focused }`，新建标签保留当前页为初始 URL；切换时 `load_tab` 重载各窗格并更新 `current_url`/`pane.url`。退出时 `save_tabs()` 把 `{version:1, active, tabs:[{title, focused, urls:[{pane, url}]}]}` 写到 `<workspace>.tabs.json`（`tabs saved path=… tabs=N active=K`）；下次带同一 `--workspace` 启动时 `load_tabs()` 读回（`tabs loaded …`），`init_servo` 用恢复的标签列表替代初始单标签（`tabs restored path=… tabs=N active=K`），活动标签的 `urls`/`focused` 按当前窗格覆盖，其余标签保留原快照（切回去时 `load_tab` 重载）。
- 退出时保存并打印 `history saved path=… count=N` / `bookmarks saved path=… count=N` / `tabs saved path=… tabs=N active=K`。

## browse-graph 联动

配置 `--graph-spool DIR --graph-root DIR --bg-cli PATH` 后：

1. **写入 Spool**（`SpoolWriter`）：每次新增访问（`record_visit`）在页面 `complete` 且标题非空后，`eval_js` 取 `document.body.innerText.slice(0, 4000)`，写一行 Envelope `{stream_id, producer_epoch, event_seq, kind:"visit", crc32, body}`；`body` 含 `node_id`（`n-{epoch:04}-{seq:06}`）、`url`、`title`、`text`、`semantic_hash`（`sha256:` + 文本 sha256）、`actor:"human"`、`lease_epoch:1`，以及 `parent` / `edge_type`（`LINK_CLICK` 默认；从历史/书签/图谱命中打开时为 `REOPEN_FROM_GRAPH`）。CRC32 覆盖**按键排序的规范 JSON**（依赖树启用 `serde_json/preserve_order`，故显式递归排序），与 browse-graph 的 `canonical_body_bytes` 一致。日志：`graph spool ready dir=… stream=… epoch=1 next_seq=1`、`graph spool visit stream=… epoch=… seq=… node=… url=… title="…" text_len=… parent=… edge=…`。
2. **Ingest**：`run_graph_ingest()` 调 `bg-cli --root DIR ingest <spool>`（`Ctrl+G` 打开面板前与退出时各一次），日志 `graph ingest status=Some(0) output="ingest: events=… visits=… … crc_fail=0 … → ledger_seq=…"`。
3. **搜索**：`Ctrl+G` 打开 `InputMode::Graph` 面板；键入查询回车执行 `bg-cli --root DIR search --json --limit 8 <q>`，解析 JSON 数组为命中列表（日志 `graph search query="…" hits=N`、`graph hit index=… node=… title="…" url=… snippet="…"`）；↑↓ 选择、再回车打开命中（`graph select url=…`，导航并打 `REOPEN_FROM_GRAPH` 边）。

未配置时相关功能静默跳过（`graph ingest skipped no bg-cli/graph-root/graph-spool`），不影响其余功能。

## 构建

### Linux（WSL2 / Ubuntu 24.04）

依赖 servo fork 补丁源（`servo-core` 的 v0.9.0 + 补丁链，含 `0006` select 修复与 `0007` 管线退出后 GC 回收）：

```bash
# 1) servo fork 源（也可用 servo-core/fork/build-servoshell-linux.sh 的 clone 逻辑）
git clone --depth 1 --branch v0.9.0 https://github.com/servo/servo.git /root/g0c/servo
# … 按 servo-core/fork/README.md 顺序应用 0001–0007 / gate 补丁 …

# 2) 构建（离线增量）
export CARGO_PROFILE_DEV_DEBUG=0
export CARGO_TARGET_DIR=/root/g0c/target-linux
cargo build --offline -j 3 \
  --config 'patch.crates-io.servo.path="/root/g0c/servo/components/servo"'
```

`cargo build` 产物在 `$CARGO_TARGET_DIR/debug/shell-launch`。系统依赖（Ubuntu 24.04）：`build-essential clang cmake g++ gperf llvm-dev m4 xorg-dev libx11-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-x11-0 libxkbcommon0 libgl1-mesa-dri libegl1-mesa-dev libgles2-mesa-dev libdbus-1-dev libfreetype6-dev libharfbuzz-dev libglib2.0-dev libudev-dev libunwind-dev liblzma-dev libvulkan1` 及 gstreamer 开发包（完整列表见 `.github/workflows/release.yml` 的 `build-linux-shell-launch` job）。

### Windows（x86_64-pc-windows-msvc）

仓库内脚本 [`build-windows.ps1`](build-windows.ps1)（即本地使用的 `build-shell-launch-win.ps1` 的入库版本）：

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tools\shell-launch\build-windows.ps1 `
  -ForkPath D:\capy-build\g0-fork\servo `
  -MozjsArchive D:\capy-build\mozjs-archive\libmozjs-x86_64-pc-windows-msvc.tar.gz `
  -TargetDir D:\capy-build\servo-target
```

要点：

- 需要 VS 2022 BuildTools（`vcvars64.bat` 注入环境）、`MOZJS_ARCHIVE` 预编译 Spidermonkey（`mozjs_sys` 内置 curl 在受限 DNS 下会回退源码构建并因 target 目录名不是 `target` 而 panic）。
- fork 源在 Windows 需按 `servo-core/fork/README.md` 的「Windows 侧重建记录」应用补丁（`g3b` 两处 `webview.rs` 手动合并）。
- 产物：`<TargetDir>\debug\shell-launch.exe`（单文件，依赖系统 DLL + VC++ 运行库）。
- 源码副本目录避开中文路径（脚本在仓库副本或 `D:\capy-build\hs-win` 上构建均可）。

### 发布

`release.yml` 在 tag `v*` 时构建并上传：

- `human-shell-x86_64-pc-windows-msvc.zip`（`winit-smoke.exe`）
- `human-shell-x86_64-unknown-linux-gnu.tar.gz`（Linux `shell-launch`，基于 servo-core fork 补丁链）
- `SHA256SUMS.txt`（`sha256sum` 全部资产）

Windows 的 `shell-launch.exe` 因需本地 fork 构建环境（fork + 预编译 mozjs `MOZJS_ARCHIVE`，`release.yml` 不构建它），体积约 180MB，由本机构建后用 [`upload-release-exe.sh`](upload-release-exe.sh) 补传到 Release（替换同名资产并打印 asset id / digest）：

```bash
tools/shell-launch/upload-release-exe.sh v1.3.7 D:/capy-build/servo-target/debug/shell-launch.exe
# 受限网络可加 API_IP=140.82.112.6 UPLOAD_IP=20.205.243.161；token 缺省取 `gh auth token`
```

## 测试

```bash
# 单元测试（7 个：select 扁平化/颜色十六进制、历史与书签过滤、地址栏建议优先级与去重、地址栏 about:/file: typed 建议、URL 规范化（含 about:/file:）、IME 状态机、Spool Envelope+CRC+规范 JSON）
cargo test --offline --bin shell-launch

# WSL2 Xvfb 回归（约 120s；需要 xvfb、xdotool、xdpyinfo、curl、python3；主运行 --seconds 104）
SHELL_LAUNCH_BIN=/root/g0c/target-linux/debug/shell-launch ./regression.sh
# 追加 MCP Handoff Dock 断言
SHELL_LAUNCH_BIN=… SHELL_LAUNCH_MCP=/root/g3/bin/browserd-mcp SHELL_LAUNCH_BRIDGE=/root/g3/bin/servo-bridge ./regression.sh
# 追加 browse-graph 联动断言（SHELL_LAUNCH_BG_CLI 指向 bg-cli 时自动启用）
SHELL_LAUNCH_BIN=… SHELL_LAUNCH_BG_CLI=/root/g3/bin/bg-cli ./regression.sh

# Windows 原生输入自动化（拖选/剪贴板/右键菜单/IME/地址栏/历史/Ctrl+Q 及本轮新功能）
powershell -NoProfile -ExecutionPolicy Bypass -File tools\shell-launch\win-input-test.ps1 -Exe D:\capy-build\servo-target\debug\shell-launch.exe

`win-input-test.ps1` 的确定性加固：窗口置顶并固定几何（物理像素 800×600 @ 40,40）；每个输入步骤前 `EnsureFocus` 校验 `GetForegroundWindow()` 是否就是被测窗口（不是就 `FocusWindow` 拉回前台，5 次仍失败则 `ABORT` 退出码 2，绝不把按键/鼠标事件发给别的窗口）；地址栏键入前切 en-US 键盘布局（`LoadKeyboardLayout('00000409')` + `WM_INPUTLANGCHANGEREQUEST`）并 `ImmAssociateContext($h, 0)` 解除中文 IME 关联；结束时对日志断言关键步骤（`ime control`/`clipboard`/`context menu open`/`address submit`/`select submit`/`color picker submit`/`file picker submit`/`dialog open`/`tooltip show`/`bookmarks open`/`history open`/`tab new`/`tab switch`/`tab closed` 等），缺失返回 1。窗口发现用 `EnumWindows`（PID + 可见 + 尺寸 ≥200×150 + class 不含 `Event Target`）而不是 `Process.MainWindowHandle`（后者会取到 winit 的隐藏事件目标窗口 15×15）。运行期间请保持桌面可交互、不要切走窗口/锁屏；`ABORT` 时会打印当前前台窗口 class/title 与 `app_exited`。
```

回归脚本覆盖：上屏/缩放重排/历史/查找高亮（`Enter` → `dir=next`、`Shift+Enter` → `dir=prev` 回到 `index=0`、大写查询 `NEEDLE-ITEM` 仍命中 3 处）/多窗格合成/命令面板/平铺/工作区/交互空闲 `Ctrl+Q`、IME 与右键菜单/剪贴板/链接、embedder controls（select/color/file/alert/confirm/prompt/tooltip）、历史与书签面板（含 `bookmark rename open/rename/remove`、`history remove`）、标签页新建/切换/关闭/重开（`tab reopen index=2/2 title="Blue Pane"`、`tab reopen count=2`）与持久化（`tabs saved path=`、重启 `tabs restored path=`）、页面缩放（`zoom factor=1.10/0.91/1.00`）、另存页面（`page saved path=… bytes=…`，并校验落盘 HTML 里 `href="http://127.0.0.1:PORT/red.html"` 已绝对化且 `data:` 图片保持不变）、下载（点击 `<a download>` → `download saved path=… bytes=16 name="report.txt" mime="text/plain" pane=1` 且落盘内容为 `download-payload`）、地址栏自动补全（`address select url=…/red.html source=history index=0`）、退出前再按 `Ctrl+=` 让焦点窗格停在 1.10，重启后断言 `zoom restored factor=1.10 pane=1` 且工作区 JSON 含 `"zoom":1.1`、可选图谱 Spool→ingest→search→open 闭环（含 `bg-cli stats` 与 `bg-cli search --json`）。

## 已知限制

- WebGL external image 不可用（`connection()/adapter()` 返回 `None`）。
- 统计日志每帧回读窗口帧缓冲（`composite`/`present` 的像素计数依赖它），未做零回读统计。
- 中文输入依赖系统 CJK 字体；IME 预编辑浮层为自绘提示框（真实候选窗由系统 IME 绘制），候选框仅通过 `set_ime_cursor_area` 定位。
- 文件选择器为路径输入框（无系统文件对话框）；prompt 为单行输入。
- 标签页按窗格 URL 集合保存/重载，不是独立进程级隔离；历史/书签为纯 JSON 文件，无同步。
- 回归中 `<input type=color>` 无 `change` 事件，由页面 probe 读值验证。
- 另存页面只保存改写后的 `documentElement.outerHTML`（不下载子资源/不内联样式表，也不含 iframe 内部 DOM）。
- 下载只覆盖 `<a download>` / `<area download>` 点击（`download` 属性）；`Content-Disposition: attachment` 响应仍被当普通文档渲染（Servo 0.9.0 无下载管线）；单文件上限 16 MiB（页面 `fetch` 后 base64 回传），无断点/进度/取消 UI。
- 地址栏自动补全只在显式按 `↑`/`↓` 时采用建议，不自动补全输入框内容；`about:`/`file:`/`data:` 的「直接打开」建议不参与历史/书签匹配。
