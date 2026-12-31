# Changelog

human-shell · 去标签化零拷贝原生桌面工作台与宿主外壳（项目二）

## Unreleased

### Features

- 新增日常入口 `tools/shell-launch`（M1–M4）：`shell-launch [url] [--frames N] [--seconds S] [--title TEXT] [--workspace PATH] [--mcp PATH --bridge PATH --spool DIR] [--auto-release-ms N]`。
  - M1：真实 winit 窗口 + `ShellSession` + 进程内 Servo `RenderingContext` 渲染页面、窗口标题跟随页面标题、GL Fence 与像素回读；WSL2 Xvfb 实跑 `https://example.com/` → `frames=15620 non_blank=479931 complete=true title="Example Domain" load_status="Complete" exit=0`，红色 data 页 → `red=477555 exit=0`。
  - M2：输入模式 `Normal/Address/Find/Palette`；`Ctrl+L` 地址栏（无 scheme 的 localhost/127.0.0.1 补 `http://`，其余补 `https://`，Enter 导航）、`Ctrl+F` 页内查找（JS 统计 `document.body.innerText` 命中数）、`Ctrl+Shift+P` 命令面板（8 命令 + 模糊过滤/上下选择/回车执行）；4px 模式色条顶栏（普通深灰 / 地址栏橙 / 查找青 / 面板紫），输入文本显示在窗口标题；文本模式中全局 chord 仍生效。
  - M3：平铺键位（`Ctrl+Shift+H/V/W`、`Alt+H/J/K/L`、`Ctrl+Shift+=/-`）经 `Keymap`/`ShellSession::apply_action` 驱动；`--workspace PATH` 启动 `load_workspace`、退出/保存命令写回 `workspace.json`（重启往返 `panes=3 focused=3`）。
  - M4：`--mcp/--bridge/--spool` 时后台线程经 `browserd-mcp` stdio JSON-RPC 驱动 `servo-bridge`：Agent 白名单 `docs.rs` 越域 `-32007` → `HandoffDock` 条目 + 独立 winit 浮窗 `Handoff Dock` → 自动 `release_handoff` → `handoff.release released=true was_suspended=true` → `session.list … restored=true`。
  - 多窗格渲染：每个平铺窗格各自持有一个 Servo `WebView` + `HeadlessTileContext`（尺寸=平铺 rect），主画面按 layout 用 CPU 拼接各窗格回读（`composite views=… panes=… composited=… red=… blue=…`，布局/红蓝存在性变化时记一行）；fresh 启动复用初始窗格（1 窗格），分割/关闭/工作区恢复实时建删 WebView（`view created pane=…`）。
  - 页内查找升级：JS `TreeWalker` 统计全部文本节点命中，`Range`/`Selection` 选中当前命中并 `scrollIntoView({block:'center'})`，Enter 循环下一个命中；日志 `find query="…" count=N index=K scrollY=Y`（实测 3 处命中 `index=0 scrollY=0` → Enter → `index=1 scrollY=949`）。
  - 回归脚本 `tools/shell-launch/regression.sh`（Xvfb + xdotool）：M2+M3+M4 全 PASS，`LAUNCH_REGRESSION_EXIT=0`（3 命中查找滚动、红/蓝两页分屏 `composite views=2 … red=237428 blue=237286`、`view created pane=2/3`、`workspace roundtrip (panes=2 focused=1)`）；`cargo fmt -- --check` 0 差异。设计/实跑记录见 `docs/DAILY_DRIVER.md`。
  - M5（Windows 原生 WGL）：Windows 侧用 servo v0.9.0 tarball（`d3c09dcb1`）+ 完整 gate 补丁链（与 WSL fork 33 个改动文件 md5 一致）+ `MOZJS_ARCHIVE` 预编译 Spidermonkey 构建出 `shell-launch.exe`（`D:/capy-build/servo-target/debug/shell-launch.exe`）；原生实跑 `https://example.com/` → `frames=4760 fences_ok=4761 gl_fences_ok=4761 panes=1 views=1 pixels=480000 non_blank=479564 complete=true title="Example Domain" load_status="Complete" exit=0`，红色 data 页 → `red=476118 complete=true exit=0`，红/蓝两窗格工作区恢复 → `views=2 composited=2 red=238400 blue=240000 panes=2 complete=true exit=0`。
  - 跨平台 DPI：窗口改用 `PhysicalSize::new(800, 600)` 创建、离屏合成画布固定 800×600、忽略 `WindowEvent::Resized`（修复 Windows 1.5× 缩放下 surfman WGL surface resize 导致只合成半屏 240000 像素的问题）。
  - **窗口真正上屏（`WindowPresenter`）**：surfman `SurfaceType::Widget`（原生窗口句柄）+ 800×600 RGBA8 画布纹理 + FBO，每帧 `glTexSubImage2D` → `glBlitFramebuffer` 铺满窗口 → 默认帧缓冲回读统计（`present frames=… size=… red=… blue=… bright=… total=…`）→ `present_bound_surface` swap；`Resized` 走 `resize_bound_surface` 同步窗口物理尺寸（画布固定 800×600，输入坐标按窗口尺寸映射）。
  - **输入路由**：winit `CursorMoved`/`MouseInput`/`MouseWheel`/`KeyboardInput`/`Ime` → 命中窗格（`session.layout()` + `PaneTransform::window_to_device`）→ `InputEvent::MouseMove/MouseLeftViewport/MouseButton/Wheel/Keyboard/Ime` 发给对应 WebView；点击切换聚焦窗格并同步 `WebView::set_focused`；Normal 模式除应用 chord 外的按键/字符直接输入页面。
  - **自绘文字 UI**：新增 `ab_glyph 0.2` 依赖 + 系统字体（Windows `consola.ttf`/`segoeui.ttf`/`msyh.ttc`，Linux `DejaVuSans.ttf`/NotoSansCJK，`SHELL_LAUNCH_FONT` 可覆盖）；18px 模式顶栏渲染 `NORMAL <url>` / `ADDR: …` / `FIND: … n/N` / `PALETTE: …` 与右侧 HUD `panes/views/frames/focused`，命令面板展开结果列表（选中高亮）。
  - **查找高亮升级**：DOM `<mark id="__shellFindMark">` 包裹当前命中（页面内真实高亮、下次查找还原旧 mark）+ `scrollIntoView({block:'center'})`；读取 mark `getBoundingClientRect` 与 `scrollY`，日志 `find query="…" count=N index=K scrollY=Y rect=(x,y,w,h)`，CPU 叠加层再画半透明黄框。
  - **Handoff Dock 自绘**：Dock 窗口接 `WindowPresenter`（360×120 画布），绘制 `HANDOFF DOCK`、session、原因、`[Enter] release auto-release Nms` 与橙色高亮条；Dock 窗口 Enter 立即释放、Esc 走外部逃生舱并释放；日志 `dock presenter ready`、`dock present size=360x120 canvas=360x120 highlight_pixels=2651 total_pixels=43200 bright=148`。
  - 回归 `tools/shell-launch/regression.sh` 增补：上屏 `present` 断言、滚轮/点击/键盘输入（`page title="Scroll:…"`、`mouse button=Primary action=Down pane=1 x=80 y=55`、`page title="Typed:abc"`）、查找 `rect=(…)`、Dock 自绘断言；WSL2 普通/MCP 两模式 `LAUNCH_REGRESSION_EXIT=0`，Windows 原生上屏/多窗格实拍 `screenshots/03-shell-launch-windows-multipane.png`。
  - **动态画布 + 窗口缩放重排**：`App` 持有 `canvas_w/canvas_h/ui_scale`，`Resized` 同步 `session.window`、`WindowPresenter::resize`（重建纹理/FBO + `resize_bound_surface`）与 `sync_views()`；每窗格离屏 `HeadlessTileContext::resize` 改为重建 surfman `Generic` surface（`resize_bound_surface` 对 Generic surface 在 WSL 报 `NoWidgetAttached`、Windows 不真正重绘），`webview.resize` 触发新尺寸重绘；`readback_composite`/`draw_ui_overlay`/输入坐标全部按动态画布与 `ui_scale` 计算（日志 `ui scale=… initial=WxH`、`presenter resized physical=WxH canvas=WxH`、`view resized pane=… size=WxH`、`present … canvas=WxH`）。
  - **历史后退/前进/重载**：`history_back()`/`history_forward()`/`reload_focused()`（`WebView::can_go_back/go_back(1)/can_go_forward/go_forward(1)/reload()`），Normal 模式 `Alt+Left`/`Alt+Right`/`Ctrl+R` 与命令面板 `cmd:back`/`cmd:forward`（共 10 命令）/`cmd:reload` 触发；`step()` 同步聚焦 view `url()` 变化到 `current_url`/pane.url（日志 `page url=…`、`history back can=… pane=…`、`history forward can=… pane=…`、`reload pane=…`）。
  - **悬停状态栏**：聚焦 WebView `status_text()` 非空时在画布底部绘制深色状态条 + 链接 URL 文本（按 `ui_scale` 缩放）。
  - 回归 `tools/shell-launch/regression.sh` 增补：窗口缩放 `1000x700`（`presenter resized physical=1000x700 canvas=1000x700`、`view resized pane=1 size=1000x700`、缩放后重绘 `present … total=700000`）、红/蓝分屏 `pixels=700000`、历史 `Alt+Left`/`Alt+Right` 与 `Ctrl+R` 断言；WSL2 普通/MCP 两模式 `LAUNCH_REGRESSION_EXIT=0`；Windows 原生窗口 `MoveWindow` 缩放 `1478x994` 后两窗格重绘 `non_blank=1469132 red=734566 blue=734566 exit=0`。
  - **事件驱动空闲循环（省 CPU）**：`Servo` 的 `event_loop_waker` 从 `NoopWaker` 换成基于 winit `EventLoopProxy` 的 `WinitWaker`；交互模式（未传 `--frames/--seconds`）设置 `ControlFlow::Wait`（Handoff Dock 倒计时用 `WaitUntil(deadline)`），仅在 Servo 新帧 / 输入 / 缩放 / 模式切换（`any_dirty`/`ui_dirty`/`dock_dirty`）时合成与上屏，空闲时 `about_to_wait` 休眠 4ms 规避 X11/Xvfb 下 winit 的空转；WSL2 交互空闲主线程 CPU 由 3s 窗口 2.60s 降到 0.18s（约 -93%），Windows 交互 8s 累计 CPU 由 9.39s 降到 1.17s（`frames=22 present=7 exit=0`）；`--frames/--seconds` 测试模式保持 `Poll` 快速循环与原有日志节奏。
  - **Ctrl+Q 退出**：Normal 与文本模式 `Ctrl+Q` → `pending_quit` → `finish`（保存工作区并打印摘要，`key Ctrl+Q -> quit`、`exit=0`）；交互模式 `RedrawRequested` 也标记 `ui_dirty` 以便窗口被遮挡/恢复后重绘。
  - 回归 `tools/shell-launch/regression.sh` 新增交互模式阶段（无自动退出参数启动 → `Ctrl+Q`）：断言 `present frames=1 size=800x600 canvas=800x600`、`key Ctrl+Q -> quit`、`frames=[1-9]… complete=true title="Shell Launch Regression" … exit=0`；WSL2 普通/MCP 两模式 `LAUNCH_REGRESSION_EXIT=0`。
  - **IME 预编辑 + 候选框定位**：`Ime::Preedit` 经状态机（Start/Update/End，`ime_composition` 单测覆盖）转发为 `ImeEvent::Composition`；`Ime::Commit` 在 Normal 模式转发 `ImeEvent::Commit` 给页面，在 Address/Find/Palette 模式插入自绘输入缓冲并在顶栏显示 `[preedit]`；`LaunchDelegate::show_embedder_control(InputMethod)` 记录 `ime control pane=… type=… position=(x,y,w,h)`，`step()` 经平铺窗格原点映射调用 `window.set_ime_cursor_area`（日志 `ime cursor area x=… y=… w=… h=…`；文本模式定位到顶栏输入区），`hide_embedder_control` 清理并记 `ime cursor area cleared`。
  - **右键菜单（Servo ContextMenu → 自绘）**：`EmbedderControl::ContextMenu` 捕获到窗格控制槽，`sync_controls()` 生成菜单状态（`context menu open pane=1 items=7 labels=["Cut", "Copy", "Paste", "Select All", "Back", "Forward", "Reload"]`），画布叠加层绘制菜单与选中高亮；`Up/Down/Enter/Esc` 与鼠标点击命中（`context_menu_rects`）驱动 `ContextMenu::select(action)` / `dismiss()`（`context menu select … action=…` / `context menu dismiss pane=…`）。
  - **剪贴板 + 拖选 + 链接点击**：新增 `arboard = "3"`（lockfile 已有 3.7.0，离线可构建）并实现 `ShellClipboard: ClipboardDelegate`（系统剪贴板 + 内存回退，日志 `clipboard set/get/clear text_len=…`）；页面 `Ctrl+C/V/X/A` 经 Servo 走该 delegate，自绘地址栏/查找/面板支持 `Ctrl+C/X/V`；回归新增拖选文本 → `Ctrl+C` → 点击输入框 → `Ctrl+V`（`clipboard set text_len=15` → `clipboard get text_len=15` → `page title="Typed:abclect-me-text mo"`）与链接点击导航（`page title="Red Pane"` → `Alt+Left` 返回）。
  - **Windows 输入自动化**：新增 `tools/shell-launch/win-input-test.ps1` + `win-input-page/`（`SetProcessDPIAware` + `ClientToScreen` + `SetCursorPos` + `mouse_event` + `keybd_event`/`VkKeyScan`）；Windows 原生实跑覆盖拖选/剪贴板（`clipboard set/get text_len=18` → `Typed:lect-me-text more`）、IME control/cursor area、右键菜单 + Esc、`Ctrl+L` 地址栏（Windows 下键入经 `ime commit ui mode=address text="http://127.0.0.1:8789/red.html"` 进入地址栏）→ Enter 提交 → `page title="Red Page"` → `Alt+Left` `history back can=true` → `Ctrl+Q` `exit=0`。
  - 单测：`cargo test --offline --bin shell-launch` 2 passed（`ime_composition_state_machine`、`normalize_url_rules`）；回归新增 `ime control` / `ime cursor area` / 剪贴板 / 右键菜单 / 链接断言，WSL2 普通 + MCP `LAUNCH_REGRESSION_EXIT=0`。
  - **GPU 合成（共享 GL 上下文 + 窗格 FBO 纹理 blit）**：`SharedGl` 在窗口 widget surface 上建单一 surfman 设备/上下文；每个窗格改用 `GpuPaneContext`（共享上下文 + 自有 RGBA8 纹理/FBO，`resize` 重建 FBO 触发 Servo 重绘，替代原 `HeadlessTileContext`）；`GpuPresenter` 把各窗格 FBO 以 `glBlitFramebuffer` 直接合成到窗口 widget surface（不再逐窗格 `glReadPixels` + CPU 拼接 + 整幅纹理上传），UI 叠加层改为透明 RGBA 缓冲（`blend_over` source-over，兼容不透明 Dock 画布）上传纹理后用 GLSL 150/300 es 着色器以 `SRC_ALPHA/ONE_MINUS_SRC_ALPHA` 混合绘制；窗口帧缓冲回读仅用于 `composite`/`present` 统计日志与测试断言（`pixels=… non_blank=… red=… blue=…`）；`connection()/adapter()` 返回 `None`（WebGL external image 不可用，其余渲染/输入/查找/菜单/Dock 不受影响）。WSL2 普通 + MCP 回归 `LAUNCH_REGRESSION_EXIT=0`（`composite views=2 panes=2 composited=2 pixels=700000 red=337970 blue=339886`、`present frames=… red=337970 blue=339886 bright=2142`）；Windows 原生 `example.com` `frames=4210 … exit=0`、红/蓝两窗格 `red=229200 blue=229200 exit=0`、`MoveWindow` 1478×994 `red=714613 blue=714613 exit=0`、`win-input-test.ps1` 全流程 `exit=0`、交互空闲 8s CPU 0.5s；`cargo test --bin shell-launch` 2 passed。

### CI

- 新增 `windows-tests.yml`（Windows `cargo test --workspace --locked`）与 `audit.yml`（`cargo audit`）；首次运行均 success。
- 新增 `coverage.yml`（`cargo llvm-cov --workspace --locked --lcov --fail-under-lines 90`，上传 `lcov.info`；行覆盖 **96.1%（2751/2864）**，run 52900973523 success）与 `release.yml`（tag `v*` 构建 `winit-smoke.exe` 并挂到 GitHub Release；dispatch run 52900607489 success）。
- **tag 触发的 Release（`v1.3.1`）**：`release.yml run 52947979038 success，自动创建 Release 并上传 `human-shell-x86_64-pc-windows-msvc.zip`（489887 B）；随后经 API 上传 `shell-launch.exe`（188207616 B，Windows x86_64 单文件，仅依赖系统 DLL + VC++ 运行库 `MSVCP140`/`VCRUNTIME140`）并验证资产下载（HTTP 206，`MZ` 头）；Release notes 替换为策划文案（`C:/tmp/rel-hs-131.md`）；根仓 `v3.7.1`（`8ca53c7`）tag 与 Release 已创建（`C:/tmp/rel-root-371.md`）。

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
