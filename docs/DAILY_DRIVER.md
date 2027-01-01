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

- **上屏（`WindowPresenter`）**：用 winit 窗口句柄经 `connection.create_native_widget_from_window_handle` 创建 surfman `SurfaceType::Widget` 上下文；创建 800×600 RGBA8 画布纹理 + FBO。每帧 `present(buf)`：行翻转 → `glTexSubImage2D` → `glBlitFramebuffer(0,0,800,600 → 0,0,win_w,win_h, LINEAR)` 铺满窗口 → 从窗口默认帧缓冲 `glReadPixels` 统计 red/blue/bright（证明实际画到窗口上的像素）→ `present_bound_surface` swap。`WindowEvent::Resized` 走 `resize_bound_surface` 同步窗口物理尺寸并重建画布纹理/FBO（§4.5 起逻辑画布=窗口物理像素、窗格按新尺寸重排；§4.4 当时为固定 800×600 画布 blit 缩放）。日志 `presenter ready size=…`、`present frames=… size=WxH canvas=WxH red=… blue=… bright=… total=…`（首帧与红/蓝存在性/尺寸变化时记一行）。
- **输入路由**：`CursorMoved` → `session.layout()` 命中窗格 + `PaneTransform::window_to_device`（三段式坐标 S1）→ `InputEvent::MouseMove`（离开旧窗格补 `MouseLeftViewport`）；`MouseInput` → 按下时 `ShellSession::focus(pane)`（同步各 WebView `set_focused`）+ `MouseButton Down/Up`；`MouseWheel` → `WheelEvent`（`LineDelta×76`/`DeltaLine` 或 `PixelDelta`）；Normal 模式键盘先走应用 chord（`Ctrl+L`/`Ctrl+Shift+*`/`Alt+*`），其余把 winit `Key` 映射为 servo `Key`/`Code`/`Modifiers` 发 `Keyboard Down/Up` 给聚焦 WebView；IME `Commit`/`Disabled` → `InputEvent::Ime`（窗口 `set_ime_allowed(true)`）。
- **文字 UI**：新增 `ab_glyph 0.2`（已在 lockfile 中，离线可用）+ 系统字体（Windows `consola.ttf`/`segoeui.ttf`/`arial.ttf`/`msyh.ttc`，Linux `DejaVuSans.ttf`/`NotoSansCJK`，可用 `SHELL_LAUNCH_FONT` 覆盖）；`UiFonts::draw_text` 把字形轮廓光栅化并 alpha 混合进 800×600 合成缓冲。顶部 18px 模式色条上绘制真实文字：Normal 显示 `NORMAL <url>`，Address/Find/Palette 显示输入框文本与提示，右侧 HUD `panes=… views=… frames=… focused=…`；命令面板展开结果列表（选中高亮；§4.5 起共 10 条命令，含 `cmd:back`/`cmd:forward`）。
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

**仍未做**：多窗格仍是每窗格独立 WebView + CPU 拼接回读（未做跨上下文 GPU 零拷贝合成/共享纹理）；窗口缩放重排与历史导航已在 §4.5 补上；无标签页/书签/历史 UI；输入法只接了 Commit/Disabled（未接预编辑文本与候选框定位，自动化回归未覆盖 IME）；鼠标拖选文本/右键菜单/权限条未接；Windows 侧输入未自动化验证（Xvfb 回归覆盖）。

## 4.5 动态画布 + 窗口缩放重排 + 历史/重载 + 悬停状态栏（2026-12-31 续）

**背景**：§4.4 的逻辑画布固定 800×600，窗口缩放只做 blit 缩放，窗格不会按新尺寸重排；也没有后退/前进/重载键位。本轮把 `shell-launch` 往日常浏览器入口再推一步：

- **动态画布**：`App` 新增 `canvas_w/canvas_h/ui_scale`（`resumed` 取 `window.scale_factor().clamp(1.0,3.0)`，日志 `ui scale=1.5 initial=800x600`）；`WindowEvent::Resized` 更新画布尺寸与 `session.window`，`WindowPresenter::resize` 重建纹理/FBO 并 `resize_bound_surface`（日志 `presenter resized physical=WxH canvas=WxH`），`sync_views()` 把每个窗格 `webview.resize` 到新平铺 rect（日志 `view resized pane=… size=WxH`）；`readback_composite`/`draw_ui_overlay`/输入坐标映射全部改用动态画布与 `ui_scale`（顶栏/面板/状态栏字号与高度按 `ui_scale` 缩放）。
- **缩放后重绘修复**：`HeadlessTileContext::resize` 原先调用 `resize_bound_surface`，对 surfman `SurfaceType::Generic` 在 WSL 报 `NoWidgetAttached`（上下文尺寸不变、旧帧被拉伸）、在 Windows 返回成功但不真正重绘（旧 400×600 内容留在左上角）。改为 `unbind_surface_from_context` → `destroy_surface` → 按新尺寸 `create_surface(Generic)` → `bind_surface_to_context` → `make_context_current` 重建离屏 surface，并让 `webview.resize` 驱动 Servo 的 `set_needs_repaint(Resize)`；缩放后现有页面会按新尺寸完整重绘（WSL 单页 1000×700 `non_blank=699311 red=699109`；Windows 两窗格 1478×994 `non_blank=1469132 red=734566 blue=734566`）。
- **历史后退/前进/重载**：`history_back()`/`history_forward()`/`reload_focused()` 调用聚焦 WebView 的 `can_go_back`/`go_back(1)`、`can_go_forward`/`go_forward(1)`、`reload()`，日志 `history back can=… pane=…`、`history forward can=… pane=…`、`reload pane=…`；Normal 模式新增 `Alt+Left`/`Alt+Right`/`Ctrl+R` chord，命令面板新增 `cmd:back`/`cmd:forward`（共 10 条命令）并把 `cmd:reload` 改走 `reload_focused()`；`step()` 检测聚焦 WebView `url()` 变化同步 `current_url`/pane.url（日志 `page url=…`）。
- **悬停状态栏**：聚焦 WebView `status_text()` 非空时，在合成缓冲底部绘制 16×`ui_scale` 高的深色条与链接 URL 文本。

**验证（WSL2 Xvfb 普通 + MCP 两模式均 `LAUNCH_REGRESSION_EXIT=0`）**：

```text
[shell-launch] ui scale=1.0 initial=800x600
[shell-launch] presenter resized physical=1000x700 canvas=1000x700
[shell-launch] view resized pane=1 size=1000x700
[shell-launch] present frames=215 size=1000x700 canvas=1000x700 red=0 blue=0 bright=679545 total=700000
[shell-launch] view resized pane=1 size=500x700
[shell-launch] composite views=2 panes=2 composited=2 pixels=700000 non_blank=… red=337970 blue=339886
[shell-launch] present frames=471 size=1000x700 canvas=1000x700 red=337970 blue=339886 bright=2152 total=700000
[shell-launch] history back can=true pane=1
[shell-launch] page url=http://127.0.0.1:8796/index.html
[shell-launch] history forward can=true pane=1
[shell-launch] page url=http://127.0.0.1:8796/red.html
[shell-launch] reload pane=1
[shell-launch] frames=… panes=2 views=2 focused=1 active_surfaces=2 pixels=700000 … present=… exit=0
```

手动脚本（`/tmp/manual-resize-repaint.log`）：红页 800×600 → `windowsize 1000 700` → `present … red=699109 total=700000`；`/tmp/manual-resize.log` 地址栏导航 index→red、`Alt+Left` 回 index、`Alt+Right` 回 red、`Ctrl+R` 重载 `exit=0`。

**Windows 原生（`MoveWindow` 实时缩放）**：两窗格工作区启动 → `presenter resized physical=1898x1115` → `800x600` → 红/蓝 `red=229200 blue=229200`；`MoveWindow(1000,700)`（1.5× DPI → 物理 1478×994）→ `presenter resized physical=1478x994 canvas=1478x994`、`view resized pane=1/2 size=739x994`、`present frames=41 size=1478x994 canvas=1478x994`、`frames=1520 … pixels=1469132 non_blank=1469132 red=734566 blue=734566 exit=0`；`example.com` 复跑 `presenter resized physical=1898x1115` → `800x600`、`frames=3011 … title="Example Domain" exit=0`。

**仍未做**：多窗格仍是每窗格独立 WebView + CPU 拼接回读（未做跨上下文 GPU 零拷贝合成/共享纹理）；无标签页/书签/历史 UI（只有键盘/命令面板后退前进）；输入法只接 Commit/Disabled（未接预编辑文本与候选框定位，回归未覆盖 IME）；鼠标拖选文本/右键菜单/权限条未接；Windows 侧键盘输入未自动化验证（Xvfb 回归覆盖）。

## 4.6 事件驱动空闲循环 + Ctrl+Q 退出（2026-12-31 续）

**背景**：§4.4–§4.5 的 `shell-launch` 每轮 `about_to_wait` 都 `request_redraw` 并以 `Poll` 空转，且 `NoopWaker` 让 Servo 无法唤醒事件循环；Windows 实测交互运行 8s 累计 CPU 9.39s（≈ 一个核心持续满载），日常挂着页面代价太高。

- **真实 waker**：`ServoBuilder::event_loop_waker` 换成 `WinitWaker(EventLoopProxy<ShellUserEvent>)`，`wake()` 发送 `ShellUserEvent::ServoWake`；MCP 线程在投递 `ShellEvent::AgentSuspended` 后也 `send_event(ShellUserEvent::McpEvent)` 唤醒主循环；事件循环改为 `EventLoop::<ShellUserEvent>::with_user_event().build()`。
- **交互模式按需合成**：未传 `--frames/--seconds` 时 `ControlFlow::Wait`（Handoff Dock 倒计时期间 `WaitUntil(deadline)`）；`App` 新增 `ui_dirty`（键盘/IME/鼠标按键/滚轮/焦点/缩放/模式切换/聚焦状态栏变化/MCP 事件）与 `last_status`，`step()` 仅在 `any_dirty || ui_dirty` 时 `readback_composite()`，返回是否合成；空闲且无 dock 上屏时 `about_to_wait` 休眠 4ms（X11/Xvfb 下 winit 对 Wait 仍会空转，休眠把主循环压到约 250Hz、CPU 约 6% 单核）。`--frames/--seconds` 测试模式保持原 `Poll` + 每 10 帧回读的节奏与日志。
- **Ctrl+Q 退出**：Normal 与文本输入模式 `Ctrl+Q` → `pending_quit` → `finish`（保存工作区、打印摘要 `key Ctrl+Q -> quit` / `exit=0`）；交互模式 `RedrawRequested` 也标记 `ui_dirty`，窗口遮挡/恢复后重绘。
- **回归**：`regression.sh` 新增交互模式阶段（无自动退出参数启动 → `xdotool key ctrl+q`）：`present frames=1 size=800x600 canvas=800x600`、`key Ctrl+Q -> quit`、`frames=[1-9]… complete=true title="Shell Launch Regression" … exit=0`；WSL2 普通 + MCP 两模式 `LAUNCH_REGRESSION_EXIT=0`。

**CPU 实测**：

| 场景 | 改前 | 改后 |
| --- | --- | --- |
| WSL2 Xvfb 交互空闲（主线程 3s 窗口 `/proc/<tid>/stat`） | 2.60s（≈85% 单核） | 0.18s（≈6% 单核） |
| Windows 原生交互 8s 累计 `TotalProcessorTime`（example.com） | 9.39s（auto-exit 轮询 11s 窗口） | 1.17s（`frames=22 present=7 exit=0`，窗口关闭触发 `CloseRequested`） |

Windows 交互日志：`present frames=1 size=800x600 canvas=800x600 bright=459873 total=480000`、`page title="Example Domain"`、`frames=22 fences_ok=21 gl_fences_ok=21 panes=1 views=1 focused=1 pixels=480000 non_blank=479564 complete=true title="Example Domain" exit=0`；auto-exit 回归复跑 `frames=2250 … present=232 exit=0`、红/蓝两窗格 `red=240000 blue=240000 exit=0`、`MoveWindow` 1478×994 `red=734566 blue=734566 exit=0` 均不受影响。

**仍未做**：多窗格仍是每窗格独立 WebView + CPU 拼接回读（未做跨上下文 GPU 零拷贝合成/共享纹理）；无标签页/书签/历史 UI（只有键盘/命令面板后退前进）；输入法只接 Commit/Disabled（未接预编辑文本与候选框定位，回归未覆盖 IME）；鼠标拖选文本/右键菜单/权限条未接；Windows 侧键盘输入未自动化验证（Xvfb 回归覆盖）。

## 4.7 IME 预编辑/候选框 + 右键菜单 + 剪贴板/拖选/链接 + Windows 输入自动化（2026-12-31 续）

- **IME 预编辑与候选框定位**：`Ime::Preedit(text, cursor)` 在 Normal 模式经 `ime_composition(prev, next)` 状态机（空→文本 = `CompositionState::Start`，文本→文本 = `Update`，文本→空 = `End`）转发 `InputEvent::Ime(ImeEvent::Composition(CompositionEvent { state, data }))` 给聚焦 WebView，日志 `ime preedit state=… text=… cursor=… pane=…`；`Ime::Commit` 在 Normal 模式转发 `ImeEvent::Commit`，在 Address/Find/Palette 模式插入自绘输入缓冲（`insert_ui_text`）并在顶栏文本后显示 `[preedit]`（`ime commit ui mode=address text=…`）。`LaunchDelegate::show_embedder_control(EmbedderControl::InputMethod)` 记录输入框区域（`ime control pane=1 type=Text position=(20,40,246,34) insertion=… text_len=… multiline=…`）；`step()` 的 `sync_controls()` 按平铺窗格原点映射为窗口坐标并调用 `window.set_ime_cursor_area`（日志 `ime cursor area x=20 y=40 w=246 h=34`；文本模式定位到顶栏 `x=8 y=6 w=400 h=20`），`hide_embedder_control` 清理并记 `ime cursor area cleared`。单测 `ime_composition_state_machine` 覆盖状态机；Windows 原生自动化验证了真实 Windows IME 事件（键入触发 `ime preedit state=Start/Update/End`、地址栏 `ime commit ui mode=address text="http://127.0.0.1:8789/red.html"`）。
- **右键菜单**：`LaunchDelegate::show_embedder_control(EmbedderControl::ContextMenu)` 把 Servo 提供的菜单对象存入窗格控制槽（`context menu request pane=1 position=(400,300,0,0) items=8`）；`sync_controls()` 提取菜单项与动作、按窗格原点定位并记录 `context menu open pane=1 items=7 labels=["Cut", "Copy", "Paste", "Select All", "Back", "Forward", "Reload"] x=400 y=300`；`draw_ui_overlay` 绘制菜单背景/选中高亮/禁用项，`on_key`（Up/Down/Enter/Esc）与 `handle_mouse_button`（命中 `context_menu_rects`）驱动 `ContextMenu::select(action)`（`context menu select pane=1 action=Copy`）或 `dismiss()`（`context menu dismiss pane=1`）。
- **剪贴板**：新增直接依赖 `arboard = "3"`（`Cargo.lock` 已有 3.7.0）；`ShellClipboard` 实现 `ClipboardDelegate`（arboard 系统剪贴板 + 内存回退），日志 `clipboard set/get/clear text_len=…`；页面 `Ctrl+C/V/X/A` 经 Servo 默认快捷键走该 delegate；自绘 Address/Find/Palette 支持 `Ctrl+C/X/V`（`ui clipboard copy/cut/paste`）。拖选文本由 `MouseButton Down` + `MouseMove`（buttons 由 Servo Constellation 跟踪）+ `Up` 完成；链接点击由 `MouseButton` 事件驱动页面导航（回归 `page title="Red Pane"` → `Alt+Left` 返回）。
- **Windows 输入自动化**：`tools/shell-launch/win-input-test.ps1`（UTF-8 BOM，`SetProcessDPIAware` 后 `ClientToScreen` + `SetCursorPos` + `mouse_event` + `keybd_event`/`VkKeyScan` 输入 ASCII；本地 `python -m http.server` 托管 `win-input-page/`）在 Windows 原生实跑：拖选 `#sel` → `Ctrl+C`（`clipboard set text_len=18`）→ 点击输入框（`ime control pane=1 type=Text position=(20,40,246,34)`、`ime cursor area x=20 y=40 w=246 h=34`）→ `Ctrl+V`（`clipboard get text_len=18`、`page title="Typed:lect-me-text more"`）→ 右键（`context menu open pane=1 items=7 … x=400 y=300`）→ `Esc`（`context menu dismiss pane=1`）→ `Ctrl+L` 输入 URL（`ime commit ui mode=address text="http://127.0.0.1:8789/red.html"`）→ Enter 提交（`address submit raw="http://127.0.0.1:8789/red.html"`、`page title="Red Page"`）→ `Alt+Left`（`history back can=true`）→ `Ctrl+Q`（`exit=0`）。
- **单测与回归**：`cargo test --offline --bin shell-launch` → 2 passed（`ime_composition_state_machine`、`normalize_url_rules`）；`regression.sh` 增补断言（`ime control pane=1 type=Text position=(20,40,246,34)`、`ime cursor area x=20 y=40 w=246 h=34`、`clipboard set/get text_len=15`、`context menu open pane=1 items=7 labels=[…]`、`context menu dismiss pane=1`、`page title="Red Pane"`），WSL2 普通 + MCP 两模式 `LAUNCH_REGRESSION_EXIT=0`（`--seconds 34`）。

**仍未做**：多窗格仍是每窗格独立 WebView + CPU 拼接回读（未做跨上下文 GPU 零拷贝合成/共享纹理）；无标签页/书签/历史 UI（只有键盘/命令面板后退前进）；`<select>`/`<input type=file|color>`/`alert()`/tooltip 等其它 embedder control 仍忽略；右键菜单为 Servo 英文标签；IME 候选框仅调用 `set_ime_cursor_area`（未自绘候选窗，真实中文 IME 需人工验证）；鼠标拖选在极小字号/行首边缘命中较苛刻。

## 4.8 GPU 合成（共享 GL 上下文 + 窗格 FBO 纹理 blit + 透明 UI 叠加层）（2026-12-31 续）

**背景**：§4.2 起多窗格一直是「每窗格独立 `HeadlessTileContext`（独立 surfman device/context + Generic surface）→ 每帧逐窗格 `glReadPixels` 回读 → CPU 拼接 800×600/动态画布 → 整幅 `glTexSubImage2D` 上传 → `glBlitFramebuffer` 上屏」。CPU 拼接与多次回读/上传随窗格数线性增长。本轮改为单一共享 GL 上下文内完成全部合成：

- **`SharedGl`**：在窗口 widget surface 上创建唯一 surfman 设备/上下文（Linux 用 `surfman::x11::*` 类型别名，Windows 用 WGL 默认类型），持有 `gleam::gl::Gl`、`glow::Context` 与 `GLApi`；`resize_surface`/`present_surface` 封装 widget surface 的 `resize_bound_surface`/`present_bound_surface`。
- **`GpuPaneContext`**（替代 `HeadlessTileContext`）：共享 `SharedGl` + 自有 RGBA8 纹理/FBO（`create_color_target` 校验 FBO 完整）；`prepare_for_rendering` 绑定自身 FBO 并 `glViewport(0,0,w,h)`，Servo 直接渲染进窗格纹理；`resize` 删除旧 FBO/纹理并按新尺寸重建（`webview.resize` 触发 Servo `set_needs_repaint(Resize)`）；`connection()/adapter()` 返回 `None`（仅影响 WebGL external image，其余渲染/输入/查找/菜单/Dock 不受影响）。
- **`GpuPresenter`**：`present(panes, ui_buf)` 在共享上下文内：绑定窗口默认帧缓冲（0）→ 清屏 → 对每个窗格 `glBindFramebuffer(READ, pane_fbo)` + `glBindFramebuffer(DRAW, 0)` + `glBlitFramebuffer(0,0,pw,ph → 目标窗格 rect，Y 翻转映射)`（线性过滤）→ 透明 UI 缓冲 `ui_buf` 行翻转后 `glTexSubImage2D` 到 `ui_tex` → 用 GLSL 着色器（GL `#version 150` / GLES `#version 300 es`，全屏 quad VAO/VBO）以 `GL_BLEND(SRC_ALPHA, ONE_MINUS_SRC_ALPHA)` 叠加 → 回读窗口帧缓冲仅统计 `red/blue/bright/non_blank`（用于 `composite`/`present` 日志与回归断言）→ `present_bound_surface` swap。`resize` 同步 `resize_bound_surface` 与 `ui_tex`/`flip` 重建。
- **UI 叠加层透明化**：`fill_rect`/`UiFonts::draw_text` 改为 `blend_over` 标准 source-over 合成（dst alpha=255 时与原公式完全一致，兼容 Dock 不透明画布；透明底上正确产生 alpha 供 GL 混合）；`readback_composite` 每帧生成全透明 `ui_buf` 调用 `draw_ui_overlay`（顶栏/HUD/查找框/状态栏/命令面板/右键菜单），不再持有不透明 CPU 合成缓冲。
- **Dock 保持原 `WindowPresenter`（CPU 画布 360×120）**，只删除其未用的 `resize`/`canvas_size`。

**验证（WSL2 Xvfb 普通 + MCP 两模式均 `LAUNCH_REGRESSION_EXIT=0`）**：

```text
[shell-launch] composite views=2 panes=2 composited=2 pixels=700000 non_blank=700000 red=337970 blue=339886
[shell-launch] present frames=1237 size=1000x700 canvas=1000x700 red=337970 blue=339886 bright=2151 total=700000
[shell-launch] composite views=2 panes=2 composited=2 pixels=700000 non_blank=700000 red=162970 blue=339886
[shell-launch] frames=… panes=2 views=2 focused=1 active_surfaces=2 pixels=700000 non_blank=698386 red=0 blue=340307 complete=true … exit=0
```

单页缩放重绘（`/tmp/manual-resize-repaint.log`）：`presenter resized physical=1000x700 canvas=1000x700` → `view resized pane=1 size=1000x700` → 最终 `pixels=700000 non_blank=699311 red=681109 complete=true exit=0`（红页 + 顶栏；缩放后首帧窗口帧缓冲回读可能短暂为旧尺寸/过渡内容，下一帧起完整正确）。

**Windows 原生（GPU 合成）**：`example.com` → `frames=4210 fences_ok=4211 gl_fences_ok=4211 pixels=480000 non_blank=479564 complete=true title="Example Domain" exit=0`；红/蓝两窗格工作区 → `composite views=2 panes=2 composited=2 pixels=480000 red=229200 blue=229200`、`frames=3420 … present=346 exit=0`；`MoveWindow` 实时缩放 1478×994 → `presenter resized physical=1478x994 canvas=1478x994`、`view resized pane=1/2 size=739x994`、最终 `pixels=1469132 non_blank=1469132 red=714613 blue=714613 exit=0`；`win-input-test.ps1` 全流程 `exit=0`（`present frames=68 … red=457718`、`history back can=true`）；交互空闲 8s 累计 CPU 0.5s（`CloseMainWindow` 触发 `CloseRequested`、`frames=22 … exit=0`）；`cargo test --offline --bin shell-launch` 2 passed。

**仍未做**：无标签页/书签/历史 UI（只有键盘/命令面板后退前进）；`<select>`/`<input type=file|color>`/`alert()`/tooltip 等其它 embedder control 仍忽略；右键菜单为 Servo 英文标签；IME 候选框仅调用 `set_ime_cursor_area`（未自绘候选窗，真实中文 IME 需人工验证）；WebGL external image 因 `connection()/adapter()` 返回 `None` 不可用；窗口缩放后首帧回读可能为过渡帧（下一帧正确）；统计仍每帧回读窗口帧缓冲（未做零回读统计）。

## 4.9 embedder controls + 历史/书签/标签页 + browse-graph 联动 + fork 0006（2026-12-31 续）

**背景**：§4.8 的「仍未做」里列着 `<select>`/`<input type=file|color>`/`alert()`/tooltip 等 embedder control 仍被忽略、无标签页/书签/历史 UI。本轮补齐日常入口的这三块，并接上 `browse-graph` 的 Spool → ingest → 图谱搜索闭环。

### 4.9.1 embedder controls（自绘叠加层）

- `LaunchDelegate::show_embedder_control` 处理 Servo `EmbedderControl` 全部 7 个变体（`SelectElement` 单选/多选、`ServoColorPicker`、`ServoFilePicker`、`ServoSimpleDialog`（Alert/Confirm/Prompt）、`ServoInputMethod`、`ContextMenu`、`Tooltip`），各自存入 `PaneControls` 的槽位并记录日志（`select control pane=… position=(…) options=N multiple=…`、`color picker control pane=… color=#rrggbb`、`file picker control pane=… multiple=… directory=… filters=[…] current=0`、`dialog control pane=… kind=Alert|Confirm|Prompt message="…"`、`tooltip control pane=… text="…"`）；`hide_embedder_control` 清槽。
- `sync_controls` → `poll_controls` 把控件转成 `App::overlay: Option<Overlay>`（`SelectOverlay`/`ColorOverlay`/`DialogOverlay`/`FileOverlay`），状态机复用 `crates/shell-widgets`（`SelectPopup`/`ColorPicker`/`SimpleDialog`/`FilePicker`/`Tooltip`）；`on_key`/`handle_mouse_button` 顶部优先拦截 overlay；`draw_ui_overlay` 自绘下拉列表（高亮 + 禁用项灰显）、16 色调色板（`COLOR_PALETTE` + `[Select]`/`[Dismiss]`）、对话框（`ALERT/CONFIRM/PROMPT` + `[OK]`/`[Cancel]`）、文件路径输入框、tooltip（跟随 img 位置）与 IME 预编辑浮层（`ime_preedit` 非空时在 `ime_area_last` 下方画 `[preedit]`）。
- 提交语义：select 传扁平化 option id（`ids=[1]` 对应 Servo `list_of_options().enumerate()`；多选 `Space` 切换 + `Enter` 提交）；color `Enter` → `select(Some("#rrggbb"))` + `submit()`，`Esc` → `select(None)` + `submit()`；confirm/alert `Enter` → `confirm()`、`Esc` → `dismiss()`；prompt 先 `set_current_value` 再 `confirm()`；file 输入 `;` 分隔路径 `Enter` → `select(&paths)` + `submit()`、`Esc` → `dismiss()`；tooltip 悬停显示、移开 `hide_control`。
- **Windows 系统输入法修正**：overlay 激活时 `window.set_ime_allowed(false)`（日志 `ime allowed=false/true`），并在 `Ime::Commit` 时兜底把文本写入 overlay 输入（`ime commit overlay text=…`）——修复 Windows 下系统拼音输入法吞掉 overlay 的 `Enter`（被用于提交预编辑）并把键入字母组合成中文的问题；overlay 关闭后恢复 `set_ime_allowed(true)`，地址栏/查找/面板等文本 UI 模式继续走 `Ime::Preedit`/`Ime::Commit`（`ime preedit ui text=…` / `ime commit ui mode=address text=…`）。
- **Servo v0.9.0 fork bug（`0006`）**：`<select>` 点击后 Servo `HTMLSelectElement::handle_event` 用 `*event.upcast::<Event>().type_() != *"blur"` 判断，`show_menu` 之后紧跟的 focus 事件立刻 `hide_control`，下拉控件闪现即消失、点击 `<select>` 毫无反应；上游 `servo/servo` main 已改为 `== *"blur"`（经 `raw.githubusercontent.com` 核对），fork 同步改为 `== "blur"` 并新增 `servo-core/fork/0006-gate3-select-hide-control-on-blur.patch`（WSL `/root/g0c/servo` 与 Windows `D:/capy-build/g0-fork/servo` 均已应用；`servo-core` 的 `wpt-smoke.yml`/`b14-macos-servo-bridge.yml`/`fork/build-servoshell-linux.sh` 补丁链已加入 `0006`）。
- 备注：Servo 的 `EmbedderControl::Tooltip` 只由 `<img alt>` 悬停触发（`title` 属性不触发，`document_event_handler.rs` 仅处理 alt）；`<input type=color>` 的选择响应只 `set_value`、不派发 `change` 事件（回归用 probe 按钮读 `input.value` 验证）。

**WSL2 手动 E2E（`/tmp/manual-controls-test.log`，Xvfb `:97`，端口 8795）**：

```text
select open pane=1 options=4 selected=0 multiple=false labels=["Alpha", "Beta", "Gamma", "Delta"]
select submit pane=1 ids=[1] index=1 label="Beta"        → page title="Select:beta"
color picker submit pane=1 value=#00ff00 rgb=(0,255,0)
file picker submit pane=1 … paths=["/tmp/shell-launch-upload.txt"] → page title="File:shell-launch-upload.txt"
dialog confirm pane=1 kind=Alert value=""                → page title="AlertDone"
dialog dismiss pane=1 kind=Confirm                       → page title="Confirm:false"
dialog confirm pane=1 kind=Confirm value=""              → page title="Confirm:true"
dialog confirm pane=1 kind=Prompt value="defx"           → page title="Prompt:defx"
tooltip control pane=1 text="tip-text" → tooltip show pane=1 text="tip-text" x=330 y=203 → tooltip hide pane=1
```

### 4.9.2 历史 / 书签 / 标签页

- CLI 新增 `--history PATH`/`--bookmarks PATH`（缺省由 `--workspace` 派生 `<ws>.history.json`/`<ws>.bookmarks.json`）；`HistoryEntry`/`Bookmark`/`TabState{title, urls: Vec<(PaneId, String)>, focused}`；`filter_history` 倒序最多 8 条、大小写不敏感匹配 url/title，`filter_bookmarks` 同理。
- 快捷键：`Ctrl+H` 历史面板、`Ctrl+B` 书签面板、`Ctrl+D` 切换书签、`Ctrl+T` 新标签、`Ctrl+Tab`/`Ctrl+Shift+Tab` 切换、`Ctrl+W` 关闭（仅剩一个标签时忽略）；命令面板扩到 17 命令（新增 `cmd:history`/`cmd:bookmarks`/`cmd:new-tab`/`cmd:next-tab`/`cmd:bookmark-add`/`cmd:graph-search`/`cmd:graph-ingest`）；HUD 增加 `tab={}/{}`。
- `pending_nav`（`Option<(PaneId, String, Instant)>`，900ms）：`navigate()`/`load_tab()` 设置，`step()` 在窗口期内跳过 URL/标题同步，避免切标签/导航瞬间的旧 URL/旧标题写进历史与标签标题；`record_visit` 每帧按 `last.url` 去重记录，标题由 `update_titles` 回填。
- 日志：`history open entries=N`、`history select url=…`、`history cancel`、`history add url=… title="…" count=N`、`history title url=… title="…"`、`bookmarks open entries=N`、`bookmark add/remove/select`、`bookmarks cancel`、`tab init index=1/1 panes=1 focused=1`、`tab title index=… title="…"`、`tab new index=2/2 … urls=[…]`、`tab switch index=… urls=[…]`、`tab close index=…`、`tab closed title="…" remaining=N`、`history saved path=… count=N`、`bookmarks saved path=… count=N`。
- WSL2 手动 E2E（`/tmp/manual-history-tabs-test.log`，Xvfb `:96`，端口 8794）：书签添加/面板选择、历史面板 Down+Enter 选 red、标签新建→导航 blue→切回 red→切回 blue→关闭回 red、退出保存文件（history 8 条 / bookmarks 2 条）。

### 4.9.3 browse-graph 联动（Spool → ingest → 图谱搜索）

- CLI 新增 `--graph-spool DIR`、`--graph-stream ID`（默认 `shell-launch`）、`--graph-root DIR`、`--bg-cli PATH`；新增直接依赖 `crc32fast = "1"`、`sha2 = "0.10"`。
- `SpoolWriter`：`open` 扫描 `<dir>/<stream>/*.jsonl` 取最大 epoch/seq → 新 epoch = max_epoch+1、seq 继续递增，段文件 `<first_seq:010>.jsonl`；`next_node_id()` = `n-{epoch:04}-{seq+1:06}`；`write_visit(body)` 用 `canonical_json`（显式递归按键排序，因依赖树启用 `serde_json/preserve_order`）算 `crc32`（8 位小写 hex），写 Envelope `{stream_id, producer_epoch, event_seq, kind:"visit", crc32, body}`；日志 `graph spool ready dir=… stream=… epoch=1 next_seq=1`。
- 访问上报：`record_visit` 新增历史条目且配置了 spool 时设 `pending_visit`（`parent = last_node_id`、`edge_type = next_edge_type.take()` 默认 `LINK_CLICK`，历史/书签/图谱命中打开为 `REOPEN_FROM_GRAPH`）；`step()` 末尾在页面 `complete` 且标题非空后 `eval_js` 取 `document.body.innerText.slice(0, 4000)`，写 body（`node_id/url/title/text/semantic_hash:"sha256:…"/actor:"human"/lease_epoch:1` + 可选 `parent/edge_type`），成功后 `last_node_id = node_id`，日志 `graph spool visit stream=shell-launch epoch=1 seq=1 node=n-0001-000001 url=… title="…" text_len=45 parent=none edge=LINK_CLICK`。
- Ingest：`run_graph_ingest()` 调 `bg-cli --root <root> ingest <spool>`（`Ctrl+G` 打开面板前与 `finish()` 各一次），日志 `graph ingest status=Some(0) output="ingest: events=… visits=… crc_fail=0 … → ledger_seq=…"`；未配置时 `graph ingest skipped no bg-cli/graph-root/graph-spool`。
- 搜索面板：`Ctrl+G` → `InputMode::Graph(q)`；首次 `Enter`（或查询变化/无命中）执行 `bg-cli --root <root> search --json --limit 8 <q>`，解析 JSON 数组为 `GraphHit{node_id,title,url,snippet}`（`graph search query="needle" hits=N`、`graph hit index=… node=… title="…" url=… snippet="…"`）；↑↓ 选择，再 `Enter` 打开命中（`graph select url=…` → `navigate` + `REOPEN_FROM_GRAPH` 边）；`Esc` → `graph cancel`；无 `bg-cli` → `graph search unavailable no bg-cli`。

**WSL2 手动 E2E（`/tmp/manual-graph-test.log`，Xvfb `:95`，端口 8793，`/root/g3/bin/bg-cli`）**：

```text
graph spool visit stream=shell-launch epoch=1 seq=1 node=n-0001-000001 url=http://127.0.0.1:8793/index.html title="Index Page" text_len=45 parent=none edge=LINK_CLICK
graph spool visit … seq=2 … parent=n-0001-000001 edge=LINK_CLICK
graph ingest status=Some(0) output="ingest: events=2 visits=2 … edges=1 … crc_fail=0 … → ledger_seq=3"
graph search query="needle" hits=1 → graph hit index=0 node=n-0001-000001 title="Index Page" …
graph select url=http://127.0.0.1:8793/index.html → graph spool visit … seq=3 … parent=n-0001-000002 edge=REOPEN_FROM_GRAPH
退出 ingest: events=1 visits=1 … skipped_acked=2 → ledger_seq=5；bg-cli stats: nodes=3 edges=2 gaps=0 ledger_seq=5
```

### 4.9.4 回归与单测

- `tools/shell-launch/regression.sh`：`--seconds 62`；页面新增 `<select id="sel2">`（Alpha/Beta/Gamma(disabled)）、`<input id=color type=color value=#ff0000>`、`<input id=file type=file>`、alert/confirm/prompt 按钮、`<img id=tip alt="tip-text">`、probe 按钮；新增步骤 select（Down+Enter）、color（Right+Enter → probe）、file（键入路径+Enter）、alert（Enter）、confirm（Esc → Enter）、prompt（键入 z + Enter）、tooltip（悬停→移开）、`Ctrl+R` 恢复标题、`Ctrl+D` 书签、导航 red、`Ctrl+D`、`Ctrl+B`+Enter、`Ctrl+H`+Down+Enter、`Ctrl+T`+导航 blue、`Ctrl+Tab`、`Ctrl+Shift+Tab`、`Ctrl+W`；`SHELL_LAUNCH_BG_CLI` 设置时追加 `Ctrl+G` + `needle` + Enter + Enter，断言 `graph spool ready/visit/ingest/search/hit/select` + `edge=REOPEN_FROM_GRAPH`，最后跑 `bg-cli stats` 与 `bg-cli search --json needle`。
- WSL2 普通 + MCP（含图谱）两模式 `LAUNCH_REGRESSION_EXIT=0`；图谱 `PASS: graph stats (nodes=17 edges=16 gaps=0 provenance=0 purged=0 ledger_seq=33)`、`PASS: graph search json`。
- `cargo test --offline --bin shell-launch`：5 passed（新增 `select_options_flatten_and_color_hex`、`history_and_bookmark_filtering`、`spool_writer_envelope_and_crc`，后者断言 `canonical_json` 键排序与 sha256 已知值）。

**Windows 原生（`shell-launch.exe` 重建后，`win-input-test.ps1` 扩展）**：`win-input-page/index.html` 新增 select/color/file/alert/confirm/prompt/img tip/probe，新增 `blue.html`；前段保留系统 IME 键入（`ime preedit ui text="http://…"` → `ime commit ui mode=address text="http://127.0.0.1:8789/red.html"`），后段 `ImmAssociateContext(hwnd, 0)` 解除输入法关联以确定性注入原始按键。全流程 `exit=0`：

```text
select open pane=1 options=3 selected=0 multiple=false labels=["Alpha", "Beta", "Gamma"]
ime allowed=false → select submit pane=1 ids=[1] index=1 label="Beta" → ime allowed=true → page title="Select:beta"
color picker submit pane=1 value=#00ff00 rgb=(0,255,0) → page title="Probe:#00ff00"
file picker submit pane=1 multiple=false directory=false paths=["C:/tmp/win-upload.txt"] → page title="File:win-upload.txt"
dialog confirm pane=1 kind=Alert value="" → page title="AlertDone"
dialog dismiss pane=1 kind=Confirm → page title="Confirm:false"；dialog confirm pane=1 kind=Confirm value="" → page title="Confirm:true"
dialog confirm pane=1 kind=Prompt value="dz" → page title="Prompt:dz"
tooltip show pane=1 text="tip-text" → tooltip hide pane=1
bookmark add url=…/index.html count=1 → bookmark add url=…/red.html count=2 → bookmarks open entries=2 → bookmark select url=…/index.html
history open entries=5 → history select url=…/red.html
tab new index=2/2 title="New Tab" focused=1 urls=["about:blank"] → 地址栏 blue → tab switch index=1/2 title="Red Page" → tab switch index=2/2 title="Blue Page" → tab close index=1/1 title="Red Page" → tab closed title="Blue Page" remaining=1
frames=1035 … title="Red Page" url=http://127.0.0.1:8789/red.html present=253 exit=0
```

**CI / 发布（`v1.3.2`）**：`release.yml` 的 `build-linux-shell-launch` job 在 run `52984885609` 成功构建 Linux `shell-launch`（`human-shell-x86_64-unknown-linux-gnu.tar.gz` 50781483 B，SHA256 `d392e120…`）；要点：servo 克隆必须放在 human-shell 工作区之外（`$RUNNER_TEMP/servo-build`），否则 cargo 会把 `servo/components/servo` 当作本仓 workspace 成员、继承 human-shell 根 manifest 的 `[workspace.package]`（无 `rust-version`）而 manifest 解析失败（首次 run `52982734327` 即此原因，WSL 本地以嵌套/非嵌套克隆复现确认）；`shell-launch.exe`（188578304 B，SHA256 `C12C5B72…ACAB4`）经 API 上传到 `v1.3.2` Release（asset id 978712937，下载 HTTP 206 `MZ`）。

## 4.10 地址栏补全 / 页面缩放 / 另存页面 + fork 0008/0009/0010 + win-input 加固（2027-01-01）

### 4.10.1 `shell-launch` 新功能（item 1）

- **地址栏自动补全**：`AddressSuggestion { url, title, source }` + `address_suggestions(history, bookmarks, query)`：query 为空返回空；书签倒序优先、再历史倒序；按 URL 去重；跳过 `about:blank`；最多 8 条。`Ctrl+L` 打开后 `panel_selected = usize::MAX` 表示「未选中」；`↑`/`↓` 循环选择（从 0 / len-1 起），Backspace/字符输入重置为未选中；Enter 有选中建议时导航并记 `address select url=… source=history|bookmark index=…`，否则保持 `address submit raw="…"` 原行为。顶栏 `ADDR: <query>` 下绘制建议列表（行高 18×scale，选中高亮）。
- **页面缩放**：`zoom_focused(factor)` / `zoom_reset()` 调原生 `WebView::set_page_zoom`，clamp 0.5–2.5，仅作用于焦点窗格；`Ctrl+=` ×1.1、`Ctrl+-` ÷1.1、`Ctrl+0` 复位；命令面板新增 `cmd:zoom-in` / `cmd:zoom-out` / `cmd:zoom-reset`（17 → 21 命令）。日志 `zoom factor=1.10 pane=1` / `zoom factor=0.91 pane=1` / `zoom factor=1.00 pane=1`。
- **另存页面**：`Ctrl+S`（`cmd:save-page`）对焦点窗格 `eval_js("document.documentElement ? document.documentElement.outerHTML : ''", 1500)`，写到 `--workspace` 所在目录（无 workspace 时当前目录）的 `page-<ms>.html`；日志 `page saved path=… bytes=…` / `page save skipped empty` / `page save failed …`。只保存 HTML 文本，不含子资源。
- **测试**：`cargo test --offline --bin shell-launch` → **6 passed**（新增 `address_suggestions_priority_and_dedupe`）；`regression.sh` 新增缩放/另存/地址栏建议步骤与断言（主运行 `--seconds 62 → 78`，否则新增步骤把 Ctrl+G 图谱搜索挤出运行窗口），WSL2 普通与 MCP 两模式 `LAUNCH_REGRESSION_EXIT=0`（`PASS: zoom factor=1.10/0.91/1.00`、`PASS(re): page saved path=.* bytes=[1-9][0-9]*`、`PASS(re): address select url=http://127.0.0.1:…/red.html source=history index=0`）。

### 4.10.2 稳定性第二阶段：fork `0008`（消息循环按存活堆 + 8 MiB 回收）

- `ScriptThread::handle_messages` 在 documents GC checkpoint 之后、渲染更新之前：读 `JSGC_BYTES`，`gc_threshold = LAST_GC_LIVE_BYTES + 8 MiB`（下限 8 MiB），超过则 `JS_GC(cx, GCReason::API)` 并把 GC 后 `JSGC_BYTES` 写回 thread-local `LAST_GC_LIVE_BYTES`。0007 只在管线退出时回收；0008 覆盖长时存活单页（不导航、持续分配）。
- **WSL A/B（`servoshell.pre-0010` = 0007 vs `servoshell` = 0008+0009+0010，`--headless` 60 s，1 s 采 `/proc/<pid>/status`）**：
  - DOM+字符串分配页（每 50 ms 400 ×（1 KiB 字符串 + 对象 + 游离 `<div>`））：0007 峰值 385.6 MB、55 s 时 378 MB 仍在爬升；0008 峰值 364.8 MB、55 s 时 331.7 MB（锯齿 331–365 MB 有界）。
  - 纯 JS 垃圾页（每 50 ms 1500 × 1 KiB 字符串+对象，90 s）：两者都稳定在 ~440–470 MB（0007 峰值 468.7 MB / 0008 468.1 MB）——纯 JS 堆本来就由 SpiderMonkey 自己的 ~37 MiB 阈值兜住，RSS 主体是渲染/布局基线，0008 在这类页面不改变平台期。
- **Windows 长时无输入注入观测（新 `shell-launch.exe`，含 0008+0009+0010 + item 1；`--frames 5 --seconds 300`，同一分配页，每 1 s 采 `WorkingSet64`/`PrivateMemorySize64`）**：297 个采样，锯齿在 **222.4–291.7 MB**（峰值 291.7 MB，末次 287.2 MB @ t=296 s），5 分钟无单调增长，页面跑了 4782 tick（约 2 GB 垃圾）、`frames=221860 present=22191 exit=0`。
- **导航探针回归**：`servo-bridge` 重建含 0008–0010 后重跑 `PROBE_N=1500` 导航（见 `servo-core/gate3/探针清单.md`）。

### 4.10.3 `win-input-test.ps1` 确定性加固（item 3）

- 新增 P/Invoke：`SetWindowPos`、`BringWindowToTop`、`GetForegroundWindow`、`GetWindowThreadProcessId`、`GetCurrentThreadId`、`AttachThreadInput`、`LoadKeyboardLayout`、`PostMessage`。
- `FocusWindow`：`ShowWindow` + `BringWindowToTop` + `AttachThreadInput` + `SetForegroundWindow` + `SetWindowPos(HWND_TOPMOST, SWP_NOMOVE|SWP_NOSIZE)`，返回 `GetForegroundWindow() -eq $w`。
- `EnsureFocus <step>`：每个输入步骤前校验前台窗口是否就是被测窗口，否则最多重试 5 次 `FocusWindow`，仍失败 `AbortRun`（打印 `ABORT focus lost at step: …`，杀进程，退出码 2）——**绝不把按键/鼠标事件发给别的窗口**。
- 窗口固定几何：`SetWindowPos($h, -1, 40, 40, 800, 600, SWP_SHOWWINDOW)`（物理像素 800×600）。
- 地址栏键入前 `LoadKeyboardLayout('00000409', 1)` + `PostMessage($h, WM_INPUTLANGCHANGEREQUEST, 0, hkl)` 切 en-US 布局，并 `ImmAssociateContext($h, 0)` 解除中文 IME 关联（Servo 打开地址栏会 `set_ime_allowed(true)` 重新关联系统输入法）。
- 结尾日志断言 20 项（`ime control`、`ime cursor`、`clipboard set/get`、`context menu open`、`page title="Red Pane"`、`address submit`、`select submit`、`color picker submit`、`file picker submit`、`dialog open`×3、`tooltip show`、`bookmarks open`、`history open`、`tab new/switch/closed`、`page title="Blue Pane"`），缺失 `ASSERT_FAIL missing: …` 退出 1，全部通过 `ASSERT_OK checks=20` 退出 0。
- **窗口发现修正**：实跑发现 `Process.MainWindowHandle` 会取到 winit 的隐藏事件目标窗口（class `Winit Thread Event Target`，RECT 0,0,15,15），`SetWindowPos`/`SetForegroundWindow` 和输入全作用在这个空窗口上（应用日志停在页面加载后的 5 帧）；新增 `Native.FindAppWindow(pid)`（`EnumWindows` + PID + `IsWindowVisible` + 尺寸 ≥200×150 + class 不含 `Event Target`），`AbortRun` 打印前台窗口 class/title 与 `app_exited`。
- **实跑结果**：一次全流程跑完（19 个 STEP 全执行，`frames=729 … exit=0`，`ASSERT_FAIL missing: navigate red, navigate blue`——断言字符串误写为 WSL 回归页的 `Red Pane`/`Blue Pane`，win-input 页面实际是 `Red Page`/`Blue Page`，已修正）；另一次跑到 tabs 步骤时应用被关闭，`EnsureFocus` 在 `ctrl+q` 步骤检测到前台已变成 `Chrome_WidgetWin_1`（Capy 窗口）且 `app_exited=True` → `ABORT focus lost at step: ctrl+q` 退出 2，没有把 Ctrl+Q 发给其他窗口（守卫按设计生效）。因桌面活动干扰，尚未取得干净的 `ASSERT_OK checks=20` 记录。
- **干净实跑（2027-01-01，自主推进）**：修正断言后一次跑完：**`ASSERT_OK checks=20`、`PS_EXIT=0`**（`frames=757 … exit=0`，输出 `C:/tmp/win-input-out9.txt`）。

### 4.10.4 fork `0009` / `0010` + #1 可执行清单（item 4）

- **`0009` Additional Windowing Controls**：`Window.webidl` 新增 `Promise<undefined> maximize(); minimize(); restore(); setResizable(boolean resizable);`；`Bindings.conf` 的 `Window.realm` 列表登记 4 个方法（生成代码需要 `realm: &mut CurrentRealm` 参数）；`window.rs` 新增 `reject_windowing_control`（`Promise::new_in_realm` + `reject_error(Error::InvalidState(None))`，Servo 无已安装 web app 作用域，按规范一律拒绝）。`window-management/additional-windowing-controls.tentative.https.html` **5/5 子测试通过**，`window-management/` **5/5 as expected**（原 4/5）。
- **`0010` Beacon keep-alive 配额累计**：`CoreResourceManager::fetch` 在 `spawn_task` 之前同步登记 `InFlightKeepAliveRecord`（`request.keep_alive && request.is_subresource_request()`，`res_init_.is_none()`），`fetch/methods.rs` 只保留 fetch 结束时的移除；修复 `sendBeacon()` 连续同步调用时后一条看不到前一条在途记录的竞态。`beacon/beacon-basic.https.window.html` **25/25 子测试通过**，`beacon/` **17/17 as expected**（原 16/17）。
- **`wpt-actionable.md`**：把 #1 拆成「判据 / 已落地补丁（0004–0010）/ A 类可 fork 小 bug（P1 `installedapp/*`、`postMessage_CryptoKey_insecure`；P2 trusted-types CSP 等）/ B 类上游大改 / C 类媒体栈不可做 / 执行流程」。
- **第七轮续**：fork `0011`（Get Installed Related Apps，`Navigator.webidl` + `Bindings.conf` + `navigator.rs`）→ `installedapp/` **2/2 as expected**（原 0/2）；`webmessaging/postMessage_CryptoKey_insecure.sub.html` 复跑 `EXIT=0`；补丁链 16 个；Windows exe 重编含 `0008–0011`（188613632 B，SHA256 `93462d20…7c9d`，asset id `981751821`）替换 `v1.3.4` Release 资产。

## 4.11 缩放持久化 / 地址栏 about:·file: / 另存页面绝对 URL / Spool 标题原子读取 + trusted-types P2 结案（2027-01-01，用户「都做完」）

### 4.11.1 `shell-launch` 收尾功能

- **页面缩放持久化到工作区**：`shell-app` 的 `PaneSession` 新增 `zoom: f32`（`save_workspace` 写 `"zoom":…`；`load_workspace` 读 `zoom`，缺字段按 1.0，越界 clamp 0.5–2.5；派生 `PartialEq, Eq` → `PartialEq`）。`shell-launch` 的 `zoom_focused`/`zoom_reset` 同步写回 `session.panes`；`create_view` 建视图时按 session 缩放调用 `webview.set_page_zoom` 并记 `zoom restored factor=1.10 pane=1`；新窗格默认 1.0。`shell-app` 单测新增 `shell_session_workspace_zoom_roundtrip`（roundtrip / 旧 JSON 无字段 / 越界 clamp），7 passed。
- **地址栏 `about:`/`file:`**：`normalize_url` 对 `file:` 原样保留（`file:/C:/…` → `file:///C:/…`）；`address_suggestions` 对 `about:`/`file:`/`data:` 查询置顶一条 `source=typed` 的「直接打开」建议（不参与历史/书签匹配，`about:blank` 也允许），其余查询行为不变。单测新增 `address_suggestions_typed_schemes`、扩展 `normalize_url_rules`，7 passed。
- **另存页面连带资源地址**：`Ctrl+S` 改走 `SAVE_PAGE_JS`：克隆 `document.documentElement`，把 `a/area/link[href]`、`img/script/iframe/frame/embed/source/track/video/audio[src]`、`video[poster]`、`form[action]`、`input/button[formaction]`、`object[data]`、`use[href]` 与 `[srcset]` 的相对 URL 按 `document.baseURI || location.href` 改写为绝对地址（`data:`/`blob:`/`javascript:`/`about:`/`mailto:`/`tel:`/`#` 保持原样），返回 `<!DOCTYPE html>` 换行 + `outerHTML`；日志仍为 `page saved path=… bytes=…`。
- **图谱 Spool 节点标题/正文原子读取**：`flush_spool_visit` 改为一次 `eval_js` 取 `JSON.stringify({title: document.title || '', text: document.body ? document.body.innerText.slice(0, 4000) : ''})`，不再用 `webview.page_title()`（URL 变更后它仍返回上一页标题）。修复 MCP 回归中 `graph spool visit … url=…/index.html title="Red Pane"` 的竞态（MCP 模式曾因此 `graph hit index=0` 断言失败）；标题为空时仍延后到下一帧重试。
- **回归新增**：落盘 HTML 校验（`href="http://127.0.0.1:$PORT/red.html"` 且 `data:` 图片保持、无 `href="red.html"`）、退出前 `Ctrl+=` 停在 1.10 → 重启断言 `zoom restored factor=1.10 pane=1`、工作区 JSON `"zoom":1.1`。WSL2 普通（含图谱）+ MCP 两模式 `LAUNCH_REGRESSION_EXIT=0`；`cargo fmt -- --check` 0 差异。
- **Windows**：`shell-launch.exe` 重编（188619264 B，SHA256 `17650ab9f4ae8bc21d1b7e0c5bfdfbfb34c0caac57d6533393eefc0e46a330f7`）；无输入注入冒烟 `--frames 10 --seconds 2` → `frames=990 fences_ok=991 gl_fences_ok=991 … complete=true title="WinSmoke135" present=104 exit=0`；把工作区 JSON `zoom` 改 1.1 再启动 → `zoom restored factor=1.10 pane=1`、`frames=850 … exit=0`。

### 4.11.2 `trusted-types` P2 结案（无需补丁）

- 复现与根因：top2-trusted-types（2026-12-30，`/root/g3/wpt-top2-trusted-types.log`）里 `script-enforcement-008/009.https.html` 的 `script-src CSP directive is properly set.` 报 `window.crypto.subtle is undefined`。检查 fork：`Crypto.webidl` 的 `subtle` 属性带 `// skip-unless CARGO_FEATURE_SUBTLECRYPTO`；`script` 的 `subtlecrypto` feature → `script_webcrypto/subtlecrypto` → `script_bindings/subtlecrypto`（`components/script_webcrypto/Cargo.toml` 已转发），默认 features（`servo/default_web_features` 含 `subtlecrypto`）在当前构建里已满足；尝试在 `components/script/Cargo.toml` 重复转发 `script_bindings/subtlecrypto` 时 cargo 判定无变化（0.98s no-op），说明特性早已开启 → 旧日志来自当时未暴露 `crypto.subtle` 的旧 servoshell，非 Trusted Types bug，无需 fork 补丁（改动已回退）。
- 复测（当前 16 补丁链 servoshell）：`trusted-types/script-enforcement-008/009.https.html` **2/2 as expected**（`/root/g3/wpt-cand-tt-subtle.log`，exit 0）；`WebCryptoAPI/digest/` **2/2 as expected**（`/root/g3/wpt-cand-webcrypto-digest.log`，exit 0）；全目录 `trusted-types/` **250 测试 / 249 as expected**（792.2 s，`/root/g3/wpt-cand-tt-full.log`），唯一意外 `trusted-types-navigation.html?21-25`（form-submission javascript: URL）单进程复跑 `Ran 44 checks (36 subtests, 8 tests) … Got 0 unexpected results`（`/root/g3/wpt-cand-tt-nav.log`，exit 0），判为并行 debug 负载下的偶发。
- 文档：`servo-core/gate3/wpt-actionable.md` P2 行结案、`gate3/wpt-results.md` 新增 `cand-tt-subtle`/`cand-tt-full`/`cand-webcrypto-digest` 行并更正 WebCryptoAPI 归因、`CHANGELOG.md`。

- **发布**：`human-shell` tag `v1.3.5`（`6bbaa5c`）`release.yml` run `53093589105` **success**：`human-shell-x86_64-unknown-linux-gnu.tar.gz` 50782943 B（SHA256 `2d913589…6ef64`）、`human-shell-x86_64-pc-windows-msvc.zip` 489946 B（SHA256 `3b912938…80241`）、`SHA256SUMS.txt` 215 B；经 API 上传 `shell-launch.exe` 188619264 B（SHA256 `17650ab9…30f7`，asset id `982038268`），Release id `506162670`，notes `C:/tmp/rel-hs-135.md`。

## 4.12 下载 / 标签页持久化 / 历史删除 / 书签改名 + WebCryptoAPI 全量复测（2027-01-01，用户「按推荐来 一次性做完」）

### 4.12.1 `shell-launch` 日常驾驶第二批

- **下载（`<a download>` / `<area download>`）**：Servo 0.9.0 没有下载管线（`components/servo` 无 download 回调、`EmbedderMsg` 无 Download 变体、script 不处理 `download` 属性、net 不处理 `Content-Disposition: attachment`），因此在 `shell-launch` 侧用 `UserContentManager` 给每个 `WebView` 注入 `DOWNLOAD_HOOK_JS`：
  - 捕获阶段监听 `click`，命中 `a[download],area[download]` 时 `preventDefault()`（不阻止冒泡，页面自己的 click 处理照常），取 `href` 按 `document.baseURI || location.href` 解析为绝对 URL；
  - 页面内 `fetch(url, {credentials:'include'})` 取字节（`data:`/`blob:`/同源/带 CORS 的跨源，上限 2 MiB），base64 后 `window.alert("\u0001SLDL:" + JSON.stringify({name, mime, url, b64}))` 回传；失败时发 `{name, url, error}`；
  - `LaunchDelegate::show_embedder_control` 的 `SimpleDialog` 分支识别 `DOWNLOAD_SENTINEL`（`"\u{1}SLDL:"`）后把 `(id, dialog, message)` 放进 `PaneControls.downloads`（不写 `dialog control` 日志、不弹对话框），`poll_controls` 取走后 `handle_download()` 写盘并 `dialog.dismiss()`；
  - `handle_download()`：base64 解码；失败/为空时回退 embedder 侧 `http_get()`（仅 `http://`，HTTP/1.0 + `Connection: close`）；文件名 `download_file_name()`（`download` 属性清洗 `/\\:*?"<>|` 与控制字符、截 120 字符 → URL 末段 → `download.bin`），已存在加 `<ms>-` 前缀；日志 `download saved path=… bytes=… name="…" mime="…" pane=…`，失败 `download failed pane=… url=… reason=…`。
  - **限制**：`Content-Disposition: attachment` 响应仍被当普通文档渲染（引擎无下载管线）；单文件 ≤ 2 MiB；无进度/取消 UI。
- **标签页会话持久化**：`tabs_path = <workspace>.tabs.json`；`load_tabs()` 在 `App::new` 读回 `{version, active, tabs:[{title, focused, urls:[{pane, url}]}]}`（日志 `tabs loaded path=… tabs=N active=K`）；`init_servo` 若 `tabs_restored` 非空则用它替代初始单标签（`tabs restored path=… tabs=N active=K`，活动标签的 `urls`/`focused` 按当前窗格覆盖，其余标签保留快照），否则照旧 `tab init index=1/1 …`；`finish()` 调 `save_tabs()`（先 `save_current_tab()`）写盘并记 `tabs saved path=… tabs=N active=K`。
- **历史删除 / 书签改名**：`InputMode::History` 增加 `Delete`（`history remove url=… count=…` + `save_history()`）；`InputMode::Bookmarks` 的 `Delete` 后补 `save_bookmarks()`，新增 `F2` 进入改名（`bookmark_edit: Option<(usize, String)>`，Enter 提交 `bookmark rename url=… title="…"` + `save_bookmarks()`，Esc `bookmark rename cancel`，`refresh_title` 显示 `书签改名: <buf>`）。
- **单测**：新增 `download_helpers_parse_and_names`（`base64_decode` 三种输入、`DownloadRequest::parse` 哨兵与普通 alert、`sanitize_file_name`、`download_file_name` 属性/URL 末段/回退），`cargo test --offline --bin shell-launch` **8 passed**；`cargo fmt -- --check` 0 差异。
- **回归**：fixture 增加 `<a id="dl" download="report.txt" href="download.txt">` 与 `download.txt`（`download-payload`），点击 (34,432) 后断言 `download saved path=… bytes=16 name="report.txt" mime="text/plain" pane=1` 且落盘内容为 `download-payload`；书签面板 `F2` + 键入 `x` + Enter（`bookmark rename open/rename url=…/index.html title="Shell Launch Regressionx"`）+ `Delete`（`bookmark remove … count=1`）；历史面板 Down + `Delete`（`history remove url=…/(index|red|blue).html count=…`）；`tabs saved path=`、重启 `tabs restored path=`。主运行 `--seconds 78 → 96`；WSL2 普通（含图谱）+ MCP 两模式 `LAUNCH_REGRESSION_EXIT=0`。
- **Windows**：`shell-launch.exe` 重编（188687360 B，SHA256 `9357bc9eb42dd60619f8f2f47ffe1c8780b54ba57549551f3ae750fa30093a4a`）；无输入注入冒烟：页面脚本 `d.click()` 触发 `<a download href="data:text/plain,hello-win-download">` → `download saved path=C:/tmp\w.txt bytes=18 name="w.txt" mime="text/plain" pane=1`、`tabs saved path=…`、`frames=1880 … exit=0`；同 workspace 再启动 → `tabs loaded`/`tabs restored … tabs=1 active=0`、`frames=1220 … exit=0`。

### 4.12.2 `WebCryptoAPI/` 全量复测（无需补丁）

- 上一轮把 `trusted-types` P2 结案时发现当前 fork 构建已暴露 `crypto.subtle`；本轮把 `WebCryptoAPI/` 全目录（340 个测试，含 `generateKey`/`modern-algos`/`derive_bits_keys`/`import_export`/`secure-curves`/`serialization`/`sign_verify`/`encrypt_decrypt`/`wrapKey_unwrapKey` 的 window/worker 变体）用当前 16 补丁链 servoshell 复跑：**`Ran 340 tests finished in 226.4 seconds. • 340 ran as expected.`（`EXIT=0`，`/root/g3/wpt-cand-webcrypto-all.log`）** —— js-misc 批次里的 WebCryptoAPI 失败全部来自当时未暴露 `crypto.subtle` 的旧二进制，无需 fork 补丁；`servo-core` `gate3/wpt-results.md`（新增 `cand-webcrypto-all` 行、更正 WebCryptoAPI 归因）、`gate3/wpt-actionable.md` §3、`CHANGELOG.md` 已更新（提交 `2754d72`）。

- **发布**：`human-shell` tag `v1.3.6`（`abb3d1c`）`release.yml` run `53096911939` **success**，Release id `506184308`：`human-shell-x86_64-unknown-linux-gnu.tar.gz` 50803515 B（SHA256 `d249134b…94e`）、`human-shell-x86_64-pc-windows-msvc.zip` 489945 B（SHA256 `7cf4676f…1de`）、`SHA256SUMS.txt` 215 B（SHA256 `5b08f742…53c`）、`shell-launch.exe` 188687360 B（SHA256 `9357bc9e…3a4a`，asset id `982170917`），notes `C:/tmp/rel-hs-136.md`。

## 4.13 查找上一个 / 重开标签页 / Windows exe 补传脚本（2027-01-01，用户「继续」）

- **页内查找上一个**：`run_find(&mut self, query: &str, dir: i32)`（`dir` >0 → `next`、<0 → `prev`、0 → `first`），`FIND_JS` 按 `adv === 'next'` 递增 / `adv === 'prev'` 递减 `st.idx`（`(st.idx + st.count - 1) % st.count`）；Find 模式 `Shift+Enter` → `prev`，`Enter` → `next`，换查询 → `first`；日志追加 `dir=next|prev|first`（原 `find query=… count=… index=… scrollY=… rect=(…)` 前缀不变，旧断言仍匹配）。
- **`Ctrl+Shift+T` 重开关闭的标签页**：`closed_tabs: Vec<TabState>`（`close_tab` 压栈，最多 16 个）；`reopen_tab()` 弹栈 → `save_current_tab()` → 追加为新标签 → `load_tab(idx, "reopen")`，日志 `tab reopen index=2/2 title="Blue Pane" focused=… urls=[…]`、`tab reopen count=2`；栈空 `tab reopen ignored none`。
- **`upload-release-exe.sh`**：`tools/shell-launch/upload-release-exe.sh <tag> <exe> [repo]`，自动取 token（`GH_TOKEN` 或 `gh auth token`）、可选 `API_IP`/`UPLOAD_IP` `--resolve`、按 tag 查 Release、删除同名 `shell-launch.exe` 资产、上传并打印 asset id/size/state/digest 与本地 sha256（Windows Git Bash 下 `python3` 是 Store 占位，脚本探测 `python3 -c "import sys"` 失败后回退 `python`）。上传响应写入临时文件（不再用命令替换捕获），`curl` 失败（如 `Send failure: Connection was reset`）最多重试 4 次、每次间隔 5 s，遇 `422 Validation Failed / already_exists` 删除该资产后重传，4 次仍失败则打印最后一次响应并以 1 退出。实测：对 `v1.3.6` 重传同一 exe → 删除 `982170917`、上传 `982491305`（188687360 B，digest `9357bc9e…3a4a` 与本地 sha256 一致）；对 `v1.3.7` 补传 → 删除旧资产后前 3 次连接重置、第 4 次 `http=201` → asset `982583475`（188689408 B，digest `66f9472d…8fd8f` 与本地 sha256 一致）。
- **验证**：`cargo test --offline --bin shell-launch` 8 passed；`cargo fmt -- --check` 0 差异；`regression.sh` 主运行 `--seconds 96 → 104`，新增 `Shift+Enter`（`find query="needle-item" count=3 index=0 scrollY=0 rect=(…) dir=prev`）与 `Ctrl+Shift+T`（`tab reopen index=2/2 title="Blue Pane"`、`tab reopen count=2`）断言；WSL2 普通（含图谱）+ MCP 两模式 `LAUNCH_REGRESSION_EXIT=0`（同时跑着 1 小时 soak 也通过）。
- **Windows**：`shell-launch.exe` 重编 188689408 B（SHA256 `66f9472dbf51048e579ffde38f164539936e1b406424d5d0192341413218fd8f`），无输入注入冒烟 `download saved path=C:/tmp\w.txt bytes=18 name="w.txt" mime="text/plain" pane=1`、`tabs saved path=…`、`frames=1850 … exit=0`。
- **发布**：`human-shell` tag `v1.3.7`（`ead2d12`）`release.yml` run `53108584684` **success**，Release id `506253001`：`human-shell-x86_64-unknown-linux-gnu.tar.gz` 50809664 B（SHA256 `222ccd99…cd8d`，含 fork `0008–0011`）、`human-shell-x86_64-pc-windows-msvc.zip` 489945 B（SHA256 `2fd95cb9…5921`）、`SHA256SUMS.txt` 215 B（SHA256 `16fbcaac…9aa7`）、`shell-launch.exe` 188689408 B（SHA256 `66f9472d…8fd8f`，asset id `982583475`，经 `upload-release-exe.sh` 补传），notes `C:/tmp/rel-hs-137.md`。
- ****1 小时 soak（`SOAK_SECONDS=3600`，`servo-bridge` + `browserd-mcp`，每轮导航 `http://127.0.0.1:8794/page.html`）**：`/tmp/soak-3600.json` → `seconds=3600.2`、`cycles=2319`、**`errors=0`**、`nodes_last=18`、`rss_kb_first={mcp:7416, bridge:300460}`、`rss_kb_last={mcp:11984, bridge:322984}`、`rss_kb_max={mcp:11984, bridge:325672}`、`rss_timeline` 338 个采样、结尾 `SOAK_OK cycles=2319 errors=0`；`servo-bridge` RSS 在 316–326 MB 锯齿（周期性 GC 回落），1 小时无单调上涨；`browserd-mcp` 7.4 → 12.0 MB（+4.6 MB / 2319 轮 ≈ 2 KB/轮，缓慢增长，无泄漏式飙升）。（`/root/g3/servo-core/gate3/servo-bridge/soak.py`，WSL2 `DISPLAY=:99`，脚本 `C:/tmp/start-soak-3600.sh`）。

## 4.14 查找大小写不敏感 / 下载 16 MiB / `shell-launch-ci` / Windows release 构建（2027-01-01，用户「全部做完」）

- **页内查找大小写不敏感**：`FIND_JS` 增加 `lower(s)` 归一（`toLowerCase()` 后长度变化时回退原串，保证偏移与原文一致），命中文本仍按原文切片高亮；`regression.sh` 新增大写查询 `NEEDLE-ITEM`（`find query="NEEDLE-ITEM" count=3 index=0`、`index=1 scrollY=… dir=next`）后再换回小写 `needle-item` 恢复 `find_last`，主运行 `--seconds 104 → 112`。
- **下载上限 16 MiB**：`DOWNLOAD_HOOK_JS` 的 `too large` 阈值 `2 * 1024 * 1024 → 16 * 1024 * 1024`；README 同步（仍为页面 `fetch` 后 base64 回传，无断点/进度/取消）。
- **`shell-launch-ci.yml`**（`tools/shell-launch` 独立 workspace）：
  - `shell-launch` job：clone servo v0.9.0 + 16 补丁 → `cargo fmt --manifest-path tools/shell-launch/Cargo.toml -- --check` → `cargo test --bin shell-launch`（8 passed）→ `cargo build --bin shell-launch` → `LIBGL_ALWAYS_SOFTWARE=1` + Xvfb + xdotool `bash regression.sh`（112 s，普通模式）。
  - `coverage` job：`cargo llvm-cov --manifest-path tools/shell-launch/Cargo.toml --bin shell-launch --lcov --output-path lcov-shell-launch.info --fail-under-lines 8`（实测 **8.6% = 505/5887**；`cargo-llvm-cov` 不透传 `--config`，所以在 CI 里把 `[patch.crates-io] servo = { path = "…" }` 追加到 `tools/shell-launch/Cargo.toml`）。
  - 首跑 `53121867556`（`813c3ed`）失败两处并修复：`--config` 不被 `cargo llvm-cov` 接受；`./regression.sh` 无执行位（exit 126）→ `bash regression.sh` + `git update-index --chmod=+x`。修复后 run `53123481632`（`3a1a942`）两 job 均 **success**。
- **Windows `--release` 构建**：`build-shell-launch-win-release.ps1`（`cargo build --release -j 8 --offline --config patch.crates-io.servo.path=…`，`MOZJS_ARCHIVE` + `D:/capy-build/servo-target`）→ `release/shell-launch.exe` 118259712 B（SHA256 `b64a24373b6f7862217ee3694709f6230601b2d934ac086b66ec91f124783555`，debug 为 188689408 B）；无输入注入冒烟 `download saved path=C:\tmp\slrel\w.txt bytes=18 name="w.txt" mime="text/plain" pane=1`、`tabs saved path=…`、`frames=18980 fences_ok=18981 gl_fences_ok=18981 … complete=true title="Release Smoke" load_status="Complete" … present=1902 exit=0`。
- **验证**：`shell-launch` 单测 8 passed、`cargo fmt -- --check` 0 差异；WSL2 回归普通（116 PASS）/ MCP（123 PASS）两模式 `LAUNCH_REGRESSION_EXIT=0`。
- **发布**：`human-shell` tag `v1.3.8`（`091e768`）`release.yml` run `53127070544` **success**，Release id `506381629`：Linux tar.gz 50808675 B（SHA256 `52bdec3f6c9d8bb3aa5de16c065e475c70209898f3e94bfa9c2b1745678cf668`）、Windows zip 489947 B（SHA256 `f2665635fa8b860ac6fafe75bbfeaf021a7a6bc3c62f49833e874d210a2788b9`）、`SHA256SUMS.txt` 215 B（SHA256 `d8a1ecfd749672c7d07374899583bdf73f85d708598894f00a8a7d58c6ed6fcd`）、`shell-launch.exe` 118259712 B（SHA256 `b64a24373b6f7862217ee3694709f6230601b2d934ac086b66ec91f124783555`，asset id `983284751`），notes `C:/tmp/rel-hs-138.md`。

## 5. 风险

- **渲染接线**：§4.8 起多窗格为**单一共享 GL 上下文 + 每窗格 RGBA8 FBO 纹理**，`GpuPresenter` 直接 `glBlitFramebuffer` 合成到窗口 widget surface（UI 叠加层为透明纹理 + GLSL 着色器混合），不再逐窗格回读/CPU 拼接/整幅上传；每窗格仍各自持有 Servo 进程内渲染线程与 WebView，窗格数增长时内存线性增加（恢复 3 窗格约 900MB+）；`connection()/adapter()` 返回 `None` 使 WebGL external image 不可用；统计仍每帧回读窗口帧缓冲（`composite`/`present` 日志与回归断言依赖）。Dock 仍用 `WindowPresenter`（CPU 360×120 画布）。
- **文字 UI**：顶栏/查找/面板/Dock 已用 `ab_glyph` + 系统字体渲染真实文字；中文依赖系统 CJK 字体（Windows `msyh.ttc`、Linux NotoSansCJK，缺失时回退 `?`）；输入框只做单行、无光标闪烁/选区编辑。
- **输入法**：`Ctrl+L` 地址栏先只接受 ASCII 键盘输入；IME 走 `shell-ime` 的既有状态机（M2 之后再接）。
- **构建成本**：新 tool 会新增一份 winit/surfman 编译；WSL 复用 `/root/g0c/target-linux` 与 `/root/g0c/servo` 补丁源（`CARGO_TARGET_DIR=/root/g0c/target-linux cargo build --offline --config 'patch.crates-io.servo.path="/root/g0c/servo/components/servo"'`）。Windows 原生（M5）已打通：源码在 `D:/capy-build/g0-fork/servo`（v0.9.0 tarball + 全套 gate 补丁，与 WSL fork 一致），构建脚本 `C:\tmp\build-shell-launch-win.ps1`（vcvars64 + `CARGO_TARGET_DIR=D:/capy-build/servo-target` + `MOZJS_ARCHIVE=D:/capy-build/mozjs-archive/libmozjs-x86_64-pc-windows-msvc.tar.gz`），源码副本 `D:/capy-build/hs-win`（避开中文路径）；增量编译 shell-launch 约 10–20s，依赖/补丁变更时全量约 15–20 分钟。
- **窗口尺寸与 DPI**：§4.5 起逻辑画布=窗口物理像素，`WindowEvent::Resized` 重建 `WindowPresenter` 纹理/FBO 与各窗格离屏 surface、按新尺寸重排平铺 rect 并触发 Servo 重绘；`ui_scale` 取 `scale_factor().clamp(1.0,3.0)` 缩放顶栏/HUD/面板/状态栏文字（Windows 1.5× DPI 实测 `ui scale=1.5`、`presenter resized physical=1478x994 canvas=1478x994`、两窗格重绘 `red=734566 blue=734566`）。`HeadlessTileContext::resize` 必须重建 `SurfaceType::Generic` surface（`resize_bound_surface` 对 Generic 不可用）；窗格尺寸变化会触发一次 Servo relayout+repaint，极端频繁拖拽缩放时可能有短暂旧帧。交互模式已改为事件驱动 + 空闲 4ms 休眠（§4.6）；`--frames/--seconds` 测试模式仍是 `Poll` 快速循环（为保持回归日志节奏与确定性），长时间挂测时 CPU 占用偏高属预期。
