# human-shell · 工作文件夹

> **项目二**：去标签化零拷贝原生桌面工作台与宿主外壳
> **状态**：已立项（v3.4）·　**启动条件：Gate 0 通过**（Gate 0 已含「最小版 human-shell」）　|　**Gate 2 第 1 项 ◑ 进行中**（2026-12-28）：平台无关核心逻辑（三段式坐标 / 平铺 / IME 状态机 / 页内查找 / `<select>` 浮层 / 逐 WebView 帧调度器 / Keychain 来源绑定）已落盘并通过单元测试，详 [`docs/gate2-探针清单.md`](docs/gate2-探针清单.md)；真实 macOS 拼音 / Linux `fcitx5`/`ibus` 矩阵与 winit/servo 壳层接线待对应平台　|　**Gate 3（`human-shell` 侧）◑ 平台无关核心通过**（2026-12-28）：`Handoff Dock` 接管/外部逃生舱、`Split & Delegate`、租约感知 `Cold-Evicted` 内存仲裁与背压、工作区布局持久化、`ShellSession` ↔ `shell-compositor` 合成面与 GPU Fence 接线，详 [`docs/gate3-探针清单.md`](docs/gate3-探针清单.md)
> **立项书**：[立项说明书.md](立项说明书.md)　|　总书：[co-driving-browser/00-总书/个人人机共驾浏览器集群-立项总书-v3.4.md](https://github.com/xyykmkefke/co-driving-browser/blob/main/00-总书/个人人机共驾浏览器集群-立项总书-v3.4.md)

- **交付形态**：集群主可执行程序（静态链接 `servo-core` 主进程库，启动时经继承的匿名 `socketpair` 接收唯一 `Human` 能力令牌）
- **架构特征**：无窗口守护 / 多窗格图形双模切换 · GPU Fence 零拷贝合成 · 全键盘流 · 三段式坐标映射

## 目录约定（Gate 0 通过后创建）

```text
crates/shell-app/          # 事件循环（winit）/ 全局热键 / 守护驻留 / 窗口生命周期
crates/shell-compositor/   # 多窗格 SurfmanOffscreenTile 合成 / GPU Fence / 显存预算
crates/shell-tiling/       # 二叉树平铺 / 工作区持久化 / 三段式坐标
crates/shell-ime/          # 输入法桥接（ImeEvent / InputMethodControl / X11 isComposing）
crates/shell-widgets/      # OSR 覆盖层（EmbedderControl::{SelectElement,ContextMenu,FilePicker,ColorPicker,Tooltip,InputMethod,SimpleDialog}）
crates/shell-hud/          # 命令面板 / 遥测 HUD / Stylo 规则切换 / Handoff Dock / 探索树
```

## 已落盘（Gate 2 第 1 项，2026-12-28）

```text
crates/shell-tiling    # 二叉树平铺布局 + 三段式坐标变换（Device px ↔ Window px ↔ Screen px，零偏移）
crates/shell-ime       # IME 状态机（Preedit/Commit/Dismissed）+ X11 dead-key 兼容 + 候选框坐标
crates/shell-widgets   # 自研页内查找栏 + <select> 下拉浮层 + ContextMenu/SimpleDialog/ColorPicker/Tooltip/FilePicker 状态机
crates/shell-app       # 逐 WebView 帧调度器（聚焦 60fps / 非聚焦 20fps / 隐藏 0fps）+ Keychain 来源绑定
docs/gate2-探针清单.md  # S1–S7、S9 本机可验证部分通过（tools/shell-servo-smoke 直接 RenderingContext 接线 + 真实 GL Fence + 4 窗格 GPU 合成 pass，WSL2 Xvfb 与 Windows 原生 WGL 均实跑）；S8 Linux fcitx5 + ibus 部分通过（WSL2 Xvfb + fcitx5 pinyin / ibus-libpinyin），macOS 拼音待对应平台
```

`build.bat test --workspace`：26 个单元测试全过（shell-app 6、shell-compositor 3、shell-hud 6、shell-ime 3、shell-tiling 4、shell-widgets 4；含 2 个确定性状态快照测试 `hud_state_snapshot` / `widgets_state_snapshot`）；Linux CI（`linux-tests`，run 52454213587）与 macOS CI（`macos-tests`，run 52454213582）均通过。

## 已落盘（Gate 3 `human-shell` 侧平台无关核心，2026-12-28）

```text
crates/shell-hud       # HandoffDock（接管浮窗 + 外部逃生舱 + Blocked-External）
                       # SplitDelegate（一键派生 Agent-Owned 会话 + 侧边分屏 + 进度/摘要回传）
                       # MemoryArbiter（租约感知 Cold-Evicted LRU 仲裁 + ResourceExhausted 背压 + EvictedSessionRecord < 1KB）
                       # CommandPalette（模糊检索活跃与冷驱逐会话）+ StyleSwitcher（Stylo 规则切换）+ TelemetryHud
crates/shell-app       # ShellSession 无头壳层接线（平铺 + 帧调度 + 命令面板 + HandoffDock + SplitDelegate + MemoryArbiter + 合成面 attach/detach/present/wait_fence）+ Keymap 全键盘平铺动作
crates/shell-compositor # SurfaceBudget（4K@2x 显存预算）/ HeadlessNoOp 回退 / 冷驱逐请求 / GPU Fence 排序
crates/shell-tiling    # Tiling::save_json / load_json 工作区布局持久化
crates/shell-app       # ShellSession::save_workspace / load_workspace（平铺树 + 窗格会话元数据）
docs/gate3-探针清单.md  # D1–D14 通过（本机可验证部分）；D4 浮窗用 surfman widget surface + GL 自绘内容（WSL2/Windows 回读校验通过）；S9 4 窗格 GPU 合成 pass 在 Windows 原生 WGL（真实 GPU 驱动）实跑通过
tools/winit-smoke/regression.sh  # 键位/命令面板/Handoff Dock 回归脚本（WSL2 Xvfb + xdotool；纯键位与 MCP 两种模式均 REGRESSION_EXIT=0）
```

## 下一步

1. **Gate 2 第 1 项收口**：在 macOS / Linux 桌面 + 真实输入法下跑 S8 矩阵（Linux `fcitx5` 已在 WSL2 Xvfb 通过；S9 直接 `RenderingContext` 接线 + 真实 GL Fence + 4 窗格 GPU 合成 pass 已由 `tools/shell-servo-smoke` 在 WSL2 Xvfb 与 Windows 原生 WGL 实跑通过）。
2. **Gate 3 收口**：D4 真实窗口、控制面闭环与 `Handoff Dock` 自绘内容已由 `tools/winit-smoke` 在 WSL2 Xvfb 与 Windows 原生实跑通过；S9 4 窗格 GPU 合成 pass 已在 Windows 原生 WGL 实跑通过。

> 注意：上游 0.9 无下载子系统、无 find-in-page API（见立项书 2.3），两项是 fork 新增工作项。

内容由AI生成

---
AIGC:
  Label: "1"
  ContentProducer: 001191340100MA8QP9WJ5400000
  ProduceID: cca8523b-7473-4501-a25b-4e8e18ed81ff:349edf27-1c83-4bad-a38b-7a1f87fde4a2
  ReservedCode1: ""
  ContentPropagator: 001191340100MA8QP9WJ5400000
  PropagateID: cca8523b-7473-4501-a25b-4e8e18ed81ff:349edf27-1c83-4bad-a38b-7a1f87fde4a2
  ReservedCode2: ""
---
