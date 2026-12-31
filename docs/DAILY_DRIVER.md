# 日常入口（daily driver）设计：`tools/shell-launch`

> 状态：**设计稿（2026-12-31）**，实现排在本轮之后的 P1。目的：把 `human-shell` 从「smoke 工具 + 平台无关核心」推进到「自己每天真的能启动、能开页、能接管」的桌面入口（总书 6.4 动机优先）。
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
| M1 | 窗口 + 单窗格 + 真实 Servo 页面显示（`navigate` + `RenderingContext` 合成 + 像素回读非空） | `shell-launch https://example.com/` 退出码 0，日志 `frames>0 composite_red>0` |
| M2 | 地址栏（`Ctrl+L`）+ 导航 + 页内查找（`Ctrl+F`）+ 命令面板（`Ctrl+Shift+P`） | `winit-smoke` 式键位回归脚本扩展 `tools/shell-launch/regression.sh`：`LAUNCH_REGRESSION_EXIT=0` |
| M3 | 平铺（`Ctrl+Shift+H/V`、`Alt+H/J/K/L`）+ 工作区持久化 | 重启后窗格/比例/焦点一致（`workspace.json` 往返） |
| M4 | Handoff Dock 接管 + `handoff.release` + 外部逃生舱 | `-32007` → 浮窗出现 → 释放 → 会话回 `Human-Owned` |
| M5 | Windows 原生 WGL 实跑 + README 用法 | `shell-launch.exe` 输出与 WSL2 一致 |

## 4. 风险

- **渲染接线**：`shell-servo-smoke` 已证明 `HeadlessTileContext` + `RenderingContext` 在 winit 窗口内可合成；`shell-launch` 需要把 `WebView` 的帧接到 `shell-compositor` 的 surface（M1 先做单窗格，避免一次性铺 4 窗格）。
- **输入法**：`Ctrl+L` 地址栏先只接受 ASCII 键盘输入；IME 走 `shell-ime` 的既有状态机（M2 之后再接）。
- **构建成本**：新 tool 会新增一份 winit/surfman 编译；Windows target 在 `D:/capy-build/`，WSL 在 `/root/g3/human-shell`。
