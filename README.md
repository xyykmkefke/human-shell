# human-shell · 工作文件夹

> **项目二**：去标签化零拷贝原生桌面工作台与宿主外壳
> **状态**：已立项（v3.4）·　**启动条件：Gate 0 通过**（Gate 0 已含「最小版 human-shell」）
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

## 下一步

1. **Gate 0 最小版**（与 `servo-core` 联调）：4 窗格 GPU Fence 零拷贝合成 → 关窗转 `HeadlessNoOp` → 重开恢复、缓存零重载。
2. **Gate 2**：OSR 壳层与输入法矩阵、`<select>` 浮层、自研页内查找（fork 新增 API）、Keychain 填充、分级帧率（逐 `WebView` 帧调度器）。
3. **Gate 3**：`Handoff Dock`、`Split & Delegate`。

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
