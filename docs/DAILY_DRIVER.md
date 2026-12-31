# 日常入口（daily driver）设计：`tools/shell-launch`

> 状态：**M1 已实现并实跑通过（2026-12-31）**；M2–M5 待做。目的：把 `human-shell` 从「smoke 工具 + 平台无关核心」推进到「自己每天真的能启动、能开页、能接管」的桌面入口（总书 6.4 动机优先）。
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
| M2 | 地址栏（`Ctrl+L`）+ 导航 + 页内查找（`Ctrl+F`）+ 命令面板（`Ctrl+Shift+P`） | `winit-smoke` 式键位回归脚本扩展 `tools/shell-launch/regression.sh`：`LAUNCH_REGRESSION_EXIT=0` |
| M3 | 平铺（`Ctrl+Shift+H/V`、`Alt+H/J/K/L`）+ 工作区持久化 | 重启后窗格/比例/焦点一致（`workspace.json` 往返） |
| M4 | Handoff Dock 接管 + `handoff.release` + 外部逃生舱 | `-32007` → 浮窗出现 → 释放 → 会话回 `Human-Owned` |
| M5 | Windows 原生 WGL 实跑 + README 用法 | `shell-launch.exe` 输出与 WSL2 一致 |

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

## 5. 风险

- **渲染接线**：`shell-servo-smoke` 已证明 `HeadlessTileContext` + `RenderingContext` 在 winit 窗口内可合成；`shell-launch` 需要把 `WebView` 的帧接到 `shell-compositor` 的 surface（M1 先做单窗格，避免一次性铺 4 窗格）。
- **输入法**：`Ctrl+L` 地址栏先只接受 ASCII 键盘输入；IME 走 `shell-ime` 的既有状态机（M2 之后再接）。
- **构建成本**：新 tool 会新增一份 winit/surfman 编译；Windows target 在 `D:/capy-build/`，WSL 在 `/root/g3/human-shell`。
