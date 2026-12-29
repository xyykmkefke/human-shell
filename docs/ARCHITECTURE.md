# human-shell 架构（ARCHITECTURE）

> 项目二 · 去标签化零拷贝原生桌面工作台与宿主外壳（winit 壳层 + GPU 合成 + IME + Handoff Dock）

## 组件图

```mermaid
flowchart TB
  subgraph Input["输入"]
    KB["全键盘流<br/>ctrl+shift+h/v · alt+h · ctrl+shift+p/w"]
    IME["IME（fcitx5 / ibus / winit XIM）"]
    XD["xdotool（回归脚本）/ 真实键盘"]
  end

  subgraph App["crates/shell-app"]
    LOOP["winit 0.30 事件循环"]
    SCHED["逐 WebView 帧调度器<br/>聚焦 60fps / 非聚焦 20fps / 隐藏 0fps"]
    SESS["ShellSession<br/>平铺 + 帧调度 + 命令面板 + HandoffDock + SplitDelegate + MemoryArbiter"]
    KEYMAP["Keymap 全键盘平铺动作"]
    WS["save_workspace / load_workspace"]
  end

  subgraph Tiling["crates/shell-tiling"]
    TREE["二叉树平铺布局"]
    COORD["三段式坐标<br/>Device px ↔ Window px ↔ Screen px（零偏移）"]
    PERSIST["save_json / load_json"]
  end

  subgraph Comp["crates/shell-compositor"]
    TILES["SurfmanOffscreenTile 多窗格合成"]
    FENCE["GPU Fence 排序 / wait_fence"]
    BUDGET["SurfaceBudget（4K@2x）/ HeadlessNoOp 回退 / 冷驱逐请求"]
  end

  subgraph Widgets["crates/shell-widgets"]
    FIND["FindState（页内查找，next_match / prev）"]
    SEL["<select> 浮层"]
    MENU["ContextMenu / SimpleDialog / ColorPicker / Tooltip / FilePicker"]
  end

  subgraph Ime["crates/shell-ime"]
    IMEST["Preedit / Commit / Dismissed 状态机<br/>X11 dead-key 兼容 + 候选框坐标"]
  end

  subgraph Hud["crates/shell-hud"]
    PAL["CommandPalette（模糊检索活跃/冷驱逐会话）"]
    DOCK["HandoffDock（接管浮窗 + 外部逃生舱 + Blocked-External）"]
    SPLIT["SplitDelegate（派生 Agent-Owned 会话 + 分屏 + 进度回传）"]
    MEM["MemoryArbiter（租约感知 Cold-Evicted + 背压）"]
    STYLE["StyleSwitcher / TelemetryHud"]
  end

  subgraph Servo["servo-core"]
    RT["RenderingContext / HeadlessTileContext"]
    BR["browserd-mcp + servo-bridge"]
  end

  KB --> LOOP
  XD --> LOOP
  IME --> IMEST
  LOOP --> KEYMAP --> SESS
  SESS --> TREE
  TREE --> COORD
  SESS --> SCHED --> Comp
  TILES --> FENCE
  BUDGET --> TILES
  SESS --> Widgets
  SESS --> Hud
  SESS --> RT
  Hud --> BR
```

## 启动与接管流程（D4）

```mermaid
sequenceDiagram
  participant A as Agent（越域）
  participant M as browserd-mcp
  participant S as ShellSession
  participant D as HandoffDock（winit 浮窗）
  participant H as Human
  A->>M: navigate / step_action（越域）
  M-->>A: -32007 + Handoff-Suspended
  M->>S: 会话挂起
  S->>D: 显示 Handoff Dock（surfman widget surface + GL 自绘）
  H->>D: 点击接管 / 快捷键
  H->>M: handoff.release
  M-->>S: 恢复 Human-Owned
```

## 关键设计点

- **三段式坐标**：`shell-tiling` 统一 Device/Window/Screen 坐标变换，零偏移（S1）；窗格布局与 `ShellSession` 持久化（`Tiling::save_json/load_json` + 窗格元数据）。
- **GPU 合成**：`shell-compositor` 管理多窗格 `SurfmanOffscreenTile`、真实 GL Fence（`gl_fences_ok`）与 4K@2x 显存预算；`tools/shell-servo-smoke` 直接接线 `RenderingContext` 并在 Windows 原生 WGL 跑通 4 窗格合成 pass。
- **Handoff Dock**：接管浮窗用 surfman widget surface + GL 自绘内容并回读校验（`highlight_pixels=7440 total_pixels=97200`）；`tools/winit-smoke/regression.sh` 覆盖键位/命令面板/Handoff Dock 回归。
- **验证入口**：`docs/gate2-探针清单.md`（S1–S9）、`docs/gate3-探针清单.md`（D1–D14）。
