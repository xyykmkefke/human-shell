# Changelog

human-shell · 去标签化零拷贝原生桌面工作台与宿主外壳（项目二）

## Unreleased

### Features

- 新增日常入口 `tools/shell-launch`（M1）：`shell-launch [url] [--frames N] [--seconds S] [--title TEXT]` 创建真实 winit 窗口，`ShellSession` 单窗格 + 进程内 Servo `RenderingContext` 渲染页面、窗口标题跟随页面标题、GL Fence 与像素回读，自动退出模式输出 `[shell-launch] frames=… non_blank=… red=… complete=… title=… load_status=… exit=…`。WSL2 Xvfb 实跑：`https://example.com/` → `frames=15620 non_blank=479931 complete=true title="Example Domain" load_status="Complete" exit=0`；红色 data 页 → `red=477555 exit=0`。设计见 `docs/DAILY_DRIVER.md`（M2–M5 待做）。

### CI

- 新增 `windows-tests.yml`（Windows `cargo test --workspace --locked`）与 `audit.yml`（`cargo audit`）；首次运行均 success。
- 新增 `coverage.yml`（`cargo llvm-cov --workspace --locked --lcov --fail-under-lines 90`，上传 `lcov.info`；行覆盖 **96.1%（2751/2864）**，run 52900973523 success）与 `release.yml`（tag `v*` 构建 `winit-smoke.exe` 并挂到 GitHub Release；dispatch run 52900607489 success）。

### Docs

- 新增 `docs/DAILY_DRIVER.md`：日常入口 `tools/shell-launch` 设计稿（真实窗口 + 地址栏 + `ShellSession` + `browserd-mcp` 接线，M1–M5 里程碑）。

### Tests

- `shell-tiling` 新增 4 个测试：四窗格网格分区无重叠且面积守恒（`four_pane_grid_partitions_window`）、2×2 网格四向焦点与边界（`focus_direction_grid_and_edges`）、关闭到单窗格与 `None`（`close_until_single_and_none`）、比例夹取与持久化（`ratio_clamped_and_resize_persists`）。
- `shell-ime` 新增 2 个测试：多窗格/缩放候选框零偏移与反向回环（`candidate_rect_multiple_panes_and_zoom`）、dead key 边界（`dead_key_edge_cases`）。
- `shell-hud` 新增 `palette_empty_query_state_and_style_overrides`（空查询保持插入顺序、大小写不敏感子序列、无命中 `next/prev` 不 panic、`set_state` 更新与未知会话 no-op、`StyleSwitcher` 全局循环与每窗格覆盖回退）。
- `shell-tiling` 新增 `rect_helpers_and_zero_size_layout`（`Rect::contains` 边界与 `center`、单窗格 `close_focused()==None`、零尺寸窗口布局、关闭后恢复整窗几何）。
- `shell-ime` 新增 `dismissed_keeps_dead_key_and_empty_or_multi_commit`（`Dismissed` 保留 dead key 待组合、空提交输出 dead 字符、多字符提交不组合）。
- `shell-widgets` 新增 `find_all_non_overlapping_and_empty_edges`（不重叠匹配、空查询/空文本/长查询、中文）与 `select_popup_empty_all_disabled_and_color_edges`（空选项与全禁用选项 `move_highlight`/`confirm`、全禁用 `ContextMenu`、`ColorPicker` 非法初值回退与十六进制规范化）。
- `cargo test --workspace`：**39 passed（Linux / Windows）**；`cargo fmt --all -- --check` 0 差异、`cargo clippy --workspace --all-targets -- -D warnings` 0 警告（WSL2 与 Windows 原生各复跑）。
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
