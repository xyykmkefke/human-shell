# Changelog

human-shell · 去标签化零拷贝原生桌面工作台与宿主外壳（项目二）

## Unreleased

### Tests

- `shell-tiling` 新增 4 个测试：四窗格网格分区无重叠且面积守恒（`four_pane_grid_partitions_window`）、2×2 网格四向焦点与边界（`focus_direction_grid_and_edges`）、关闭到单窗格与 `None`（`close_until_single_and_none`）、比例夹取与持久化（`ratio_clamped_and_resize_persists`）。
- `shell-ime` 新增 2 个测试：多窗格/缩放候选框零偏移与反向回环（`candidate_rect_multiple_panes_and_zoom`）、dead key 边界（`dead_key_edge_cases`）。
- `cargo test --workspace`：34 passed（Linux / Windows）。
- `shell-hud` 新增 2 个确定性测试：`command_palette_filtering_order_and_wrap`（空查询全量、大小写不敏感子序列匹配、URL 命中、无命中不越界、选中循环、状态更新）、`handoff_dock_multi_entry_state_snapshot`（多条目顺序快照、释放中间条目、外部逃生舱与 `blocked_external`、动作队列顺序与 drain）。

## v1.0.0 — 2026-12-29

### Highlights

- **Gate 2 第 1 项（S1–S9，本机可验证部分通过）**：
  - 平台无关核心：`shell-tiling`（二叉树平铺 + 三段式坐标 Device↔Window↔Screen 零偏移）、`shell-ime`（Preedit/Commit/Dismissed 状态机 + X11 dead-key + 候选框坐标）、`shell-widgets`（自研页内查找栏 + `<select>` 浮层 + ContextMenu/SimpleDialog/ColorPicker/Tooltip/FilePicker）、`shell-app`（逐 WebView 帧调度器 60/20/0fps + Keychain 来源绑定）、`shell-compositor`（`SurfaceBudget` / `HeadlessNoOp` 回退 / GPU Fence 排序）、`shell-hud`（命令面板 / 遥测 HUD / Stylo 规则切换）。
  - S8 输入法：Linux `fcitx5`（WSL2 Xvfb + fcitx5 5.1.7 + pinyin）与 `ibus`（ibus 1.5.29 + ibus-libpinyin 1.15.7）均通过，候选窗坐标零偏移；macOS 原生拼音待对应平台。
  - S9 壳层接线：`tools/shell-servo-smoke` 在 WSL2 Xvfb 与 Windows 原生 WGL（surfman 真实 GPU 驱动）直接接线真实 Servo `RenderingContext`，含真实 GL Fence 与 4 窗格 GPU 合成 pass（`composite_red=119561 composite_green=120000 composite_blue=120000 composite_yellow=120000`、`gl_fences_ok=1161`、`APP_EXIT=0`）。
- **Gate 3（D1–D14，本机可验证部分通过）**：
  - `Handoff Dock` 接管/外部逃生舱、`Split & Delegate`、租约感知 `Cold-Evicted` 内存仲裁与背压、`CommandPalette` 模糊检索、`ShellSession` 无头壳层接线、工作区保存/恢复（`Tiling::save_json/load_json` + 窗格会话元数据）。
  - `tools/winit-smoke`：winit 0.30 真实窗口事件循环 + 经 `browserd-mcp` 驱动真实 Servo `WebView`（`navigate` Complete、13 节点、脱敏）+ Agent 越域 `-32007` → Handoff Dock 真实浮窗（surfman widget surface + GL 自绘，`highlight_pixels=7440 total_pixels=97200`）→ `handoff.release` → 恢复；`tools/winit-smoke/regression.sh` 键位/命令面板/Handoff Dock 回归脚本（纯键位与 MCP 两种模式均 `REGRESSION_EXIT=0`）。
- **测试与 CI**：`cargo test --workspace` 26 passed（含 `hud_state_snapshot` / `widgets_state_snapshot` 确定性快照）；Linux CI `linux-tests.yml` 与 macOS CI `macos-tests.yml`（含 `tools/winit-smoke` `cargo check --locked`）均通过。

### Tests

- 单元/集成：shell-app 6、shell-compositor 3、shell-hud 6、shell-ime 3、shell-tiling 4、shell-widgets 4 = 26 passed（Windows 与 WSL2 Linux 一致）。
- 实跑：`tools/winit-smoke`（WSL2 Xvfb + Windows 原生）、`tools/winit-smoke/regression.sh`、`tools/shell-servo-smoke`（S9，WSL2 + Windows 原生 WGL）。
