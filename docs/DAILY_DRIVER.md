# 日常入口（daily driver）设计：`tools/shell-launch`

> 状态：**M1–M4 已实现并实跑通过（2026-12-31）**；M5（Windows 原生 WGL）待验证。目的：把 `human-shell` 从「smoke 工具 + 平台无关核心」推进到「自己每天真的能启动、能开页、能接管」的桌面入口（总书 6.4 动机优先）。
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
| M2 ✅ | 地址栏（`Ctrl+L`）+ 导航 + 页内查找（`Ctrl+F`）+ 命令面板（`Ctrl+Shift+P`） | `tools/shell-launch/regression.sh`（Xvfb + xdotool）：`LAUNCH_REGRESSION_EXIT=0`（`address open`、`find query="find-target" matches=1`、`palette open`、`palette exec cmd:split-h`、`navigate url=http://127.0.0.1:…`） |
| M3 ✅ | 平铺（`Ctrl+Shift+H/V`、`Alt+H/J/K/L`）+ 工作区持久化（`--workspace`） | 回归脚本重启同一 `workspace.json`：`workspace roundtrip (panes=3 focused=3)`，`workspace restored`；键位 `SplitVertical` / `FocusLeft` / `ClosePane` 均 `ok=true` |
| M4 ✅ | Handoff Dock 接管 + `handoff.release` + 外部逃生舱 | 回归脚本 MCP 模式：`mcp agent navigate blocked: -32007` → `dock window created id=… session=agent-a7-s1` → `dock release action=…` → `handoff.release released=true was_suspended=true owner="human"` → `session.list … restored=true`；`LAUNCH_REGRESSION_EXIT=0` |
| M5 ◑ | Windows 原生 WGL 实跑 + README 用法 | 未完成：Windows 侧原 `C:/tmp/g0-fork/servo` 已不存在，本轮尝试从 WSL 复制 servo 源码到 `D:/capy-build/g0-fork/servo`（1.7G，其中 `tests/wpt` 1.3G），WSL↔NTFS 9p 复制过慢（30 分钟仅 ~0.9G，且删除 `tests/wpt` 也超时）已中止；需在 Windows 侧重新 clone servo v0.9.0 + gate 补丁后 `cargo build --offline --config "patch.crates-io.servo.path='D:/capy-build/g0-fork/servo/components/servo'"` 再跑；Windows 原生窗口层已有 `winit-smoke.exe` 实跑记录 |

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

## 4.1 M2–M4 实跑记录（2026-12-31，WSL2 Xvfb）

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

## 5. 风险

- **渲染接线**：`HeadlessTileContext` + `RenderingContext` 在离屏合成面渲染页面并回读；平铺（M3）目前只在 `ShellSession` 层维护窗格树/焦点/布局并持久化，窗口内只渲染当前活动 WebView（多窗格各自独立 WebView 渲染留待后续）。
- **文字 UI**：顶栏用色条表示模式，输入内容显示在窗口标题与 stdout 日志，未做字形栅格化（无字体渲染器）；页内查找只统计命中数，不做滚动高亮。
- **输入法**：`Ctrl+L` 地址栏先只接受 ASCII 键盘输入；IME 走 `shell-ime` 的既有状态机（M2 之后再接）。
- **构建成本**：新 tool 会新增一份 winit/surfman 编译；WSL 复用 `/root/g0c/target-linux` 与 `/root/g0c/servo` 补丁源（`CARGO_TARGET_DIR=/root/g0c/target-linux cargo build --offline --config 'patch.crates-io.servo.path="/root/g0c/servo/components/servo"'`）。Windows 原生 WGL（M5）：Windows 侧原先的 `C:/tmp/g0-fork/servo` 源码已不存在；本轮尝试从 WSL 复制 servo 源码到 `D:/capy-build/g0-fork/servo`，因 WSL↔NTFS 9p 复制 1.7G（含 `tests/wpt` 1.3G）过慢而中止（`D:/capy-build/g0-fork` 为部分副本，未用于构建）。后续需在 Windows 侧直接 clone servo v0.9.0 + gate 补丁到 `D:/capy-build/g0-fork/servo`，再 `cargo build --offline --config "patch.crates-io.servo.path='D:/capy-build/g0-fork/servo/components/servo'"`（`D:/capy-build/servo-target` 已有第三方依赖缓存）。
