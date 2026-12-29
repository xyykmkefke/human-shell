# Gate 3 探针清单（`human-shell` 侧）—— Handoff Dock、Split & Delegate 与租约感知冷驱逐

> 对应：总书 **第五部分 Gate 3** 第 1 项（`human-shell` 可独立验证部分）、**2.4 租约感知 `Cold-Evicted` 内存仲裁与背压**、**2.3 紧急接管浮窗 / 一键派生协同**
> 前置：Gate 2 第 1 项平台无关核心已落盘（`7619958`）
> 规则：只写证伪；每条判据 0/1 机器可判。
> 状态：☑ **通过（本机可验证部分）**（2026-12-28，D1–D14）；D4 的 Handoff Dock 浮窗为真实 winit 窗口并用 surfman widget surface + GL 自绘内容（WSL2 Xvfb 与 Windows 原生均回读校验通过）；S9 直接 `RenderingContext` 接线 + 真实 GL Fence + 4 窗格 GPU 合成 pass 已由 `tools/shell-servo-smoke` 在 WSL2 Xvfb 与 Windows 原生（WGL，真实 GPU 驱动）实跑通过　☐ 不通过

---

## 0. 一句话目标

证明或证伪：`Handoff Dock` 接管/外部逃生舱、一键派生后台 Agent 分屏、租约感知的 `Cold-Evicted` 内存仲裁与背压控制的状态机逻辑成立，且不驱逐活跃任务。

## 1. 判据与探针表

| ID | 问的问题 | 0/1 判据 | 当前结果 |
| --- | --- | --- | --- |
| D1 | `Handoff Dock` 接管 / 外部逃生舱 | 监听 `Handoff-Suspended` 弹出高亮接管窗格并显示拦截原因；释放后销毁浮窗并发出 `handoff.release`；外部逃生舱发出 `OpenExternalBrowser` 且原 Agent 任务标记 `Blocked-External`（Cookie 不回流） | ☑ 通过（`shell-hud`：`handoff_dock_takeover_and_external_escape`） |
| D2 | 一键派生协同（Split & Delegate） | 选中文本/链接后派生隔离 `Agent-Owned` 会话（独立 session_id / lease_epoch），在聚焦窗格右侧 50/50 分屏，进度与摘要回传（progress 夹在 0..=1） | ☑ 通过（`shell-hud`：`split_and_delegate_spawns_isolated_agent_session`） |
| D3 | 租约感知 `Cold-Evicted` 内存仲裁与背压 | 超预算时仅按 LRU 冷驱逐 `Detached-Semantic`/`Frozen-Suspended` 且 `Unowned` 的会话；严禁驱逐 `Attached-Visible`、`Handoff-Suspended`、活跃 `Agent-Owned`；全为活跃任务时返回 `ResourceExhausted` 且不提交驱逐；`EvictedSessionRecord` 序列化 < 1KB；显式 `evict_cold` 可用 | ☑ 通过（`shell-hud`：`lease_aware_cold_eviction_and_backpressure`） |
| D4 | 真实窗口 / 控制面联调 | `Handoff Dock` 浮窗渲染、`handoff.release` 经控制面下发、派生会话经 `browserd-mcp` 驱动真实 `WebView` | ☑ 通过（`tools/winit-smoke`：WSL2 Xvfb X11 与 Windows 原生窗口均创建真实 winit 0.30 窗口；经 `browserd-mcp` 控制面 `session.create` → `navigate` → `semantic.get_tree` 驱动真实 Servo `WebView`（`load_status=Complete`、13 节点、`password=[REDACTED]`、`leaked=false`）；Agent 会话越域触发 `-32007` → `ShellSession::on_handoff_suspended` 弹出 `Handoff Dock` 真实 winit 浮窗（X11 窗口树可观测 Handoff Dock，Windows 原生窗口创建/关闭）→ 人类释放 `ShellSession::release_handoff` → 经控制面 `handoff.release`（`released=true, was_suspended=true, owner=human`）→ `session.list` 恢复 `Human-Owned`、`handoff_suspended=null`；浮窗为真实 winit 窗口并用 surfman widget surface + GL 自绘内容（清屏 + 顶部/左侧高亮条，`gl.read_pixels` 回读校验：WSL2 Xvfb `highlight_pixels=4920 total_pixels=43200`、Windows 原生 `highlight_pixels=7440 total_pixels=97200`，`APP_EXIT=0`）） |
| D5 | 命令面板模糊检索活跃与冷驱逐会话（总书 2.3） | 大小写不敏感子序列匹配（标题 / URL / session_id），连续命中加分；活跃与 `ColdEvicted` 会话都能被检索；`next`/`prev` 循环回绕；空查询返回全部 | ☑ 通过（`shell-hud`：`command_palette_fuzzy_search_active_and_evicted`） |
| D6 | 无头壳层会话接线（S9/D4 平台无关部分） | `ShellSession` 把平铺分屏 + 帧调度器 + 命令面板 + `HandoffDock` + `SplitDelegate` + `MemoryArbiter` 串成一个状态机：开窗格/派生 Agent 分屏/挂起接管/释放/外部逃生舱/冷驱逐后隐藏窗格不再参与帧调度 | ☑ 通过（`shell-app`：`shell_session_wires_handoff_delegate_and_palette`） |
| D7 | 多窗格合成显存预算与 GPU Fence（`shell-compositor`） | 单面字节 = 宽×高×4B/px×缓冲数（4K 单/双 ≈ 33/66MB，4K@2x 单/双 ≈ 132/265MB，默认 4 面 ≈ 1.06GB）；超预算/超活跃数时折叠窗格回退 `HeadlessNoOp`，强制合成窗格返回错误并登记冷驱逐请求；`present` 插入 GPU Fence，`wait_fence` 按序完成；`HeadlessNoOp` 不提交 GPU | ☑ 通过（`shell-compositor`：`surface_bytes_match_4k_math`、`budget_fallback_to_headless_and_cold_evict`、`gpu_fence_ordering_and_headless_no_submit`） |
| D8 | Stylo 规则切换器 + 遥测 HUD（总书 2.3） | 规则集循环切换（default → pure-reading → code-docs-two-column），支持逐窗格覆盖；遥测快照含 fps / 内存占用与预算 / 活跃与冷驱逐会话数 / 挂起数，`memory_ratio` 正确 | ☑ 通过（`shell-hud`：`style_switcher_and_telemetry_hud`） |
| D9 | 其余 `EmbedderControl` 覆盖层（总书 2.3） | `ContextMenu`（跳过 disabled + 回绕 + 确认/取消）、`SimpleDialog`（alert/confirm/prompt，prompt 可输入/退格）、`ColorPicker`（校验 `#rrggbb`、取消恢复原值）、`Tooltip`、`FilePicker`（单选覆盖/多选累积/空选择不可确认） | ☑ 通过（`shell-widgets`：`embedder_controls_state_machines`） |
| D10 | 全键盘平铺键位映射（总书 2.3） | `Keymap` 默认键位（`Ctrl+Shift+H/V` 分割、`Ctrl+Shift+W` 关闭、`Alt+H/J/K/L` 焦点、`Ctrl+Shift+=/-` 比例、`Ctrl+Shift+P` 命令面板、`Ctrl+F` 页内查找）；`ShellSession::apply_action` 驱动分割/关闭/焦点/比例/面板/查找 | ☑ 通过（`shell-app`：`keymap_and_full_keyboard_tiling`） |
| D11 | 工作区布局持久化（`shell-tiling`） | `Tiling`（`Rect`/`PaneId`/`Axis`/`Node`）可序列化为 JSON 并原样恢复：分割结构、比例、焦点窗格在 `save_json` → `load_json` 往返后保持一致 | ☑ 通过（`shell-tiling`：`workspace_persistence_roundtrip`） |
| D12 | `ShellSession` ↔ `shell-compositor` 合成面接线 | 开窗格/派生 Agent 分屏/键盘分割时 attach 合成面（`SurfaceSpec` 按窗格尺寸与预算）；关闭窗格/冷驱逐/外部逃生舱时 detach；`present` 插入 GPU Fence 且 `wait_fence` 按序完成（重复等待返回 false）；预算内合成面走 `SurfmanOffscreen`（超预算回退 `HeadlessNoOp` 见 D7） | ☑ 通过（`shell-app`：`shell_session_compositor_surfaces_and_fences`） |
| D13 | `ShellSession` 工作区保存/恢复（平铺树 + 窗格会话元数据） | `save_workspace` 输出含 `tiling` 与 `panes`（`pane/session_id/url/title/owner`）的 JSON；`load_workspace` 恢复平铺树、窗格元数据与帧调度器，恢复后可继续分割；兼容仅含平铺树的旧格式；非法 JSON 返回 false 且不破坏现有布局 | ☑ 通过（`shell-app`：`shell_session_workspace_save_and_restore`） |
| D14 | winit 0.30 真实窗口事件循环 smoke（S9/D4 部分） | 在 X11（Xvfb）下创建真实窗口；`ModifiersChanged` + `KeyboardInput` 解析 `Ctrl+Shift+H/V/W/P` 并驱动 `ShellSession::apply_action`（分割/关闭/命令面板）；`RedrawRequested` 中 `present` + `wait_fence` 完成 GPU Fence；可选经 `browserd-mcp` 控制面驱动真实 Servo `WebView` 并走 Handoff Dock 闭环；运行结束后打印汇总并正常退出（exit 0） | ☑ 通过（WSL2 Xvfb + xdotool：`frames=3113051 fences_ok=3113051 panes=4 active_surfaces=3`，4 个键位动作全部 `ok=true`，`dock_observed_poll=5 id=2097155`，`app_exit=0`；Windows 原生：`frames=347168 fences_ok=347168`，`dock window created/closed`，`app_exit=0`；MCP 联调：`navigate title="Winit Shell E2E" load_status=Complete`、`semantic.get_tree nodes=13 redacted=true leaked=false heading=true`、`handoff.release released=true was_suspended=true owner=human`、`restored=true`） |

**结论**：☑ **通过（本机可验证部分）**（D1–D14；D4 的 Handoff Dock 浮窗为真实 winit 窗口并用 surfman widget surface + GL 自绘内容，WSL2 Xvfb 与 Windows 原生均回读校验通过；S9 4 窗格 GPU 合成 pass 已在 Windows 原生 WGL（真实 GPU 驱动）实跑通过）　☐ 不通过

---

## 2. 实测记录（2026-12-28，Windows，`build.bat test --workspace`）

```text
shell-app        6 passed  (frame_scheduler_tiered_refresh, keychain_origin_binding,
                            shell_session_wires_handoff_delegate_and_palette, keymap_and_full_keyboard_tiling,
                            shell_session_compositor_surfaces_and_fences, shell_session_workspace_save_and_restore)
shell-compositor 3 passed  (surface_bytes_match_4k_math, budget_fallback_to_headless_and_cold_evict,
                            gpu_fence_ordering_and_headless_no_submit)
shell-hud        6 passed  (handoff_dock_takeover_and_external_escape, split_and_delegate_spawns_isolated_agent_session,
                            lease_aware_cold_eviction_and_backpressure, command_palette_fuzzy_search_active_and_evicted,
                            style_switcher_and_telemetry_hud, hud_state_snapshot)
shell-ime        3 passed
shell-tiling     4 passed  (candidate_rect_zero_offset, three_stage_transform_zero_offset, split_layout_and_close,
                            workspace_persistence_roundtrip)
shell-widgets    4 passed  (find_in_page_next_prev_wrap, select_popup_navigation, embedder_controls_state_machines,
                            widgets_state_snapshot)
合计 26 passed / 0 failed
```

**Linux 跨平台复测（WSL2 Ubuntu 24.04，2026-12-28）**：`cargo test --workspace` → 24 passed / 0 failed（与 Windows 一致）；2026-12-29 新增 2 个状态快照测试（`shell-hud::hud_state_snapshot`：HandoffDock 条目/Blocked-External + CommandPalette 模糊检索结果与选中项 + StyleSwitcher 全局/逐窗格 + TelemetryHud 内存占比的确定性 JSON 快照；`shell-widgets::widgets_state_snapshot`：FindState 指示器 `2/3` + SelectPopup/ContextMenu 跳过 disabled 与确认 + SimpleDialog prompt 输入 + ColorPicker 取消恢复 + Tooltip + FilePicker 多选 的确定性 JSON 快照）后 WSL2 复跑 **26 passed / 0 failed**。

**macOS CI（`macos-tests`，run 52452756487 与 52454213582，`macos-latest`，2026-12-29）**：`cargo test --workspace --locked` → **success**（22s / 20s，后者含 2 个状态快照测试）；Linux CI `linux-tests`（run 52454213587）亦 **success**（32s）。

**落盘代码**：`crates/shell-hud/src/lib.rs`（`HandoffDock` / `SplitDelegate` / `MemoryArbiter` / `EvictedSessionRecord` / `CommandPalette` / `StyleSwitcher` / `TelemetryHud`）、`crates/shell-app/src/lib.rs`（`ShellSession` 无头壳层接线 + 合成面 attach/detach/present/wait_fence）、`crates/shell-compositor/src/lib.rs`（`SurfaceBudget` / `Compositor` / GPU Fence）、`crates/shell-tiling/src/lib.rs`（`Tiling::save_json` / `load_json` 工作区持久化）。

**winit 0.30 真实窗口 smoke（WSL2 Ubuntu 24.04，Xvfb :97 + xdotool，2026-12-28）**

```text
cd /root/g3/human-shell/tools/winit-smoke && cargo build --offline
Xvfb :97 -screen 0 1024x768x24 &
export DISPLAY=:97; unset WAYLAND_DISPLAY
./target/debug/winit-smoke &
xdotool search --name "winit smoke" → 2097154
xdotool key ctrl+shift+h / ctrl+shift+v / ctrl+shift+w / ctrl+shift+p

[winit-smoke] window created id=WindowId(2097154)
[winit-smoke] key Ctrl+Shift+H -> SplitHorizontal ok=true panes=3
[winit-smoke] key Ctrl+Shift+V -> SplitVertical ok=true panes=4
[winit-smoke] key Ctrl+Shift+W -> ClosePane ok=true panes=3
[winit-smoke] key Ctrl+Shift+P -> TogglePalette ok=true panes=3
[winit-smoke] frames=563863 fences_ok=563863 panes=3 active_surfaces=2 actions=["Ctrl+Shift+H->SplitHorizontal:true", "Ctrl+Shift+V->SplitVertical:true", "Ctrl+Shift+W->ClosePane:true", "Ctrl+Shift+P->TogglePalette:true"]
app_exit=0
```

**winit-smoke + browserd-mcp + 真实 Servo WebView（WSL2，2026-12-28）**

```text
WINIT_SMOKE_MCP=/root/g3/servo-core/target/debug/browserd-mcp \
WINIT_SMOKE_BRIDGE=/root/g0c/target-linux/debug/servo-bridge \
WINIT_SMOKE_SPOOL=/tmp/winit-smoke-spool ./target/debug/winit-smoke

[winit-smoke] window created id=WindowId(2097154)
[winit-smoke] mcp session.create ok owner="human"
[servo-bridge] ready (accessibility tree active, multiprocess=false)
[winit-smoke] mcp navigate title="Winit Shell E2E" load_status="Complete"
[winit-smoke] mcp semantic.get_tree nodes=13 redacted=true leaked=false heading=true
[winit-smoke] key Ctrl+Shift+H -> SplitHorizontal ok=true panes=3
[winit-smoke] key Ctrl+Shift+V -> SplitVertical ok=true panes=4
[winit-smoke] key Ctrl+Shift+W -> ClosePane ok=true panes=3
[winit-smoke] key Ctrl+Shift+P -> TogglePalette ok=true panes=3
[winit-smoke] frames=2248279 fences_ok=2248279 panes=3 active_surfaces=2 actions=["Ctrl+Shift+H->SplitHorizontal:true", "Ctrl+Shift+V->SplitVertical:true", "Ctrl+Shift+W->ClosePane:true", "Ctrl+Shift+P->TogglePalette:true"]
[winit-smoke] mcp summary: title="Winit Shell E2E" nodes=13 redacted=true leaked=false heading=true
app_exit=0
```

**键位/命令面板/Handoff Dock 回归脚本（`tools/winit-smoke/regression.sh`，WSL2 Xvfb + xdotool，2026-12-29）**

```text
cd /root/g3/human-shell/tools/winit-smoke
./regression.sh                       # 纯键位回归（4s 退出）
WINIT_SMOKE_MCP=/root/g3/servo-core/target/debug/browserd-mcp \
WINIT_SMOKE_BRIDGE=/root/g0c/target-linux/debug/servo-bridge \
WINIT_SMOKE_SPOOL=/tmp/winit-smoke-spool ./regression.sh   # 追加 MCP / Handoff Dock 断言（15s 退出）

PASS: key Ctrl+Shift+H -> SplitHorizontal ok=true
PASS: key Ctrl+Shift+V -> SplitVertical ok=true
PASS: key Alt+H -> FocusLeft ok=true
PASS: key Ctrl+Shift+P -> TogglePalette ok=true
PASS: key Ctrl+Shift+W -> ClosePane ok=true
PASS: [winit-smoke] frames=
PASS: fences_ok=
PASS: mcp navigate title="Winit Shell E2E"
PASS: handoff.release released=true
PASS: restored=true
PASS: dock renderer frames=
REGRESSION_EXIT=0
```

> 脚本自动起 Xvfb（默认 `:99`，可用 `WINIT_SMOKE_DISPLAY` 覆盖）、`xdotool search --name "human-shell winit smoke"` 找窗口、`windowfocus` 后依次注入 `ctrl+shift+h` / `ctrl+shift+v` / `alt+h` / `ctrl+shift+p` / `ctrl+shift+w`，等待进程退出后逐条断言日志；MCP 模式另断言 `mcp navigate title="Winit Shell E2E"`、`handoff.release released=true`、`restored=true`、`dock renderer frames=`（本次实跑 `dock renderer frames=1 highlight_pixels=4920 total_pixels=43200`）。日志：`/tmp/winit-smoke-regression.log`。

**Handoff Dock 浮窗 + `handoff.release` 控制面闭环（WSL2 X11 + Windows 原生，2026-12-28）**

```text
# WSL2 Xvfb :97 + xdotool（同时轮询 xdotool search --name "Handoff Dock"）
[winit-smoke] window created id=WindowId(2097154)
[winit-smoke] mcp session.create ok owner="human"
[servo-bridge] ready (accessibility tree active, multiprocess=false)
[winit-smoke] mcp navigate title="Winit Shell E2E" load_status="Complete"
[winit-smoke] mcp semantic.get_tree nodes=13 redacted=true leaked=false heading=true
[winit-smoke] mcp agent session.create owner="agent:a7" whitelist=["docs.rs"]
[winit-smoke] mcp agent navigate blocked: rpc error: {"code":-32007,"message":"egress blocked: domain 127.0.0.1 not in SessionPolicy whitelist"}
[winit-smoke] dock entry session=agent-a7-s1 pane=PaneId(3) highlighted=true reason=rpc error: {...}
[winit-smoke] dock window created id=WindowId(2097155)
[winit-smoke] key Ctrl+Shift+H -> SplitHorizontal ok=true panes=4
[winit-smoke] key Ctrl+Shift+V -> SplitVertical ok=true panes=5
[winit-smoke] key Ctrl+Shift+W -> ClosePane ok=true panes=4
[winit-smoke] key Ctrl+Shift+P -> TogglePalette ok=true panes=4
[winit-smoke] dock release action=Some(HandoffRelease { session_id: "agent-a7-s1" }) entries=0
[winit-smoke] dock window closed
[winit-smoke] mcp handoff.release released=true was_suspended=true owner="human"
[winit-smoke] mcp session.list agent-a7-s1 owner="human" handoff_suspended=null restored=true
[winit-smoke] frames=3113051 fences_ok=3113051 panes=4 active_surfaces=3 actions=[...]
[winit-smoke] mcp summary: title="Winit Shell E2E" nodes=13 redacted=true leaked=false heading=true released=true was_suspended=true restored=true
app_exit=0
dock_observed_poll=5 id=2097155
dock_after_exit=

# Windows 原生（无 xdotool，浮窗由 1.5s 定时释放）
[winit-smoke] window created id=WindowId(4658516)
[winit-smoke] mcp session.create ok owner="human"
[winit-smoke] mcp navigate title="Winit Shell E2E" load_status="Complete"
[winit-smoke] mcp semantic.get_tree nodes=13 redacted=true leaked=false heading=true
[winit-smoke] mcp agent session.create owner="agent:a7" whitelist=["docs.rs"]
[winit-smoke] mcp agent navigate blocked: rpc error: {"code":-32007,...}
[winit-smoke] dock entry session=agent-a7-s1 pane=PaneId(3) highlighted=true reason=...
[winit-smoke] dock window created id=WindowId(1838774)
[winit-smoke] dock release action=Some(HandoffRelease { session_id: "agent-a7-s1" }) entries=0
[winit-smoke] dock window closed
[winit-smoke] mcp handoff.release released=true was_suspended=true owner="human"
[winit-smoke] mcp session.list agent-a7-s1 owner="human" handoff_suspended=null restored=true
[winit-smoke] frames=347168 fences_ok=347168 panes=3 active_surfaces=2 actions=[]
app_exit=0
```

**S9 直接 `RenderingContext` 接线（WSL2 Xvfb :97，2026-12-28）**

```text
[shell-servo-smoke] window created id=WindowId(2097154)
[shell-servo-smoke] readback pixels=480000 non_blank=480000 red=0
[shell-servo-smoke] frames=9700 fences_ok=9700 panes=2 active_surfaces=1 pixels=480000 non_blank=480000 red=477474 title="Shell Servo S9" load_status="Complete"
APP_EXIT=0

# Windows 原生（surfman WGL）
[shell-servo-smoke] window created id=WindowId(8851418)
[shell-servo-smoke] frames=7300 fences_ok=7301 panes=2 active_surfaces=1 pixels=480000 non_blank=480000 red=478239 title="Shell Servo S9" load_status="Complete"
APP_EXIT=0
```

**Handoff Dock 自绘内容（surfman widget surface + GL，WSL2 Xvfb :97 与 Windows 原生，2026-12-28）**

```text
# WSL2 Xvfb :97（surfman x11 后端，360x120）
[winit-smoke] dock window created id=WindowId(2097155)
[winit-smoke] dock renderer ready size=360x120
[winit-smoke] dock renderer frames=1 highlight_pixels=4920 total_pixels=43200
[winit-smoke] dock window closed
APP_EXIT=0

# Windows 原生（surfman WGL 后端，540x180）
[winit-smoke] dock window created id=WindowId(7605268)
[winit-smoke] dock renderer ready size=540x180
[winit-smoke] dock renderer frames=1 highlight_pixels=7440 total_pixels=97200
[winit-smoke] dock window closed
APP_EXIT=0
```

**说明**：本机为 Windows，D4 的 Handoff Dock 浮窗为真实 winit 窗口（创建/映射/关闭），并用 surfman widget surface + GL 自绘内容（清屏 + 顶部/左侧高亮条，`gl.read_pixels` 回读校验：WSL2 Xvfb `highlight_pixels=4920 total_pixels=43200`、Windows 原生 `highlight_pixels=7440 total_pixels=97200`，`APP_EXIT=0`）。`tools/winit-smoke` 与 `tools/shell-servo-smoke` 均为独立 workspace，不影响主 workspace 的 24 个测试。`tools/shell-servo-smoke` 在壳层进程内直接创建真实 Servo `WebView` 并用 `HeadlessTileContext`（surfman Generic + `RenderingContext`）承接 `webview.paint()`，`present` 到 `shell-compositor` 合成面并 `wait_fence` 完成 GPU Fence，回读红色页面像素 `red=477474`、`title="Shell Servo S9" load_status="Complete"`、`APP_EXIT=0`（无 panic/segfault）；Windows 原生（surfman WGL）同样实跑通过（`frames=7300 fences_ok=7301`、`red=478239`、`APP_EXIT=0`）；WSL2 追加真实 GL Fence 与 4 窗格 GPU 合成 pass（`gl_fences_ok=3540`、`composite_pixels=480000 composite_red=119377 composite_green=120000 composite_blue=120000 composite_yellow=120000`、`panes=5 active_surfaces=4`、`APP_EXIT=0`）；Windows 原生（surfman WGL，真实 GPU 驱动）重编后实跑 4 窗格 GPU 合成 pass 两次一致：`frames=1160/1220 fences_ok=1161/1221 gl_fences_ok=1161/1221 panes=5 active_surfaces=4 composite_pixels=480000 composite_red=119561 composite_green=120000 composite_blue=120000 composite_yellow=120000 title="Shell Servo S9" load_status="Complete"`、`APP_EXIT=0`。

**全量复跑（2026-12-29/30，fmt/clippy 后代码，WSL2 Ubuntu 24.04，Xvfb）**

```text
# tools/winit-smoke（重编后）
./regression.sh（纯键位）        → 7 项 PASS，REGRESSION_EXIT=0
WINIT_SMOKE_MCP=... ./regression.sh → 11 项 PASS（含 mcp navigate title="Winit Shell E2E"、handoff.release released=true、restored=true、dock renderer frames=），REGRESSION_EXIT=0
# tools/shell-servo-smoke（重编后，CARGO_TARGET_DIR=/root/g0c/target-linux）
[shell-servo-smoke] frames=5060 fences_ok=5060 gl_fences_ok=5060 panes=5 active_surfaces=4 pixels=480000 non_blank=480000 red=477474 composite_pixels=480000 composite_red=119377 composite_green=120000 composite_blue=120000 composite_yellow=120000 title="Shell Servo S9" load_status="Complete"
APP_EXIT=0
```

**说明**：`winit-smoke` 与 `shell-servo-smoke` 均用 fmt 后的 `human-shell` crate 重编并实跑通过（日志 WSL `/root/g3/sec4b.log`、`/tmp/winit-reg-keys.log`、`/tmp/winit-reg-mcp.log`）。

**Windows 原生复跑（2026-12-30，`D:/capy-build/` 重编后）**

```text
winit-smoke.exe（MCP + Handoff Dock，WINIT_SMOKE_MCP/BRIDGE/SPOOL）
  → EXIT=0；frames=523674 fences_ok=523674 panes=3 active_surfaces=2；dock renderer frames=1 highlight_pixels=7440 total_pixels=97200；handoff.release released=true was_suspended=true restored=true；nodes=13 redacted=true leaked=false heading=true
shell-servo-smoke.exe（surfman WGL，4 窗格 GPU 合成）
  → EXIT=0；frames=4700 fences_ok=4701 gl_fences_ok=4701 panes=5 active_surfaces=4 pixels=480000 non_blank=480000 red=478239 composite_pixels=480000 composite_red=119561 composite_green=120000 composite_blue=120000 composite_yellow=120000 title="Shell Servo S9" load_status="Complete"
```

**说明**：Windows 侧 `winit-smoke.exe`（2026-12-30 02:45 重编）与 `shell-servo-smoke.exe`（03:02 重编）均为 fmt 后 `human-shell` crate 重编后实跑通过（日志 `C:/tmp/e2e-win-rerun2.log`）。

