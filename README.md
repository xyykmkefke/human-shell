# human-shell

> 项目二 · 去标签化零拷贝原生桌面工作台与宿主外壳（winit 壳层 + GPU 合成 + IME + Handoff Dock）
> Gate 2 第 1 项本机可验证部分通过 · Gate 3（D1–D14）通过（本机可验证部分）

## 目录

- [立项信息](#立项信息)
- [仓库结构](#仓库结构)
- [交付物](#交付物)
- [快速开始](#快速开始)
- [测试与验收](#测试与验收)
- [未做与边界](#未做与边界)
- [更新日志](#更新日志)
- [许可证](#许可证)

## 立项信息

| 项目 | 内容 |
| --- | --- |
| 项目名 | human-shell · 去标签化零拷贝原生桌面工作台与宿主外壳 |
| 版本 | v1.1.0（2026-12-30） |
| 仓库位置 | `co-driving-browser/human-shell/`（独立仓库 `xyykmkefke/human-shell`） |
| 状态 | Gate 2 第 1 项 ◑ 本机可验证部分通过（S1–S7、S9、S8 Linux fcitx5/ibus）；Gate 3 D1–D14 ☑ 通过（本机可验证部分） |
| 交付形态 | 集群主可执行程序（静态链接 `servo-core` 主进程库，启动时经继承的匿名 `socketpair` 接收唯一 `Human` 能力令牌） |
| 架构特征 | 无窗口守护 / 多窗格图形双模切换 · GPU Fence 零拷贝合成 · 全键盘流 · 三段式坐标映射 |
| 立项书 | [立项说明书.md](立项说明书.md) |
| 总书 | [co-driving-browser/00-总书/个人人机共驾浏览器集群-立项总书-v3.4.md](https://github.com/xyykmkefke/co-driving-browser/blob/main/00-总书/个人人机共驾浏览器集群-立项总书-v3.4.md) |

## 仓库结构

```text
human-shell/
├── crates/
│   ├── shell-app/          # winit 事件循环 / 全局热键 / 逐 WebView 帧调度器 / Keychain / ShellSession / Keymap
│   ├── shell-compositor/   # 多窗格 SurfmanOffscreenTile 合成 / GPU Fence / 显存预算 / HeadlessNoOp
│   ├── shell-tiling/       # 二叉树平铺 / 工作区持久化 / 三段式坐标
│   ├── shell-ime/          # 输入法桥接（ImeEvent / InputMethodControl / X11 isComposing / 候选框坐标）
│   ├── shell-widgets/      # OSR 覆盖层（页内查找 / <select> 浮层 / ContextMenu / FilePicker / ColorPicker / Tooltip / SimpleDialog）
│   └── shell-hud/          # 命令面板 / 遥测 HUD / Stylo 规则切换 / Handoff Dock / SplitDelegate / MemoryArbiter
├── tools/
│   ├── winit-smoke/        # 真实 winit 窗口事件循环 smoke + regression.sh（键位/命令面板/Handoff Dock 回归）
│   ├── shell-servo-smoke/  # S9 直接 RenderingContext 接线 + 真实 GL Fence + 4 窗格 GPU 合成 pass
│   └── shell-launch/       # 日常入口 M1–M5：`shell-launch [url]` 真实窗口 + 每窗格独立 WebView 多窗格合成 + 查找滚动高亮 + 地址栏/命令面板 + 平铺/工作区 + Handoff Dock（Windows 原生 shell-launch.exe）
├── docs/
│   ├── gate2-探针清单.md    # S1–S9 证据
│   └── gate3-探针清单.md    # D1–D14 证据
├── .github/workflows/      # linux-tests / windows-tests / macos-tests / audit / coverage / shell-launch-ci / release
├── Cargo.toml / Cargo.lock / build.bat
├── CHANGELOG.md / LICENSE
└── 立项说明书.md
```

## 交付物

- **Gate 2 第 1 项（S1–S9）**：三段式坐标、平铺、IME 状态机、页内查找、`<select>` 浮层、逐 WebView 帧调度器、Keychain 来源绑定；S8 Linux `fcitx5`/`ibus`；S9 `tools/shell-servo-smoke`（真实 Servo `RenderingContext` 接线、真实 GL Fence、4 窗格 GPU 合成 pass）。
- **Gate 3（D1–D14）**：`Handoff Dock` 接管/外部逃生舱、`Split & Delegate`、租约感知 `Cold-Evicted` 内存仲裁与背压、`CommandPalette` 模糊检索活跃/冷驱逐会话、`StyleSwitcher`、`TelemetryHud`、`ShellSession` 无头壳层接线、工作区保存/恢复、`tools/winit-smoke` 真实窗口事件循环 + 回归脚本。
- **日常入口 M1–M5**：`tools/shell-launch`（`shell-launch [url] [--frames N] [--seconds S] [--title TEXT] [--workspace PATH] [--mcp PATH --bridge PATH --spool DIR]`：真实 winit 窗口 + `ShellSession` + **每窗格独立 Servo `WebView` + `GpuPaneContext`**（共享 GL 上下文内的每窗格 RGBA8 纹理/FBO，`composite views=… panes=… composited=… red=… blue=…`）+ **`WindowPresenter` 真正上屏**（surfman widget surface + 画布纹理 `glBlitFramebuffer` 铺满窗口 + `present_bound_surface` swap，`present frames=… size=… canvas=… red=… blue=… bright=…`（窗格 FBO 经 `glBlitFramebuffer` 合成到窗口 widget surface，透明 UI 叠加层纹理做着色器混合）；**动态画布**：`Resized` 重建纹理/FBO 与各窗格离屏 surface、按新尺寸重排窗格并重绘，日志 `presenter resized physical=… canvas=…`/`view resized pane=… size=…`）；**输入路由**（鼠标滚轮/点击/键盘字符经三段式坐标 `PaneTransform::window_to_device` 转发为 `InputEvent::MouseMove/MouseButton/Wheel/Keyboard/Ime` 给聚焦窗格 WebView，点击切换焦点）；**自绘文字 UI**（`ab_glyph` + 系统字体把模式顶栏 `NORMAL/ADDR/FIND/PALETTE`、地址/查找/面板文本、右侧 HUD `panes/views/frames/focused` 与面板结果列表光栅化进画布）；`Ctrl+L` 地址栏导航、`Ctrl+F` 页内查找（`TreeWalker` 统计命中 + DOM `<mark>` 高亮 + `scrollIntoView`，Enter 循环下一个，`find query="…" count=N index=K scrollY=Y rect=(x,y,w,h)`）、`Ctrl+Shift+P` 命令面板（10 命令，含 `cmd:back`/`cmd:forward`/`cmd:reload`）、历史 `Alt+Left`/`Alt+Right`/`Ctrl+R`（`history back/forward can=…`、`reload pane=…`、`page url=…` 同步）、平铺键位（`Ctrl+Shift+H/V/W`、`Alt+H/J/K/L`）、`--workspace` 工作区持久化、悬停链接状态栏、`--mcp`/`--bridge` Handoff Dock 接管闭环（Dock 窗口自绘 `HANDOFF DOCK` 文字/橙色高亮条，Enter 释放）；WSL2 Xvfb 回归 `LAUNCH_REGRESSION_EXIT=0`，Windows 原生 `shell-launch.exe` 实跑 `example.com` / 红色 data 页 / 红蓝两窗格工作区恢复并实拍窗口（`screenshots/03-shell-launch-windows-multipane.png`）；动态画布/缩放重排/历史/状态栏见 §4.5；**交互模式事件驱动空闲循环**（`WinitWaker` + `ControlFlow::Wait`，仅脏帧合成，空闲休眠省 CPU）与 `Ctrl+Q` 退出见 §4.6；**IME 预编辑/候选框定位、Servo 右键菜单自绘、`arboard` 剪贴板与拖选/链接点击、Windows 输入自动化脚本**见 §4.7；**GPU 合成**（共享 GL 上下文 + 每窗格 FBO 纹理 `glBlitFramebuffer` 直出窗口 + 透明 UI 叠加层着色器混合）见 §4.8；**embedder controls 自绘叠加层**（`<select>`/`<input type=color>`/`<input type=file>`/`alert`·`confirm`·`prompt`/`img alt` tooltip，状态机复用 `shell-widgets`，overlay 激活时 `set_ime_allowed(false)` + `Ime::Commit` 兜底）、**历史/书签/标签页**（`Ctrl+H`/`Ctrl+B`/`Ctrl+D`/`Ctrl+T`/`Ctrl+Tab`/`Ctrl+W`，`--history`/`--bookmarks` 文件，`pending_nav` 守卫）、**browse-graph 联动**（`--graph-spool/--graph-stream/--graph-root/--bg-cli`，`SpoolWriter` 写 visit Envelope（规范 JSON CRC32）→ `bg-cli ingest` → `Ctrl+G` 图谱搜索面板打开命中（`REOPEN_FROM_GRAPH` 边））与 fork 修复 `0006`（`<select>` 只在 `blur` 时隐藏）见 §4.9；设计/实跑见 [`docs/DAILY_DRIVER.md`](docs/DAILY_DRIVER.md) §4.2–§4.9；用法/快捷键/构建/已知限制见 [`tools/shell-launch/README.md`](tools/shell-launch/README.md)）。
- **回归脚本**：`tools/winit-smoke/regression.sh`（Xvfb + xdotool，键位 `ctrl+shift+h/v`、`alt+h`、`ctrl+shift+p/w`；MCP 模式追加 `mcp navigate`、`handoff.release`、`restored=true`、`dock renderer frames=` 断言；两种模式 `REGRESSION_EXIT=0`）；`tools/shell-launch/regression.sh`（窗口上屏 `present` 断言、滚轮/点击/键盘输入回显 `page title="Scroll:…"`/`"Typed:abc"`、3 处命中查找高亮 `rect=(…)`、窗口缩放到 `1000x700` 重排重绘（`presenter resized physical=1000x700 canvas=1000x700`、`view resized pane=1 size=1000x700`、`present … total=700000`）、红/蓝两页分屏多窗格合成 `pixels=700000`、历史 `Alt+Left`/`Alt+Right` 与 `Ctrl+R`（`history back/forward can=true`、`reload pane=…`）、每窗格 `view created pane=2/3`、地址栏/命令面板/平铺/工作区往返 `panes=2 focused=1`，MCP 模式追加 Handoff Dock 自绘 `dock present … highlight_pixels=…`；`LAUNCH_REGRESSION_EXIT=0`；交互模式阶段（无 `--frames/--seconds` 启动 → `Ctrl+Q`）断言 `present frames=1`、`key Ctrl+Q -> quit`、`exit=0`；IME `ime control`/`ime cursor area`、剪贴板 `clipboard set/get text_len=15`、右键菜单 `context menu open/dismiss`、链接点击 `page title="Red Pane"`、embedder controls（`select open/submit`、`color picker open/submit`、`file picker open/submit`、`dialog open/confirm/dismiss`、`tooltip show/hide`）、历史/书签/标签页（`history/bookmarks open`、`bookmark add`、`tab new/switch/close`、`history saved`/`bookmarks saved`）、可选图谱联动（`SHELL_LAUNCH_BG_CLI` 设置时 `graph spool ready/visit` → `graph ingest status=Some(0) … crc_fail=0` → `graph search/hit/select` → `edge=REOPEN_FROM_GRAPH` + `bg-cli stats`/`search --json`））。`tools/shell-launch/win-input-test.ps1` 为 Windows 原生输入自动化（拖选/剪贴板/右键菜单/IME 提交/地址栏/历史/embedder controls/书签/标签页/`Ctrl+Q`；后段 `ImmAssociateContext(hwnd, 0)` 解除系统输入法关联以确定性注入按键）。

## 快速开始

```bash
# 单元/集成测试（WSL2 / Windows 均可；Windows 用 build.bat 包装 vcvars64）
cargo test --offline --workspace -j 4          # 39 passed
build.bat test --workspace                      # Windows

# winit-smoke：真实窗口事件循环（WSL2 Xvfb + xdotool）
cd tools/winit-smoke
./regression.sh                                 # 纯键位回归（4s 退出）
WINIT_SMOKE_SPOOL=/tmp/winit-smoke-spool ./regression.sh   # 追加 MCP / Handoff Dock 断言（15s 退出）

# S9：直接 RenderingContext 接线 + GPU 合成 pass（WSL2 Xvfb / Windows 原生 WGL）
cd tools/shell-servo-smoke && cargo run --offline

# 日常入口（WSL2 Xvfb；需复用 servo 补丁源构建，见 docs/DAILY_DRIVER.md §4/§4.1/§4.2）
cd tools/shell-launch
cargo build --offline --config 'patch.crates-io.servo.path="/root/g0c/servo/components/servo"'
xvfb-run -a ../../../../target/debug/shell-launch https://example.com/ --frames 30 --seconds 15
SHELL_LAUNCH_BIN=../../../../target/debug/shell-launch ./regression.sh            # M2+M3（含多窗格/查找滚动/缩放重排/历史）
SHELL_LAUNCH_BIN=../../../../target/debug/shell-launch \
SHELL_LAUNCH_MCP=/root/g3/bin/browserd-mcp SHELL_LAUNCH_BRIDGE=/root/g3/bin/servo-bridge ./regression.sh   # +M4 Handoff Dock

# 日常入口（Windows 原生 WGL，见 docs/DAILY_DRIVER.md §4.3）
D:\capy-build\servo-target\debug\shell-launch.exe https://example.com/ --frames 30 --seconds 10
```

Windows 二进制：`D:/capy-build/winit-smoke-target/debug/winit-smoke.exe`、`D:/capy-build/servo-target/debug/shell-servo-smoke.exe`、`D:/capy-build/servo-target/debug/shell-launch.exe`（`winit-smoke`/`shell-servo-smoke` 由 `C:\tmp\winit-smoke-win.bat`、`C:\tmp\shell-servo-smoke-win-nodebug.bat` 构建；`shell-launch.exe` 由入库脚本 `tools/shell-launch/build-windows.ps1`（本地副本 `C:\tmp\build-shell-launch-win.ps1`）用 `D:/capy-build/g0-fork/servo` 补丁源 + `MOZJS_ARCHIVE` 构建，target 在 D 盘；发布用 `--release` 构建（`D:/capy-build/servo-target/release/shell-launch.exe`，118259712 B，比 debug 188 MB 小约 37%）后经 `tools/shell-launch/upload-release-exe.sh` 补传；Linux 构建与发布资产见 `tools/shell-launch/README.md` 与 `.github/workflows/release.yml` 的 `build-linux-shell-launch`）。

## 测试与验收

| 门禁 / 探针 | 状态 | 证据 |
| --- | --- | --- |
| Gate 2 第 1 项 S1–S7、S9 | ✔ 本机已验证（WSL2 Xvfb + Windows 原生 WGL） | [`docs/gate2-探针清单.md`](docs/gate2-探针清单.md) |
| Gate 2 第 1 项 S8 | ◑ Linux `fcitx5` + `ibus` 通过；macOS 原生拼音 —— **macOS 已搁置（2026-12-31 决定：本项目暂不适配 macOS）** | [`docs/gate2-探针清单.md`](docs/gate2-探针清单.md) |
| Gate 3 D1–D14 | ☑ 本机已验证（WSL2 Xvfb + Windows 原生） | [`docs/gate3-探针清单.md`](docs/gate3-探针清单.md) |

- **测试规模**：`cargo test --workspace` 39 passed（shell-app 6、shell-compositor 3、shell-hud 8、shell-ime 5、shell-tiling 8、shell-widgets 4；含 `hud_state_snapshot`、`widgets_state_snapshot`、`command_palette_filtering_order_and_wrap`、`handoff_dock_multi_entry_state_snapshot` 确定性状态快照/过滤测试）；Windows 与 WSL2 Linux 一致。
- **CI**：`linux-tests.yml`（`cargo test --workspace --locked` + `tools/winit-smoke` `cargo check --locked`）、`windows-tests.yml`、`macos-tests.yml`、`audit.yml`（`cargo audit`）、`coverage.yml`（`cargo llvm-cov --workspace --locked`，上传 `lcov.info`）、`shell-launch-ci.yml`（`tools/shell-launch` 独立 workspace：`cargo fmt --check` + 8 个单测 + Xvfb/xdotool `regression.sh` + `cargo llvm-cov` 行覆盖，克隆 servo v0.9.0 + 16 补丁链构建）、`release.yml`（tag `v*` 构建 `winit-smoke.exe` + Linux `shell-launch` 并挂到 GitHub Release）。
- **实跑记录**：`tools/winit-smoke`（WSL2 `frames=3113051 fences_ok=3113051`、Windows `frames=347168 fences_ok=347168`、`APP_EXIT=0`）；Windows + MCP + servo-bridge：`navigate title="Winit Shell E2E"`、13 节点、`password=[REDACTED]`、Handoff Dock `highlight_pixels=7440 total_pixels=97200`、`handoff.release released=true was_suspended=true`；`tools/shell-servo-smoke` 4 窗格 GPU 合成 pass 两次一致（`composite_red=119561 composite_green=120000 composite_blue=120000 composite_yellow=120000`、`gl_fences_ok=1161/1221`、`APP_EXIT=0`）；`tools/shell-launch`（WSL2 Xvfb）：M1 `https://example.com/` → `frames=15620 fences_ok=15620 gl_fences_ok=15620 pixels=480000 non_blank=479931 complete=true title="Example Domain" load_status="Complete" exit=0`，红色 data 页 → `red=477555 complete=true exit=0`；多窗格 + 查找滚动升级后回归 `regression.sh` → `LAUNCH_REGRESSION_EXIT=0`（`find query="needle-item" count=3 index=0` → Enter → `index=1 scrollY=949`、`view created pane=2/3`、红/蓝两页分屏 `composite views=2 panes=2 composited=2 pixels=480000 non_blank=480000 red=237428 blue=237286`、`workspace roundtrip (panes=2 focused=1)`、`dock window created`、`handoff.release released=true was_suspended=true`、`restored=true`）；Windows 原生 `shell-launch.exe`：`example.com` → `frames=4760 fences_ok=4761 gl_fences_ok=4761 panes=1 views=1 pixels=480000 non_blank=479564 complete=true title="Example Domain" load_status="Complete" exit=0`，红色 data 页 → `red=476118 complete=true exit=0`，红/蓝两窗格工作区恢复 → `views=2 composited=2 red=238400 blue=240000 panes=2 complete=true exit=0`；上屏/输入/文字 UI 升级后：WSL2 回归 `LAUNCH_REGRESSION_EXIT=0`（`present frames=1 size=800x600 canvas=800x600 … bright=466096`、`page title="Scroll:76"`、`mouse button=Primary action=Down pane=1 x=80 y=55`、`page title="Typed:abc"`、`find … index=1 scrollY=949 rect=(82,290,96,19)`、`present … red=237428 blue=237286`、`dock present … highlight_pixels=2651 total_pixels=43200`），Windows 原生 `present frames=1 … bright=466188`、`present frames=4 size=800x600 canvas=800x600 red=232800 blue=232800 bright=1067`、`present=276 exit=0`，窗口实拍 `screenshots/03-shell-launch-windows-multipane.png`（左红右蓝 + 顶栏文字 + HUD）；动态画布/缩放/历史升级后：WSL2 普通/MCP 回归 `LAUNCH_REGRESSION_EXIT=0`（`presenter resized physical=1000x700 canvas=1000x700`、`view resized pane=1 size=1000x700`、缩放后重绘 `present … size=1000x700 canvas=1000x700 bright=679545 total=700000`、红/蓝分屏 `composite views=2 panes=2 composited=2 pixels=700000 red=337970 blue=339886`、`history back can=true`、`history forward can=true`、`reload pane=1`、`page url=…/red.html`），Windows 原生 `MoveWindow` 实时缩放 `1478x994` → `presenter resized physical=1478x994 canvas=1478x994`、`view resized pane=1/2 size=739x994`、重绘 `non_blank=1469132 red=734566 blue=734566 exit=0`；事件驱动空闲循环后：WSL2 交互空闲主线程 CPU 3s 窗口 2.60s→0.18s，Windows 交互 8s 累计 CPU 9.39s→1.17s（`frames=22 present=7 exit=0`），WSL2 回归交互阶段 `Ctrl+Q` `exit=0`；IME/菜单/剪贴板/Windows 自动化：WSL2 普通+MCP 回归 `LAUNCH_REGRESSION_EXIT=0`（`ime control pane=1 type=Text position=(20,40,246,34)`、`ime cursor area x=20 y=40 w=246 h=34`、`clipboard set/get text_len=15`、`context menu open pane=1 items=7 labels=["Cut", "Copy", "Paste", "Select All", "Back", "Forward", "Reload"]`、`context menu dismiss pane=1`、`page title="Red Pane"`）；Windows `win-input-test.ps1` 实跑 `clipboard set/get text_len=18`、`Typed:lect-me-text more`、`ime commit ui mode=address text="http://127.0.0.1:8789/red.html"` → `address submit` → `page title="Red Page"` → `history back can=true` → `exit=0`；`cargo test --bin shell-launch` 2 passed；GPU 合成后：WSL2 普通+MCP 回归 `LAUNCH_REGRESSION_EXIT=0`（`composite views=2 panes=2 composited=2 pixels=700000 red=337970 blue=339886`、`present … red=337970 blue=339886 bright=2142`），Windows `example.com` `frames=4210 … exit=0`、红/蓝两窗格 `red=229200 blue=229200 exit=0`、`MoveWindow` 1478×994 `red=714613 blue=714613 exit=0`、`win-input-test.ps1` 全流程 `exit=0`、交互空闲 8s CPU 0.5s；embedder controls/历史·书签·标签页/图谱联动后：WSL2 普通 + MCP 回归 `LAUNCH_REGRESSION_EXIT=0`（`select open pane=1 options=3 …` → `select submit pane=1 ids=[1] index=1 label="Beta"` → `page title="Select:beta"`、`color picker submit pane=1 value=#00ff00` → `page title="Probe:#00ff00"`、`file picker submit pane=1 … paths=["/tmp/shell-launch-regression-upload.txt"]` → `page title="File:shell-launch-regression-upload.txt"`、`AlertDone`/`Confirm:false`/`Confirm:true`/`Prompt:dz`、`tooltip show pane=1 text="tip-text"` → `tooltip hide pane=1`、`bookmark add`×2 → `bookmarks open entries=2` → `bookmark select url=…/index.html`、`history open entries=…` → `history select url=…/red.html`、`tab new index=2/2 … urls=["about:blank"]` → `tab switch index=1/2 …` → `tab switch index=2/2 …` → `tab closed title="…" remaining=1`、`history saved path=… count=…`/`bookmarks saved path=… count=…`；图谱 `graph spool visit … node=n-0001-000001 … parent=none edge=LINK_CLICK` → `graph ingest status=Some(0) … crc_fail=0 …` → `graph search query="needle" hits=…` → `graph hit index=0 … index.html` → `graph select url=…` → `edge=REOPEN_FROM_GRAPH`、`PASS: graph stats (nodes=17 edges=16 gaps=0 provenance=0 purged=0 ledger_seq=33)`、`PASS: graph search json`）；Windows 原生重建后：`example.com` `frames=6900 … title="Example Domain" complete=true exit=0`、红/蓝两窗格工作区恢复 `panes=2 views=2 … red=229200 blue=229200 exit=0`、`win-input-test.ps1` 全流程 `exit=0`（`Select:beta`/`Probe:#00ff00`/`File:win-upload.txt`/`AlertDone`/`Confirm:false`/`Confirm:true`/`Prompt:dz`/`tooltip show/hide`/`bookmarks open entries=2`/`history open entries=5`/`tab new`→`Blue Page`→`tab switch`→`tab close`）、交互空闲 8s CPU 0.5s；`cargo test --bin shell-launch` 5 passed。

## 未做与边界

- **macOS 已搁置（2026-12-31 决定：本项目暂不适配 macOS）**：原生拼音等 macOS 项不再跟进（S8 Linux 部分已通过）。
- 真实 GPU 硬件上的合成验证仅在 Windows 原生 WGL（surfman 真实驱动）实跑；WSL2 Xvfb 为 llvmpipe 软件 GL。
- `cargo fmt --all -- --check` 0 差异、`cargo clippy --workspace --all-targets` 0 警告（`FindState::next` 改名 `next_match`）；CI 已加 `cargo fmt --check` 步骤。
- 上游 Servo 0.9 无下载子系统、无 find-in-page API（见立项书 2.3）：`shell-launch` 侧以 embedder 钩子实现（`DOWNLOAD_HOOK_JS` 拦截 `<a download>`/`<area download>` 点击 + 页面 `fetch` 回传落盘，上限 16 MiB；`Ctrl+F` 用 DOM `<mark>` + `scrollIntoView` 做大小写不敏感的子串查找），`Content-Disposition: attachment` 响应仍按普通文档渲染。

## 更新日志

见 [CHANGELOG.md](CHANGELOG.md)。

## 参考与致谢

- 架构图（壳层 / 平铺 / IME / 合成 / Handoff Dock）：[`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)。
- 致谢：[winit](https://github.com/rust-windowing/winit)、[surfman](https://github.com/servo/surfman)、[gleam](https://github.com/lilith645/gleam)、[Servo](https://servo.org/)（`shell-servo-smoke` 直接接线 `RenderingContext`）、[fcitx5](https://fcitx-im.org/) / [IBus](https://github.com/ibus/ibus)（Linux 输入法冒烟）。

## 许可证

[MIT](LICENSE) © 2026 Human-AI Co-Driving Browser。

内容由AI生成

---
AIGC:
  Label: "1"
  ContentProducer: 001191340100MA8QP9WJ5400000
  ProduceID: cca8523b-7473-4501-a25b-4e8e18ed81ff:349edf27-1c83-4bad-a38b-7a1f87fde4a2
  ReservedCode1: ""
  ContentPropagator: 001191340100MA8QP9WJ5400000
  PropagateID: cca8523b-7473-4501-a25b-4e8e18ed81ff:349edf27-1c83-4bad-a38b-7a1f87fde4a2
  ReservedCode2: ""
---
