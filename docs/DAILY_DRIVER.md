# 日常入口（daily driver）设计：`tools/shell-launch`

> 状态：**M1–M5 全部实现并实跑通过（2026-12-31），并已续做「真正上屏 + 输入路由 + 文字 UI + Dock 自绘」（§4.4）**：M1–M4 含每窗格独立 WebView 多窗格合成与查找滚动高亮（WSL2 Xvfb 回归 `LAUNCH_REGRESSION_EXIT=0`），M5 Windows 原生 `shell-launch.exe` 实跑 `example.com` / 红色 data 页 / 红蓝两窗格工作区恢复（见 §3 与 §4.3）；§4.4 让窗口真正显示合成画面、把鼠标滚轮/点击/键盘输入路由到 WebView、用 `ab_glyph` 渲染顶栏/HUD/面板文字、查找用 DOM `<mark>` 高亮、Handoff Dock 自绘。目的：把 `human-shell` 从「smoke 工具 + 平台无关核心」推进到「自己每天真的能启动、能开页、能接管」的桌面入口（总书 6.4 动机优先）。
>
> M1 实现说明：`tools/shell-launch` 先走**进程内 Servo `RenderingContext`**（与 `tools/shell-servo-smoke` 同一条已证明的渲染接线），单窗格 + `ShellSession`，不依赖外部 `servo-bridge`/MCP 即可打开真实页面；`browserd-mcp` 接线与多会话留到 M2/M4（届时补 `--mcp` 与 `handoff`）。
> 现有可复用件：`tools/winit-smoke`（winit 0.30 真实窗口 + 键位 + 合成面 + Handoff Dock 闭环）、`tools/shell-servo-smoke`（`RenderingContext` 直接接线 + GL Fence + 4 窗格 GPU 合成）、`shell-app` 的 `ShellSession`（平铺 / 帧调度 / 命令面板 / Handoff Dock / SplitDelegate / MemoryArbiter / 工作区持久化）、`shell-compositor`（显存预算 + Fence）、`servo-core` 的 `browserd-mcp`（stdio JSON-RPC）与 `servo-bridge`（真实 `WebView`）。

## 1. 目标（第一版最小可用）

1. 一条命令启动：`shell-launch [url]`（默认 `about:blank`），创建一个真实 winit 窗口。
2. 一个 `ShellSession` + 一个 `Agent-Owned` 之外的 `Human-Owned` 会话：通过 `browserd-mcp`（`BROWSERD_SERVO_BRIDGE`）驱动真实 `WebView`，页面画面经 `shell-compositor` 合成到窗口。
3. 最小交互集：`Ctrl+L` 地址栏输入并导航、`Ctrl+T`/`Ctrl+W` 开/关窗格（复用 `Keymap`）、`Ctrl+Shift+H/V` 分割、`Ctrl+Shift+P` 命令面板、`Ctrl+F` 页内查找。
4. `Handoff Dock` 接管闭环与 `winit-smoke` 一致（`-32007` → 浮窗 → 人工 `handoff.release`）。
5. 工作区保存/恢复：启动时读 `workspace.json`（`ShellSession::load_workspace`），退出时写回。
6. 不做：地址自动补全、书签、扩展、多标签页 UI 皮肤（保持最小）。

## 2. 结构

```text
tools/shell-launch/            # 新独立 workspace（与 winit-smoke / shell-servo-smoke 同构）
├── Cargo.toml                 # 依赖：shell-app / shell-compositor / shell-hud / shell-ime / shell-tiling / winit 0.30 / surfman
└── src/main.rs
    ├── cli          : 解析 [url] 与 --workspace <path> / --mcp <browserd-mcp 路径>
    ├── mcp_client   : 复用 winit-smoke 的 stdio JSON-RPC 客户端（session.create/navigate/step_action/semantic.get_tree/handoff.release）
    ├── window       : winit 0.30 事件循环 + surfman widget surface（复用 shell-servo-smoke 的 RenderingContext 接线）
    ├── shell        : ShellSession + Keymap + 地址栏/查找浮层（最小自绘：顶栏 + 单行输入框）
    └── persist      : workspace.json 读写
```

## 3. 里程碑

| 阶段 | 内容 | 验收 |
| --- | --- | --- |
| M1 ✅ | 窗口 + 单窗格 + 真实 Servo 页面显示（`RenderingContext` 合成 + 像素回读非空） | `shell-launch https://example.com/ --frames 30 --seconds 15` 退出码 0，日志 `frames>0 non_blank>0 complete=true`；红色测试页 `red>0` |
| M2 ✅ | 地址栏（`Ctrl+L`）+ 导航 + 页内查找（`Ctrl+F`，滚动定位 + Enter 下一个命中）+ 命令面板（`Ctrl+Shift+P`） | `tools/shell-launch/regression.sh`（Xvfb + xdotool）：`LAUNCH_REGRESSION_EXIT=0`（`address open`、`find query="needle-item" count=3 index=0` → Enter → `count=3 index=1 scrollY=949`、`palette open`、`palette exec cmd:split-h`、`navigate url=http://127.0.0.1:…`） |
| M3 ✅ | 平铺（`Ctrl+Shift+H/V`、`Alt+H/J/K/L`）+ 每窗格独立 WebView 多窗格合成 + 工作区持久化（`--workspace`） | 回归脚本：`view created pane=2/3`、红/蓝两页分屏 `composite views=2 panes=2 composited=2 pixels=480000 non_blank=480000 red=237428 blue=237286`；重启同一 `workspace.json`：`workspace roundtrip (panes=2 focused=1)`，`workspace restored` + `view created pane=2` + `composite views=2`；键位 `SplitVertical` / `FocusLeft` / `ClosePane` 均 `ok=true` |
| M4 ✅ | Handoff Dock 接管 + `handoff.release` + 外部逃生舱 | 回归脚本 MCP 模式：`mcp agent navigate blocked: -32007` → `dock window created id=… session=agent-a7-s1` → `dock release action=…` → `handoff.release released=true was_suspended=true owner="human"` → `session.list … restored=true`；`LAUNCH_REGRESSION_EXIT=0` |
| M5 ✅ | Windows 原生 WGL 实跑 + README 用法 | Windows 侧用 `gh api repos/servo/servo/tarball/d3c09dcb1` 下载 v0.9.0 基线 tarball 解压到 `D:/capy-build/g0-fork/servo`，按 `servo-core/fork/README.md` 打完整补丁链（与 WSL fork 33 个改动文件 md5 一致），`D:/capy-build/servo-target` 构建出 `shell-launch.exe`；原生实跑 `https://example.com/` → `frames=4760 fences_ok=4761 gl_fences_ok=4761 panes=1 views=1 pixels=480000 non_blank=479564 complete=true title="Example Domain" load_status="Complete" exit=0`，红色 data 页 → `red=476118 complete=true exit=0`，红/蓝两窗格工作区恢复 → `views=2 composited=2 red=238400 blue=240000 panes=2 complete=true exit=0`（§4.3） |

## 4. M1 实跑记录（2026-12-31，WSL2 Xvfb）

构建（WSL2，复用 `/root/g0c/target-linux` 与 `/root/g0c/servo` 补丁源）：

```bash
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_TARGET_DIR=/root/g0c/target-linux
cd /root/g3/human-shell/tools/shell-launch
cargo build --offline -j 3 --config 'patch.crates-io.servo.path="/root/g0c/servo/components/servo"'
```

运行（`--frames N --seconds S` 自动退出；不给则交互运行到关闭窗口；默认 `about:blank`）：

```bash
xvfb-run -a /root/g0c/target-linux/debug/shell-launch https://example.com/ --frames 30 --seconds 15
xvfb-run -a /root/g0c/target-linux/debug/shell-launch 'data:text/html,<html><body style="background:%23c00"><h1>shell-launch</h1></body></html>' --frames 30 --seconds 4
```

实测输出：

```text
[shell-launch] servo ready url=https://example.com/ title="https://example.com/" pane=2
[shell-launch] frames=15620 fences_ok=15620 gl_fences_ok=15620 panes=2 active_surfaces=1 pixels=480000 non_blank=479931 red=0 complete=true title="Example Domain" load_status="Complete" url=https://example.com/ exit=0
EXAMPLE_EXIT=0

[shell-launch] frames=3870 fences_ok=3870 gl_fences_ok=3870 panes=2 active_surfaces=1 pixels=480000 non_blank=478415 red=477555 complete=true title="" load_status="Complete" url=data:text/html,... exit=0
DATA_EXIT=0
```

结论：窗口创建、`ShellSession` 单窗格、真实 Servo 页面加载（`Complete`）、窗口标题跟随页面标题（`Example Domain`）、GL Fence 与像素回读全部通过；退出码 0 且正常退出（无 segfault）。

## 4.1 M2–M4 实跑记录（2026-12-31，WSL2 Xvfb；多窗格/查找滚动升级前记录，最新见 §4.2）

回归脚本（`tools/shell-launch/regression.sh`，需 `xdotool`/`Xvfb`/`python3`）：

```bash
export SHELL_LAUNCH_BIN=/root/g0c/target-linux/debug/shell-launch
./regression.sh                                  # M2+M3（键位/查找/面板/地址栏/工作区往返）
SHELL_LAUNCH_MCP=/root/g3/bin/browserd-mcp SHELL_LAUNCH_BRIDGE=/root/g3/bin/servo-bridge SHELL_LAUNCH_SPOOL=/tmp/shell-launch-spool ./regression.sh   # 追加 M4 Handoff Dock
```

实测（M2+M3+M4 一次跑完，`LAUNCH_REGRESSION_EXIT=0`）：

```text
PASS: address open
PASS: find query="find-target" matches=1
PASS: palette open
PASS: palette exec cmd:split-h
PASS: key Ctrl+Shift+V -> SplitVertical ok=true
PASS: key Alt+H -> FocusLeft ok=true
PASS: key Ctrl+Shift+W -> ClosePane ok=true
PASS: navigate url=http://127.0.0.1:8796/index.html
PASS: workspace saved
PASS: workspace roundtrip (panes=3 focused=3)
PASS(restore): workspace restored
PASS: dock window created
PASS: dock release action=
PASS: dock window closed
PASS: handoff.release released=true
PASS: restored=true
LAUNCH_REGRESSION_EXIT=0
```

M4 日志摘要：

```text
[shell-launch] mcp session.create ok owner="human"
[shell-launch] mcp navigate title="Shell Launch Handoff" load_status="Complete"
[shell-launch] mcp semantic.get_tree nodes=11 redacted=true leaked=false
[shell-launch] mcp agent session.create owner="agent:a7" whitelist=["docs.rs"]
[shell-launch] mcp agent navigate blocked: rpc error: {"code":-32007,"message":"egress blocked: domain 127.0.0.1 not in SessionPolicy whitelist"}
[shell-launch] dock window created id=WindowId(2097155) session=agent-a7-s1
[shell-launch] dock release action=None entries=0
[shell-launch] mcp handoff.release released=true was_suspended=true owner="human"
[shell-launch] mcp session.list agent-a7-s1 owner="human" handoff_suspended=null restored=true
[shell-launch] frames=14980 fences_ok=4010 gl_fences_ok=4010 panes=3 focused=3 active_surfaces=2 pixels=480000 non_blank=478176 red=0 complete=true title="Shell Launch Regression" load_status="Complete" url=http://127.0.0.1:8796/index.html find=find-target=1 handoff=… released=true was_suspended=true restored=true exit=0
```

实现要点（M2–M4）：

- 输入模式：`Normal` / `Address` / `Find` / `Palette`；`Ctrl+L` 打开地址栏（无 scheme 的 `localhost`/`127.0.0.1` 补 `http://`，其余补 `https://`），`Ctrl+F` 查找（JS 统计 `document.body.innerText` 命中数，`find query="…" matches=N`），`Ctrl+Shift+P` 命令面板（8 条命令：地址栏/查找/水平分割/垂直分割/关闭窗格/重载/保存工作区/退出，支持模糊过滤、上下选择、回车执行）。文本模式中全局修饰键 chord（`Ctrl+L`、`Ctrl+Shift+P` 等）仍生效。
- 自绘顶栏：4px 顶栏按模式着色（普通深灰 / 地址栏橙 / 查找青 / 面板紫），用 GL scissor 画在离屏合成面上；输入文本显示在窗口标题（`地址栏: … — shell-launch` 等），未做字形渲染（见 §5 风险）。
- 平铺：`Keymap::default_map` 的 `Ctrl+Shift+H/V/W`、`Alt+H/J/K/L`、`Ctrl+Shift+=/-` 经 `ShellSession::apply_action` 驱动，日志记录 `panes`/`focused`。
- 工作区：`--workspace PATH` 启动时 `ShellSession::load_workspace`（日志 `workspace restored path=… panes=… focused=… layout=…`），退出/保存命令时 `save_workspace` 写回（`workspace saved …`）；重启后窗格数/焦点/布局一致（`panes=3 focused=3` 往返）。
- Handoff Dock：`--mcp PATH --bridge PATH [--spool DIR] [--auto-release-ms N]` 时后台线程经 `browserd-mcp` stdio JSON-RPC 驱动 `servo-bridge`（Agent 白名单 `docs.rs` 越域 `-32007` → 事件 → `HandoffDock` 条目 + 独立 winit 浮窗 `Handoff Dock` → `--auto-release-ms` 后 `release_handoff` → `handoff.release` → `session.list` 验证 `owner=human restored=true`）；浮窗本轮只创建 winit 窗口（未接 GL 自绘，`winit-smoke` 的 DockRenderer 保留在 smoke 工具里）。

## 4.2 多窗格渲染 + 查找滚动高亮（2026-12-31，WSL2 Xvfb）

- **每窗格独立 WebView**：`App.views: Vec<PaneView>`，每个 `PaneView { pane, context: Rc<HeadlessTileContext>, delegate, webview }`；`sync_views()` 按 `session.layout()` 建/删/调整（分割、关闭、`Resized`、工作区恢复都会同步），每个 `HeadlessTileContext` 用自身 surfman 上下文并 attach `SurfaceSpec::new(w, h, 2)`。fresh 启动复用初始窗格（不再分裂出额外 root pane，`panes=1 views=1`）。
- **CPU 合成**：`readback_composite()` 把每个窗格 `read_to_image(w, h)` 按 layout rect 拷入 800×600 主缓冲，统计 `non_blank/red/blue`；每 10 帧或 finish 时执行，并在 `readback_count <= 3` 或（views/composited/红/蓝存在性）签名变化时记一行 `composite views=… panes=… composited=… pixels=… non_blank=… red=… blue=…`。
- **查找滚动高亮**：`run_find()` 注入 JS：`TreeWalker(SHOW_TEXT)` 收集文本节点，`indexOf` 统计全部命中并定位当前 `st.idx`，`Range` + `Selection` 选中命中文本，`scrollIntoView({block:'center'})` 滚动到视口中央；`window.__shellFind` 保存 `{q, idx, count}`，同查询再按 Enter 时 `advance=true` 循环下一个；返回 `{count,index}`，再 spin 180ms 读 `window.scrollY`，日志 `find query="…" count=N index=K scrollY=Y`；finish 摘要 `find=query=count`。
- **回归实跑**（`tools/shell-launch/regression.sh`，页面含 3 处 `needle-item` 分处三个 1200px 区块 + `red.html`/`blue.html`；MCP 模式追加 Handoff Dock；两种模式均 `LAUNCH_REGRESSION_EXIT=0`）：

```text
[shell-launch] view created pane=1 url=http://127.0.0.1:8796/index.html size=800x600
[shell-launch] find query="needle-item" count=3 index=0 scrollY=0
[shell-launch] find query="needle-item" count=3 index=1 scrollY=949
[shell-launch] view created pane=2 url=about:blank size=400x600
[shell-launch] composite views=2 panes=2 composited=2 pixels=480000 non_blank=480000 red=237428 blue=237286
[shell-launch] view created pane=3 url=about:blank size=400x300
[shell-launch] workspace saved path=/tmp/shell-launch-workspace.json panes=2 focused=1 layout=2
[shell-launch] frames=5250 fences_ok=9870 gl_fences_ok=9870 panes=2 views=2 focused=1 active_surfaces=2 pixels=480000 non_blank=479823 red=0 blue=237286 complete=true title="Shell Launch Regression" load_status="Complete" url=http://127.0.0.1:8796/index.html find=needle-item=3 handoff=none exit=0
```

结论：红/蓝两页分屏时合成缓冲同时含 `red=237428` 与 `blue=237286`（约各占半屏 240000 像素），证明两个窗格各自渲染不同页面并按 layout 正确拼接；查找首次命中 `scrollY=0`、第二次 Enter 到第 2 处命中 `scrollY=949` 并选中高亮；工作区保存/恢复 2 窗格（`panes=2 focused=1`）往返一致，恢复后创建 2 个 WebView 且合成 `views=2`。

## 4.3 M5 Windows 原生实跑记录（2026-12-31）

**源码准备**（Windows 侧，无 WSL 9p 复制）：`gh api repos/servo/servo/tarball/d3c09dcb1 > D:/capy-build/servo-base.tar.gz`（166MB，v0.9.0 基线 `d3c09dcb1`）→ `tar.exe -xzf` 解压到 `D:/capy-build/g0-fork/servo`（`--strip-components=1`）→ 依次 `git apply`：`fork/0001`、`0002`、`0003`、`gate0c/c1b`（awk 提取 diff，`--exclude=Cargo.lock`）、`gate0c/c3`、`c4`、`c2`、`gate1/g3b`（`components/servo/webview.rs` 两处因 3-way 上下文与 WSL 不同单独手动合入）、`fork/0004`、`0005`、`gate3/zenith-content-worker.patch`；与 WSL `/root/g0c/servo` fork 的 33 个改动文件逐文件 md5 比对一致。`webrender-patch` 已复制到 `D:/capy-build/g0-fork/webrender-patch`。

**构建**（`C:\tmp\build-shell-launch-win.ps1`：vcvars64 + `CARGO_TARGET_DIR=D:\capy-build\servo-target` + `CARGO_PROFILE_DEV_DEBUG=0` + `CARGO_INCREMENTAL=0` + `MOZJS_ARCHIVE=D:\capy-build\mozjs-archive\libmozjs-x86_64-pc-windows-msvc.tar.gz`；源码副本 `D:\capy-build\hs-win` 避开中文路径）：

```powershell
cargo build -j 2 --offline --config "patch.crates-io.servo.path='D:/capy-build/g0-fork/servo/components/servo'"
```

- 首次失败：`mozjs_sys` 构建脚本内置 `curl` 下载预编译 Spidermonkey 失败（`entity not found`）后回退源码构建，又因 Windows 分支要求 target 目录名必须是 `target`（`cargo_target_dir` 找名为 `target` 的祖先）在 `build.rs:725` panic。
- 解决：`gh release download mozjs-sys-v153.8.0-0 -R servo/mozjs -p libmozjs-x86_64-pc-windows-msvc.tar.gz -D D:/capy-build/mozjs-archive`（90MB），构建时用 `MOZJS_ARCHIVE` 指向本地压缩包；依赖缓存（Cargo 1.100 新布局 `debug/build/<crate>/<hash>/out/`）复用后剩余编译 3m00s，产出 `D:/capy-build/servo-target/debug/shell-launch.exe`（187MB）。
- DPI 修复：winit 窗口改用 `PhysicalSize::new(800, 600)` 创建，离屏合成画布固定 800×600，`WindowEvent::Resized` 只记一行不重建上下文（修复前 1.5× 缩放下窗口 1200×900 → surfman WGL surface resize 后页面仍按 800×600 绘制在左下角，合成回读只有半屏 240000 像素）。

**原生运行**（`C:\tmp\run-shell-launch-win.ps1`，直接启动 `shell-launch.exe`）：

```text
# https://example.com/ --frames 30 --seconds 10
[shell-launch] view created pane=1 url=https://example.com/ size=800x600
[shell-launch] frames=4760 fences_ok=4761 gl_fences_ok=4761 panes=1 views=1 focused=1 active_surfaces=1 pixels=480000 non_blank=479564 red=0 blue=0 complete=true title="Example Domain" load_status="Complete" url=https://example.com/ find= handoff=none exit=0

# data:text/html,<body style="margin:0;background:#ff0000">… --frames 20 --seconds 4
[shell-launch] frames=2230 fences_ok=2231 gl_fences_ok=2231 panes=1 views=1 focused=1 active_surfaces=1 pixels=480000 non_blank=479499 red=476118 blue=0 complete=true title="" load_status="Complete" url=data:text/html,... exit=0

# about:blank --frames 20 --seconds 5 --workspace C:\tmp\ws-win.json（红/蓝两窗格工作区）
[shell-launch] view created pane=1 url=data:text/html,<body style=margin:0;background:%23ff0000> size=400x600
[shell-launch] view created pane=2 url=data:text/html,<body style=margin:0;background:%230000ff> size=400x600
[shell-launch] servo ready url=data:text/html,... restored=true panes=2 views=2
[shell-launch] composite views=2 panes=2 composited=2 pixels=480000 non_blank=480000 red=238400 blue=240000
[shell-launch] workspace saved path=C:\tmp\ws-win.json panes=2 focused=1 layout=2
[shell-launch] frames=2531 fences_ok=5064 gl_fences_ok=5064 panes=2 views=2 focused=1 active_surfaces=2 pixels=480000 non_blank=480000 red=238400 blue=240000 complete=true title="" load_status="Complete" url=data:text/html,... find= handoff=none exit=0
```

结论：M5 完成——Windows 原生 WGL 下 `shell-launch.exe` 可创建真实 winit 窗口、加载真实站点（`Example Domain`、`Complete`）、红色测试页 `red=476118`、恢复两窗格工作区后两个独立 WebView 同时渲染红/蓝页并合成（`red=238400 blue=240000`），全部退出码 0。Windows 侧未跑 xdotool 键盘交互回归（Xvfb 回归在 WSL2 上覆盖 M2–M4）。

## 4.4 窗口上屏 + 输入路由 + 文字 UI + Dock 自绘（2026-12-31 续）

**参考的先进经验**：① Servo 官方 `components/servo/examples/winit_minimal.rs` 的嵌入范式（`WindowRenderingContext` 绑定 winit 窗口、`webview.paint()` + `RenderingContext::present()` 上屏、`webview.notify_input_event(InputEvent::MouseMove/MouseButton/Wheel/Keyboard/Ime)` 逐事件转发）；② 本仓 `tools/winit-smoke` 的 `DockRenderer`（surfman `SurfaceType::Widget` + 原生窗口句柄 + `present_bound_surface` 在 WSL2 Xvfb 与 Windows WGL 均实跑通过）与 `tools/shell-servo-smoke` 的 `CompositeTarget`（纹理 + FBO + `glBlitFramebuffer`）；③ CEF/Electron OSR 的通行架构（离屏渲染 → 合成 → present 到宿主窗口，输入事件由宿主按坐标转发）。据此把 `shell-launch` 从「离屏回读验证版」推进到「窗口里真正能看到、能点击/滚动/输入」：

- **上屏（`WindowPresenter`）**：用 winit 窗口句柄经 `connection.create_native_widget_from_window_handle` 创建 surfman `SurfaceType::Widget` 上下文；创建 800×600 RGBA8 画布纹理 + FBO。每帧 `present(buf)`：行翻转 → `glTexSubImage2D` → `glBlitFramebuffer(0,0,800,600 → 0,0,win_w,win_h, LINEAR)` 铺满窗口 → 从窗口默认帧缓冲 `glReadPixels` 统计 red/blue/bright（证明实际画到窗口上的像素）→ `present_bound_surface` swap。`WindowEvent::Resized` 走 `resize_bound_surface` 同步窗口物理尺寸；逻辑画布固定 800×600，输入坐标按 `win_w/800, win_h/600` 映射（1.5× DPI / 任意窗口尺寸均可）。日志 `presenter ready size=…`、`present frames=… size=WxH canvas=800x600 red=… blue=… bright=… total=…`（首帧与红/蓝存在性/尺寸变化时记一行）。
- **输入路由**：`CursorMoved` → `session.layout()` 命中窗格 + `PaneTransform::window_to_device`（三段式坐标 S1）→ `InputEvent::MouseMove`（离开旧窗格补 `MouseLeftViewport`）；`MouseInput` → 按下时 `ShellSession::focus(pane)`（同步各 WebView `set_focused`）+ `MouseButton Down/Up`；`MouseWheel` → `WheelEvent`（`LineDelta×76`/`DeltaLine` 或 `PixelDelta`）；Normal 模式键盘先走应用 chord（`Ctrl+L`/`Ctrl+Shift+*`/`Alt+*`），其余把 winit `Key` 映射为 servo `Key`/`Code`/`Modifiers` 发 `Keyboard Down/Up` 给聚焦 WebView；IME `Commit`/`Disabled` → `InputEvent::Ime`（窗口 `set_ime_allowed(true)`）。
- **文字 UI**：新增 `ab_glyph 0.2`（已在 lockfile 中，离线可用）+ 系统字体（Windows `consola.ttf`/`segoeui.ttf`/`arial.ttf`/`msyh.ttc`，Linux `DejaVuSans.ttf`/`NotoSansCJK`，可用 `SHELL_LAUNCH_FONT` 覆盖）；`UiFonts::draw_text` 把字形轮廓光栅化并 alpha 混合进 800×600 合成缓冲。顶部 18px 模式色条上绘制真实文字：Normal 显示 `NORMAL <url>`，Address/Find/Palette 显示输入框文本与提示，右侧 HUD `panes=… views=… frames=… focused=…`；命令面板展开 8 条结果（选中高亮）。
- **查找高亮**：`FIND_JS` 把当前命中文本节点用 `<mark id="__shellFindMark" style="background:#ffe600;color:#111">` 包裹（页面内真实高亮，下一次查找先还原旧 mark 再包裹新命中），`scrollIntoView({block:'center'})`；第二次求值读取 mark 的 `getBoundingClientRect()` 与 `scrollY`，日志 `find query="…" count=N index=K scrollY=Y rect=(x,y,w,h)`；CPU 叠加层再按 pane 偏移画半透明黄框。
- **Handoff Dock 自绘**：Dock 窗口同样接 `WindowPresenter::new(&dock_window, 360, 120)`，`draw_dock_canvas` 画深色背景 + 橙色左/顶条 + `HANDOFF DOCK` / `session: …` / 原因 / `[Enter] release auto-release Nms`；Dock 窗口 Enter 立即释放、Esc 走 `escape_to_external` 并释放；日志 `dock presenter ready size=… canvas=360x120`、`dock present size=360x120 canvas=360x120 highlight_pixels=2651 total_pixels=43200 bright=148`。

**WSL2 Xvfb 回归（普通模式 + MCP 模式各跑一次，均 `LAUNCH_REGRESSION_EXIT=0`）关键日志**：

```text
[shell-launch] presenter ready size=800x600 canvas=800x600
[shell-launch] present frames=1 size=800x600 canvas=800x600 red=0 blue=0 bright=466096 total=480000
[shell-launch] mouse wheel dy=-76 mode=DeltaLine pane=1 x=400 y=300
[shell-launch] page title="Scroll:76"
[shell-launch] mouse button=Primary action=Down pane=1 x=80 y=55
[shell-launch] page title="Typed:abc"
[shell-launch] find query="needle-item" count=3 index=0 scrollY=0 rect=(56,20,96,19)
[shell-launch] find query="needle-item" count=3 index=1 scrollY=949 rect=(82,290,96,19)
[shell-launch] composite views=2 panes=2 composited=2 pixels=480000 non_blank=480000 red=237428 blue=237286
[shell-launch] present frames=… size=800x600 canvas=800x600 red=237428 blue=237286 bright=… total=480000
[shell-launch] frames=… panes=2 views=2 focused=1 … find=needle-item=3 … present=… exit=0
[shell-launch] dock presenter ready size=360x120 canvas=360x120
[shell-launch] dock present size=360x120 canvas=360x120 highlight_pixels=2651 total_pixels=43200 bright=148 red=0 blue=0
```

**Windows 原生**：`example.com` → `presenter ready` + `present frames=1 size=800x600 canvas=800x600 bright=466188 total=480000`、`frames=1980 … complete=true title="Example Domain" present=204 exit=0`；红/蓝两窗格工作区 → `present frames=4 size=800x600 canvas=800x600 red=232800 blue=232800 bright=1067 total=480000`、`frames=2720 … panes=2 views=2 red=240000 blue=240000 present=276 exit=0`；窗口实拍见 `screenshots/03-shell-launch-windows-multipane.png`（左红右蓝两个窗格 + 顶栏 `NORMAL data:…` 文字 + 右侧 HUD `panes=2 views=2 frames=1130 focused=1`）。

**仍未做**：多窗格仍是每窗格独立 WebView + CPU 拼接回读（未做跨上下文 GPU 零拷贝合成/共享纹理）；窗口 `Resized` 只缩放画布（未按新尺寸重排平铺比例）；无标签页/书签/历史 UI；输入法只接了 Commit/Disabled（未接预编辑文本与候选框定位，自动化回归未覆盖 IME）；鼠标拖选文本/右键菜单/权限条未接；Windows 侧输入未自动化验证（Xvfb 回归覆盖）。

## 5. 风险

- **渲染接线**：`HeadlessTileContext` + `RenderingContext` 在离屏合成面渲染页面并回读；多窗格为**每窗格独立 WebView + CPU 拼接回读**（非 GPU 跨上下文 blit，`present()` 为空操作），主窗口经 `WindowPresenter`（widget surface + 纹理 blit）真正上屏；每窗格各自持有 surfman 上下文与 Servo 进程内渲染线程，窗格数增长时内存/上下文开销线性增加（恢复 3 窗格约 900MB+）。
- **文字 UI**：顶栏/查找/面板/Dock 已用 `ab_glyph` + 系统字体渲染真实文字；中文依赖系统 CJK 字体（Windows `msyh.ttc`、Linux NotoSansCJK，缺失时回退 `?`）；输入框只做单行、无光标闪烁/选区编辑。
- **输入法**：`Ctrl+L` 地址栏先只接受 ASCII 键盘输入；IME 走 `shell-ime` 的既有状态机（M2 之后再接）。
- **构建成本**：新 tool 会新增一份 winit/surfman 编译；WSL 复用 `/root/g0c/target-linux` 与 `/root/g0c/servo` 补丁源（`CARGO_TARGET_DIR=/root/g0c/target-linux cargo build --offline --config 'patch.crates-io.servo.path="/root/g0c/servo/components/servo"'`）。Windows 原生（M5）已打通：源码在 `D:/capy-build/g0-fork/servo`（v0.9.0 tarball + 全套 gate 补丁，与 WSL fork 一致），构建脚本 `C:\tmp\build-shell-launch-win.ps1`（vcvars64 + `CARGO_TARGET_DIR=D:/capy-build/servo-target` + `MOZJS_ARCHIVE=D:/capy-build/mozjs-archive/libmozjs-x86_64-pc-windows-msvc.tar.gz`），源码副本 `D:/capy-build/hs-win`（避开中文路径）；增量编译 shell-launch 约 10–20s，依赖/补丁变更时全量约 15–20 分钟。
- **窗口尺寸与 DPI**：逻辑合成画布固定 800×600，窗口用 `PhysicalSize::new(800, 600)` 创建；`WindowEvent::Resized` 交给 `WindowPresenter::resize`（surfman `resize_bound_surface`）同步窗口物理尺寸，`glBlitFramebuffer` 把 800×600 画布缩放到窗口物理尺寸（Windows 1.5× DPI 实测 `present size=800x600`，早期 WGL Generic surface resize 不同步的半屏问题已因改用 widget surface + 固定画布 blit 而消失）。窗口缩放不会重排平铺比例（仍按 800×600 逻辑坐标布局）。
