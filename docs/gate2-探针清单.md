# Gate 2 第 1 项探针清单 —— OSR 壳层与输入法矩阵（`human-shell`）

> 对应：总书 **第五部分 Gate 2** 第 1 项、**2.2 多窗格合成/分级帧率**、**2.3 三段式坐标与嵌入壳层补全**
> 前置：Gate 0 全通；Gate 2 第 2 项（`browse-graph`）已通过
> 规则：只写证伪；每条判据 0/1 机器可判。
> 状态：◑ **进行中**（平台无关核心逻辑已落盘并通过单元测试；S9 直接 `RenderingContext` 接线 + 真实 GL Fence + 4 窗格 GPU 合成 pass 已在本机 WSL2 Xvfb 与 Windows 原生 WGL（真实 GPU 驱动）实跑通过；S8 的 Linux `fcitx5` 与 `ibus` 两部分均已在 WSL2 Xvfb 实跑通过；macOS 原生拼音待对应平台）　☐ 通过　☐ 不通过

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
| S8 | 平台/输入法测试矩阵（macOS 原生拼音、Linux `fcitx5`/`ibus` 三段式坐标零偏移） | 在 macOS 与 Linux 桌面 + 真实输入法下实跑零偏移 | ☑ 通过（Linux `fcitx5` + `ibus` 部分）（WSL2 Xvfb + `fcitx5 5.1.7` + `pinyin` + winit XIM：`tools/winit-smoke` `WINIT_SMOKE_IME=1` 实跑 `ime preedit="" cursor=None` → `ime commit="你好"`，`ime summary preedit_count=1 commit_count=1 last_commit="你好"`，候选窗 `Fcitx5 Input Window 367x58+100+110` 与 `set_ime_cursor_area((100,100),(2,20))` 一致（x=100、y=100+20/2=110），`APP_EXIT=0`；WSL2 Xvfb + `ibus 1.5.29` + `ibus-libpinyin 1.15.7` + winit XIM：preedit 序列 `年→你→你和→你哈→你好` → `ime commit="你好"`，`ime summary preedit_count=7 commit_count=1 last_commit="你好"`，候选窗 `ibus-ui-gtk3 359x64+100+100` 位于光标区域原点（x=100、y=100），`APP_EXIT=0`）；macOS 原生拼音待对应平台 |
| S9 | winit/servo 壳层接线（`shell-app` 事件循环、`shell-compositor` GPU Fence 合成、`shell-hud`） | 真实窗口 + 4 窗格合成 + 覆盖层渲染 | ☑ 通过（本机可验证部分）（`tools/shell-servo-smoke`：winit 0.30 事件循环 + `shell-compositor` 合成面/GPU Fence + 真实 Servo `RenderingContext` 直接接线（`HeadlessTileContext`：surfman Generic + `RenderingContext`），WSL2 Xvfb 实跑 `frames=9700 fences_ok=9700 panes=2 active_surfaces=1`、回读 `pixels=480000 non_blank=480000 red=477474`、`title="Shell Servo S9" load_status="Complete"`、`app_exit=0`；Windows 原生（surfman WGL）实跑 `frames=7300 fences_ok=7301 panes=2 active_surfaces=1`、回读 `pixels=480000 non_blank=480000 red=478239`、`title="Shell Servo S9" load_status="Complete"`、`APP_EXIT=0`；WSL2 追加真实 GL Fence（`gl.fence_sync`/`gl.client_wait_sync`）与 4 窗格 GPU 合成 pass（`gl.blit_framebuffer` 把 WebView 面合成到纹理 FBO 左上象限 + 右上/左下/右下 3 个覆盖层象限，回读 `composite_pixels=480000 composite_red=119377 composite_green=120000 composite_blue=120000 composite_yellow=120000`、`gl_fences_ok=3540`、`panes=5 active_surfaces=4`（含预算回退）、`APP_EXIT=0`）；Windows 原生（surfman WGL，真实 GPU 驱动）重编后实跑 4 窗格 GPU 合成 pass 两次一致：`frames=1160/1220 fences_ok=1161/1221 gl_fences_ok=1161/1221 panes=5 active_surfaces=4 composite_pixels=480000 composite_red=119561 composite_green=120000 composite_blue=120000 composite_yellow=120000 title="Shell Servo S9" load_status="Complete"`、`APP_EXIT=0`） |

**结论**：◑ 进行中（S1–S7、S9 本机可验证部分通过（含 Windows 原生 WGL 4 窗格 GPU 合成 pass）；S8 Linux `fcitx5` + `ibus` 部分通过，macOS 原生拼音待对应平台）　☐ 通过　☐ 不通过

---

## 2. 实测记录（2026-12-28，Windows，`build.bat test --workspace`）

```text
shell-app     2 passed  (frame_scheduler_tiered_refresh, keychain_origin_binding)
shell-ime     3 passed  (preedit_commit_dismissed, dead_key_compat, candidate_rect_zero_offset)
shell-tiling  3 passed  (split_layout_and_close, three_stage_transform_zero_offset, candidate_rect_zero_offset)
shell-widgets 2 passed  (find_in_page_next_prev_wrap, select_popup_navigation)
```

**落盘代码**：`crates/shell-tiling/src/lib.rs`（二叉树平铺 + 三段式坐标变换）、`crates/shell-ime/src/lib.rs`（IME 状态机 + dead-key 兼容 + 候选框坐标）、`crates/shell-widgets/src/lib.rs`（页内查找 + `<select>` 浮层状态）、`crates/shell-app/src/lib.rs`（逐 `WebView` 帧调度器 + Keychain 来源绑定）。

**S9 直接 `RenderingContext` 接线（WSL2 Ubuntu 24.04，Xvfb :97，2026-12-28）**

```text
cd /root/g3/human-shell/tools/shell-servo-smoke
CARGO_TARGET_DIR=/root/g0c/target-linux cargo build --offline \
  --config 'patch.crates-io.servo.path="/root/g0c/servo/components/servo"'
Xvfb :97 -screen 0 1024x768x24 &
export DISPLAY=:97; unset WAYLAND_DISPLAY
/root/g0c/target-linux/debug/shell-servo-smoke

[shell-servo-smoke] window created id=WindowId(2097154)
[shell-servo-smoke] readback pixels=480000 non_blank=480000 red=0
[shell-servo-smoke] readback pixels=480000 non_blank=480000 red=0
[shell-servo-smoke] readback pixels=480000 non_blank=480000 red=0
[shell-servo-smoke] frames=9700 fences_ok=9700 panes=2 active_surfaces=1 pixels=480000 non_blank=480000 red=477474 title="Shell Servo S9" load_status="Complete"
APP_EXIT=0
```

**S8 Linux `fcitx5` 输入法冒烟（WSL2 Ubuntu 24.04，Xvfb :97 + fcitx5 5.1.7 + pinyin，2026-12-28）**

```text
Xvfb :97 -screen 0 1024x768x24 &
export DISPLAY=:97; unset WAYLAND_DISPLAY
export XDG_RUNTIME_DIR=/tmp/xdg-run; mkdir -p $XDG_RUNTIME_DIR; chmod 700 $XDG_RUNTIME_DIR
dbus-daemon --session --fork --print-address > /tmp/dbus-addr.txt
export DBUS_SESSION_BUS_ADDRESS=$(cat /tmp/dbus-addr.txt)
export XMODIFIERS=@im=fcitx GTK_IM_MODULE=fcitx QT_IM_MODULE=fcitx
fcitx5 -d --replace
WINIT_SMOKE_IME=1 ./target/debug/winit-smoke &
xdotool windowfocus --sync <wid>
dbus-send --session --print-reply --dest=org.fcitx.Fcitx5 /controller org.fcitx.Fcitx.Controller1.SetCurrentIM string:pinyin
xdotool type --delay 200 "nihao"; xdotool key space; xdotool key Return

[winit-smoke] window created id=WindowId(4194308)
[winit-smoke] ime enabled cursor_area=(100,100)
[winit-smoke] ime event=Disabled
[winit-smoke] ime event=Enabled
[winit-smoke] ime preedit="" cursor=None
[winit-smoke] ime commit="你好"
[winit-smoke] frames=711428 fences_ok=711428 panes=3 active_surfaces=2 actions=[]
[winit-smoke] ime summary preedit_count=1 commit_count=1 last_preedit="" last_commit="你好"
APP_EXIT=0
候选窗：0x200002 "Fcitx5 Input Window": ("fcitx" "fcitx")  367x58+100+110  +100+110
```

**Linux `ibus` + `libpinyin`（WSL2 Ubuntu 24.04，Xvfb :98，2026-12-28）**

```text
apt-get install -y ibus ibus-libpinyin   # ibus 1.5.29-2, ibus-libpinyin 1.15.7-1build2
Xvfb :98 -screen 0 1024x768x24 &
export DISPLAY=:98; unset WAYLAND_DISPLAY
export XMODIFIERS=@im=ibus GTK_IM_MODULE=ibus QT_IM_MODULE=ibus IBUS_USE_PORTAL=0
ibus-daemon -drx; ibus engine libpinyin
WINIT_SMOKE_IME=1 ./target/debug/winit-smoke &
xdotool windowfocus --sync <wid>; xdotool type --delay 200 "nihao"; xdotool key space; xdotool key Return

ENGINE=libpinyin
[winit-smoke] window created id=WindowId(10485764)
[winit-smoke] ime enabled cursor_area=(100,100)
[winit-smoke] ime event=Disabled
[winit-smoke] ime event=Enabled
[winit-smoke] ime preedit="" cursor=None
[winit-smoke] ime preedit="年" cursor=Some((3, 3))
[winit-smoke] ime preedit="你" cursor=Some((3, 3))
[winit-smoke] ime preedit="你和" cursor=Some((6, 6))
[winit-smoke] ime preedit="你哈" cursor=Some((6, 6))
[winit-smoke] ime preedit="你好" cursor=Some((6, 6))
[winit-smoke] ime preedit="" cursor=None
[winit-smoke] ime commit="你好"
[winit-smoke] frames=1300483 fences_ok=1300483 panes=3 active_surfaces=2 actions=[]
[winit-smoke] ime summary preedit_count=7 commit_count=1 last_preedit="" last_commit="你好"
APP_EXIT=0
候选窗：0x40000f "ibus-ui-gtk3": ("ibus-ui-gtk3" "Ibus-ui-gtk3")  359x64+100+100  +100+100
```

**说明**：ibus 1.5.29 + libpinyin 1.15.7 在 Xvfb 下通过 winit XIM 实跑：preedit 序列 `年 → 你 → 你和 → 你哈 → 你好` → `commit="你好"`，`ime summary preedit_count=7 commit_count=1 last_commit="你好"`，`APP_EXIT=0`；候选窗 `ibus-ui-gtk3 359x64+100+100` 位于 `set_ime_cursor_area((100,100),(2,20))` 请求的光标区域原点（x=100、y=100；fcitx5 候选窗为 y=110，即光标区域垂直中心，两者均无水平偏移）。Windows 本机注册表 `HKCU\Control Panel\International\User Profile\Languages` 含 `zh-Hans-CN`、`en-GB`（微软拼音输入法已安装），但无头自动化会话下无法可靠驱动 Windows IME 候选窗与提交，未做自动化实跑（如实标注）。

**说明**：本机为 Windows，S8 的 macOS 原生拼音无法在本机验证（无 macOS 环境）；Linux `fcitx5` 与 `ibus` 两部分均已在 WSL2 Xvfb 下用真实输入法引擎 + winit XIM 实跑通过（preedit/commit 事件与候选窗坐标零偏移）。S9 的 `tools/shell-servo-smoke` 为独立 workspace（不影响主 workspace 的 24 个测试），在壳层进程内直接创建 `servo::Servo` / `WebView`（`multiprocess=false`、`hard_fail=false`），用 `HeadlessTileContext`（surfman Generic + `RenderingContext`）承接 `webview.paint()` 并 `present` 到 `shell-compositor` 合成面、`wait_fence` 完成 GPU Fence；每 20 帧 `read_to_image` 回读像素统计（前 3 次回读在页面加载前为 `red=0`，最终汇总取最后一次回读 `red=477474`），5 秒后打印汇总并正常退出（`APP_EXIT=0`，无 panic/segfault）。**Windows 原生（surfman WGL，2026-12-28）**

```text
[shell-servo-smoke] window created id=WindowId(8851418)
[shell-servo-smoke] readback pixels=480000 non_blank=480000 red=0
[shell-servo-smoke] readback pixels=480000 non_blank=480000 red=0
[shell-servo-smoke] readback pixels=480000 non_blank=480000 red=0
[shell-servo-smoke] frames=7300 fences_ok=7301 panes=2 active_surfaces=1 pixels=480000 non_blank=480000 red=478239 title="Shell Servo S9" load_status="Complete"
APP_EXIT=0
```

**说明**：WSL2 Xvfb 为 llvmpipe 软件 GL，Windows 原生走 surfman WGL（真实 GPU 驱动路径），两端均回读到红色页面像素并干净退出（`APP_EXIT=0`）。

**GPU 合成 pass + 真实 GL Fence（WSL2 Ubuntu 24.04，Xvfb :97，2026-12-28）**

```text
[shell-servo-smoke] window created id=WindowId(2097154)
[shell-servo-smoke] readback pixels=480000 non_blank=480000 red=0
[shell-servo-smoke] readback pixels=480000 non_blank=480000 red=0
[shell-servo-smoke] readback pixels=480000 non_blank=480000 red=0
[shell-servo-smoke] frames=3540 fences_ok=3540 gl_fences_ok=3540 panes=5 active_surfaces=4 pixels=480000 non_blank=480000 red=477474 composite_pixels=480000 composite_red=119377 composite_green=120000 composite_blue=120000 composite_yellow=120000 title="Shell Servo S9" load_status="Complete"
APP_EXIT=0
```

**说明**：`shell-servo-smoke` 打开 4 个窗格（1 个人类窗格 + 3 个 Agent 窗格，`ShellSession::new` 自带 1 个窗格 → `panes=5`，预算 `max_active_surfaces=4` 使第 5 个窗格回退 `HeadlessNoOp` → `active_surfaces=4`）；每次 `present` 插入真实 GL Fence（`gl.fence_sync(SYNC_GPU_COMMANDS_COMPLETE)` + `gl.flush()` + `gl.client_wait_sync` + `gl.delete_sync`，`gl_fences_ok=3540` 与 `fences_ok=3540` 一致）；每 20 帧做一次 4 窗格 GPU 合成 pass：`gl.blit_framebuffer` 把 WebView 的 surfman 面（`src_fbo`）缩放到纹理 FBO（800×600）左上象限（400×300），再用 scissor clear 填充右上（绿）/左下（蓝）/右下（黄）3 个覆盖层象限，回读校验 `composite_pixels=480000`、`composite_red=119377`（左上象限红色像素，400×300 减去白色标题文字）、`composite_green=120000`、`composite_blue=120000`、`composite_yellow=120000`（各 400×300）。

**GPU 合成 pass + 真实 GL Fence（Windows 原生 surfman WGL，真实 GPU 驱动，2026-12-28）**

```text
[shell-servo-smoke] window created id=WindowId(10752886)
[shell-servo-smoke] readback pixels=480000 non_blank=480000 red=0
[shell-servo-smoke] readback pixels=480000 non_blank=480000 red=0
[shell-servo-smoke] readback pixels=480000 non_blank=480000 red=478239
[shell-servo-smoke] frames=1160 fences_ok=1161 gl_fences_ok=1161 panes=5 active_surfaces=4 pixels=480000 non_blank=480000 red=478239 composite_pixels=480000 composite_red=119561 composite_green=120000 composite_blue=120000 composite_yellow=120000 title="Shell Servo S9" load_status="Complete"
APP_EXIT=0
```

**说明**：Windows 原生（surfman WGL，真实 GPU 驱动路径）重编 `shell-servo-smoke.exe`（`CARGO_PROFILE_DEV_DEBUG=0`、`CARGO_INCREMENTAL=0`，target `C:/tmp/g0-rust/target`）后实跑两次，结果一致：`frames=1160/1220`、`fences_ok=1161/1221`、`gl_fences_ok=1161/1221`、`panes=5 active_surfaces=4`、`composite_pixels=480000`、`composite_red=119561`（左上象限 WebView 红色像素，400×300 减去白色标题文字）、`composite_green=120000`、`composite_blue=120000`、`composite_yellow=120000`（各 400×300 覆盖层象限）、`title="Shell Servo S9" load_status="Complete"`、`APP_EXIT=0`（无 panic/segfault）。日志：`C:/tmp/shell-servo-smoke-win-composite.log`、`C:/tmp/shell-servo-smoke-win-composite2.log`。
