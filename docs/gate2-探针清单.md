# Gate 2 第 1 项探针清单 —— OSR 壳层与输入法矩阵（`human-shell`）

> 对应：总书 **第五部分 Gate 2** 第 1 项、**2.2 多窗格合成/分级帧率**、**2.3 三段式坐标与嵌入壳层补全**
> 前置：Gate 0 全通；Gate 2 第 2 项（`browse-graph`）已通过
> 规则：只写证伪；每条判据 0/1 机器可判。
> 状态：◑ **进行中**（平台无关核心逻辑已落盘并通过单元测试；真实 macOS 拼音 / Linux `fcitx5`/`ibus` 输入法矩阵与 winit/servo 壳层接线待对应平台）　☐ 通过　☐ 不通过

---

## 1. 判据与探针表

| ID | 问的问题 | 0/1 判据 | 当前结果 |
| --- | --- | --- | --- |
| S1 | 三段式坐标变换（Device px ↔ Window px ↔ Screen px） | 任意 DPR / 屏幕缩放 / 多显示器原点下往返零偏移；输入法候选框与鼠标命中坐标一致 | ☑ 通过（`shell-tiling` 单元测试：`three_stage_transform_zero_offset`、`candidate_rect_zero_offset`） |
| S2 | 二叉树平铺布局与焦点跳转 | 分割/关闭/折叠/hjkl 焦点跳转/比例调整正确 | ☑ 通过（`shell-tiling`：`split_layout_and_close`） |
| S3 | 输入法状态机（`ImeEvent` + `InputMethodControl` + X11 dead-key 兼容） | 预编辑 → 提交 → 取消状态正确；dead-key 组合正确；候选框坐标经三段式变换零偏移 | ☑ 通过（`shell-ime`：`preedit_commit_dismissed`、`dead_key_compat`、`candidate_rect_zero_offset`） |
| S4 | 自研页内查找栏（Find-in-Page） | 大小写不敏感、不重叠、中文可查、next/prev 循环回绕、`n/m` 指示 | ☑ 通过（`shell-widgets`：`find_in_page_next_prev_wrap`） |
| S5 | `<select>` 下拉浮层 | 上下移动跳过 disabled 并回绕；确认返回选中下标；取消保持原选中项 | ☑ 通过（`shell-widgets`：`select_popup_navigation`） |
| S6 | 逐 `WebView` 帧调度器（分级刷新率） | 聚焦窗格 60fps、可见非聚焦 20fps、隐藏窗格不渲染；切换焦点后节拍随之变化 | ☑ 通过（`shell-app`：`frame_scheduler_tiered_refresh`） |
| S7 | OS Keychain 来源绑定填充 | 仅当聚焦帧精确 `ImmutableOrigin`（scheme + host + 非默认端口）与凭据绑定来源一致时返回凭据；换端口/换 scheme/子域拒绝 | ☑ 通过（`shell-app`：`keychain_origin_binding`） |
| S8 | 平台/输入法测试矩阵（macOS 原生拼音、Linux `fcitx5`/`ibus` 三段式坐标零偏移） | 在 macOS 与 Linux 桌面 + 真实输入法下实跑零偏移 | ☐ 待对应平台（本机为 Windows，无法运行 macOS 拼音 / Linux `fcitx5`/`ibus`） |
| S9 | winit/servo 壳层接线（`shell-app` 事件循环、`shell-compositor` GPU Fence 合成、`shell-hud`） | 真实窗口 + 4 窗格合成 + 覆盖层渲染 | ☐ 待做（需在对应平台联调 `servo-core` 的 `WebView` / `RenderingContext`） |

**结论**：◑ 进行中（S1–S7 通过；S8–S9 待对应平台/联调）　☐ 通过　☐ 不通过

---

## 2. 实测记录（2026-12-28，Windows，`build.bat test --workspace`）

```text
shell-app     2 passed  (frame_scheduler_tiered_refresh, keychain_origin_binding)
shell-ime     3 passed  (preedit_commit_dismissed, dead_key_compat, candidate_rect_zero_offset)
shell-tiling  3 passed  (split_layout_and_close, three_stage_transform_zero_offset, candidate_rect_zero_offset)
shell-widgets 2 passed  (find_in_page_next_prev_wrap, select_popup_navigation)
```

**落盘代码**：`crates/shell-tiling/src/lib.rs`（二叉树平铺 + 三段式坐标变换）、`crates/shell-ime/src/lib.rs`（IME 状态机 + dead-key 兼容 + 候选框坐标）、`crates/shell-widgets/src/lib.rs`（页内查找 + `<select>` 浮层状态）、`crates/shell-app/src/lib.rs`（逐 `WebView` 帧调度器 + Keychain 来源绑定）。

**说明**：本机为 Windows，S8 的真实 macOS 原生拼音与 Linux `fcitx5`/`ibus` 输入法矩阵无法在本机验证；S9 的 winit/servo 壳层接线需要在对应平台联调 `servo-core` 的 `WebView` / `RenderingContext` 后补验。
