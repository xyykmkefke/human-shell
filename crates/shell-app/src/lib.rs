//! shell-app — 逐 `WebView` 帧调度器（分级刷新率）、OS Keychain 来源绑定填充逻辑与
//! 无头壳层会话接线（总书 2.2 / 2.3 / Gate 3）。

use shell_compositor::{Compositor, SurfaceBudget, SurfaceSpec};
use shell_hud::{
    CommandPalette, DelegatedTask, DockAction, EvictedSessionRecord, HandoffDock, LeaseState,
    MemoryArbiter, PaletteState, RenderState, SplitDelegate,
};
use shell_tiling::{Axis, Direction, PaneId, Rect, Tiling};
use shell_widgets::FindState;

// ---------------------------------------------------------------------------
// 逐 WebView 帧调度器（分级刷新率）
// ---------------------------------------------------------------------------

/// 分级刷新率预算：聚焦窗格跟随显示原生刷新率，其余可见非聚焦窗格限制在 15–30fps。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameBudget {
    pub focused_hz: f64,
    pub unfocused_hz: f64,
}

impl Default for FrameBudget {
    fn default() -> Self {
        Self {
            focused_hz: 60.0,
            unfocused_hz: 20.0,
        }
    }
}

#[derive(Clone, Debug)]
struct Entry {
    id: u64,
    focused: bool,
    visible: bool,
    last_tick_ms: Option<f64>,
}

/// 逐 `WebView` 帧调度器：`tick(now_ms)` 返回本拍应渲染的 `WebView` id。
#[derive(Clone, Debug)]
pub struct FrameScheduler {
    budget: FrameBudget,
    entries: Vec<Entry>,
}

impl FrameScheduler {
    pub fn new(budget: FrameBudget) -> Self {
        Self {
            budget,
            entries: Vec::new(),
        }
    }

    pub fn register(&mut self, id: u64) {
        if !self.entries.iter().any(|e| e.id == id) {
            self.entries.push(Entry {
                id,
                focused: false,
                visible: true,
                last_tick_ms: None,
            });
        }
    }

    pub fn set_focused(&mut self, id: u64) {
        for e in &mut self.entries {
            e.focused = e.id == id;
        }
    }

    pub fn set_visible(&mut self, id: u64, visible: bool) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
            e.visible = visible;
        }
    }

    /// 推进到 `now_ms`，返回本拍到期的 `WebView` id（按注册顺序）。
    pub fn tick(&mut self, now_ms: f64) -> Vec<u64> {
        let budget = self.budget;
        let mut due = Vec::new();
        for e in &mut self.entries {
            if !e.visible {
                continue;
            }
            let hz = if e.focused {
                budget.focused_hz
            } else {
                budget.unfocused_hz
            };
            if hz <= 0.0 {
                continue;
            }
            let interval = 1000.0 / hz;
            let ready = match e.last_tick_ms {
                None => true,
                Some(last) => now_ms - last >= interval - 1e-9,
            };
            if ready {
                e.last_tick_ms = Some(now_ms);
                due.push(e.id);
            }
        }
        due
    }
}

// ---------------------------------------------------------------------------
// OS Keychain 来源绑定填充
// ---------------------------------------------------------------------------

/// 一条来源绑定的凭据（`origin` 为规范化后的 `scheme://host[:port]`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Credential {
    pub origin: String,
    pub username: String,
    pub secret: String,
}

/// 凭据库：仅当聚焦帧的精确 `ImmutableOrigin` 与凭据绑定来源完全一致时才允许填充。
#[derive(Clone, Debug, Default)]
pub struct Keychain {
    entries: Vec<Credential>,
}

impl Keychain {
    pub fn add(&mut self, origin: &str, username: &str, secret: &str) -> bool {
        let Some(origin) = normalize_origin(origin) else {
            return false;
        };
        self.entries.push(Credential {
            origin,
            username: username.to_string(),
            secret: secret.to_string(),
        });
        true
    }

    /// 精确来源匹配：scheme + host + 非默认端口都必须一致（子域、换端口、换 scheme 一律不匹配）。
    pub fn fill_for(&self, focused_frame_origin: &str) -> Option<&Credential> {
        let origin = normalize_origin(focused_frame_origin)?;
        self.entries.iter().find(|c| c.origin == origin)
    }
}

/// 规范化 origin：`scheme://host[:port]`（小写 scheme/host，去默认端口，去路径/查询/片段）。
pub fn normalize_origin(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let (scheme, rest) = raw.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit('@').next()?;
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) if !h.contains(']') || h.ends_with(']') => (h, Some(p)),
        _ => (host_port, None),
    };
    if host.is_empty() {
        return None;
    }
    let host = host.to_ascii_lowercase();
    let default_port = match scheme.as_str() {
        "http" => Some("80"),
        "https" => Some("443"),
        _ => None,
    };
    match port {
        Some(p) if Some(p) != default_port => Some(format!("{scheme}://{host}:{p}")),
        _ => Some(format!("{scheme}://{host}")),
    }
}

// ---------------------------------------------------------------------------
// 无头壳层会话接线（S9/D4 的平台无关部分）：平铺 + 帧调度 + 命令面板 +
// Handoff Dock + Split & Delegate + 租约感知内存仲裁
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    SplitHorizontal,
    SplitVertical,
    ClosePane,
    FocusLeft,
    FocusDown,
    FocusUp,
    FocusRight,
    ResizeGrow,
    ResizeShrink,
    TogglePalette,
    OpenFind,
}

/// 全键盘平铺键位映射（总书 2.3）。
#[derive(Clone, Debug, Default)]
pub struct Keymap {
    bindings: Vec<(String, Action)>,
}

impl Keymap {
    pub fn default_map() -> Self {
        let mut k = Self::default();
        for (chord, action) in [
            ("Ctrl+Shift+H", Action::SplitHorizontal),
            ("Ctrl+Shift+V", Action::SplitVertical),
            ("Ctrl+Shift+W", Action::ClosePane),
            ("Alt+H", Action::FocusLeft),
            ("Alt+J", Action::FocusDown),
            ("Alt+K", Action::FocusUp),
            ("Alt+L", Action::FocusRight),
            ("Ctrl+Shift+=", Action::ResizeGrow),
            ("Ctrl+Shift+-", Action::ResizeShrink),
            ("Ctrl+Shift+P", Action::TogglePalette),
            ("Ctrl+F", Action::OpenFind),
        ] {
            k.bind(chord, action);
        }
        k
    }

    pub fn bind(&mut self, chord: &str, action: Action) {
        if let Some(b) = self.bindings.iter_mut().find(|(c, _)| c == chord) {
            b.1 = action;
        } else {
            self.bindings.push((chord.to_string(), action));
        }
    }

    pub fn resolve(&self, chord: &str) -> Option<Action> {
        self.bindings
            .iter()
            .find(|(c, _)| c == chord)
            .map(|(_, a)| *a)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PaneSession {
    pub pane: PaneId,
    pub session_id: String,
    pub url: String,
    pub title: String,
    pub owner: String,
    pub zoom: f32,
}

pub struct ShellSession {
    pub window: Rect,
    pub scheduler: FrameScheduler,
    pub find: FindState,
    pub dock: HandoffDock,
    pub delegate: SplitDelegate,
    pub palette: CommandPalette,
    pub arbiter: MemoryArbiter,
    pub compositor: Compositor,
    pub panes: Vec<PaneSession>,
    pub palette_open: bool,
    pub find_open: bool,
}

impl ShellSession {
    pub fn new(window: Rect) -> Self {
        let mut scheduler = FrameScheduler::new(FrameBudget::default());
        scheduler.register(1);
        scheduler.set_focused(1);
        Self {
            window,
            scheduler,
            find: FindState::default(),
            dock: HandoffDock::new(),
            delegate: SplitDelegate::new(Tiling::new(PaneId(1))),
            palette: CommandPalette::new(),
            arbiter: MemoryArbiter::new(64 << 20),
            compositor: Compositor::new(SurfaceBudget::default_4k2x()),
            panes: vec![PaneSession {
                pane: PaneId(1),
                session_id: "human-root".into(),
                url: String::new(),
                title: "起始页".into(),
                owner: "human".into(),
                zoom: 1.0,
            }],
            palette_open: false,
            find_open: false,
        }
    }

    /// 保存工作区（平铺树 + 窗格会话元数据）为 JSON。
    pub fn save_workspace(&self) -> String {
        let tiling: serde_json::Value = serde_json::from_str(&self.delegate.tiling().save_json())
            .unwrap_or(serde_json::Value::Null);
        let panes: Vec<serde_json::Value> = self
            .panes
            .iter()
            .map(|p| {
                serde_json::json!({
                    "pane": p.pane.0,
                    "session_id": p.session_id,
                    "url": p.url,
                    "title": p.title,
                    "owner": p.owner,
                    "zoom": p.zoom,
                })
            })
            .collect();
        serde_json::json!({ "version": 1, "tiling": tiling, "panes": panes }).to_string()
    }

    /// 从 JSON 恢复工作区：平铺树 + 窗格会话元数据；兼容仅含平铺树的旧格式。
    pub fn load_workspace(&mut self, json: &str) -> bool {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
            return false;
        };
        let (tiling_json, saved_panes) = if let Some(t) = value.get("tiling") {
            let panes: Vec<PaneSession> = value
                .get("panes")
                .and_then(|p| p.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|p| {
                            Some(PaneSession {
                                pane: PaneId(p.get("pane")?.as_u64()?),
                                session_id: p.get("session_id")?.as_str()?.to_string(),
                                url: p
                                    .get("url")
                                    .and_then(|u| u.as_str())
                                    .unwrap_or("")
                                    .to_string(),
                                title: p
                                    .get("title")
                                    .and_then(|t| t.as_str())
                                    .unwrap_or("")
                                    .to_string(),
                                owner: p
                                    .get("owner")
                                    .and_then(|o| o.as_str())
                                    .unwrap_or("human")
                                    .to_string(),
                                zoom: p
                                    .get("zoom")
                                    .and_then(|z| z.as_f64())
                                    .map(|z| z as f32)
                                    .unwrap_or(1.0)
                                    .clamp(0.5, 2.5),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            (t.to_string(), panes)
        } else {
            (json.to_string(), Vec::new())
        };
        let Some(tiling) = Tiling::load_json(&tiling_json) else {
            return false;
        };
        let panes: Vec<PaneId> = tiling
            .layout(self.window)
            .into_iter()
            .map(|(pane, _)| pane)
            .collect();
        let existing = self.panes.clone();
        let mut next_panes: Vec<PaneSession> = Vec::new();
        let mut added: Vec<String> = Vec::new();
        for pane in &panes {
            if let Some(saved) = saved_panes.iter().find(|p| p.pane == *pane) {
                next_panes.push(saved.clone());
            } else if let Some(old) = existing.iter().find(|p| p.pane == *pane) {
                next_panes.push(old.clone());
            } else {
                let sid = format!("pane-{}", pane.0);
                next_panes.push(PaneSession {
                    pane: *pane,
                    session_id: sid.clone(),
                    url: String::new(),
                    title: "恢复窗格".into(),
                    owner: "human".into(),
                    zoom: 1.0,
                });
                added.push(sid);
            }
        }
        for sid in added {
            self.palette.add(&sid, "恢复窗格", "", PaletteState::Active);
        }
        self.panes = next_panes;
        *self.delegate.tiling_mut() = tiling;
        let mut scheduler = FrameScheduler::new(FrameBudget::default());
        for pane in &panes {
            scheduler.register(pane.0);
        }
        if let Some(first) = panes.first() {
            scheduler.set_focused(first.0);
        }
        self.scheduler = scheduler;
        true
    }

    /// 执行全键盘平铺动作（由 `Keymap` 解析出的 `Action` 驱动）。
    pub fn apply_action(&mut self, action: Action) -> bool {
        match action {
            Action::SplitHorizontal | Action::SplitVertical => {
                let axis = if action == Action::SplitHorizontal {
                    Axis::Horizontal
                } else {
                    Axis::Vertical
                };
                let pane = self.delegate.tiling_mut().split_focused(axis, 0.5);
                self.scheduler.register(pane.0);
                self.scheduler.set_focused(pane.0);
                let sid = format!("pane-{}", pane.0);
                self.palette.add(&sid, "新窗格", "", PaletteState::Active);
                let _ = self.arbiter.request_new_session(
                    self.record(&sid, ""),
                    RenderState::AttachedVisible,
                    LeaseState::HumanOwned,
                    1024,
                );
                let _ = self.compositor.attach(pane, self.surface_spec(), true);
                self.panes.push(PaneSession {
                    pane,
                    session_id: sid,
                    url: String::new(),
                    title: "新窗格".into(),
                    owner: "human".into(),
                    zoom: 1.0,
                });
                true
            }
            Action::ClosePane => {
                let focused = self.delegate.tiling().focused;
                if self.delegate.tiling_mut().close_focused().is_none() {
                    return false;
                }
                self.scheduler.set_visible(focused.0, false);
                self.compositor.detach(focused);
                self.panes.retain(|p| p.pane != focused);
                self.scheduler.set_focused(self.delegate.tiling().focused.0);
                true
            }
            Action::FocusLeft | Action::FocusDown | Action::FocusUp | Action::FocusRight => {
                let dir = match action {
                    Action::FocusLeft => Direction::Left,
                    Action::FocusDown => Direction::Down,
                    Action::FocusUp => Direction::Up,
                    _ => Direction::Right,
                };
                let moved = self.delegate.tiling_mut().focus_direction(dir, self.window);
                if moved {
                    self.scheduler.set_focused(self.delegate.tiling().focused.0);
                }
                moved
            }
            Action::ResizeGrow => {
                self.delegate.tiling_mut().resize_focused(0.05);
                true
            }
            Action::ResizeShrink => {
                self.delegate.tiling_mut().resize_focused(-0.05);
                true
            }
            Action::TogglePalette => {
                self.palette_open = !self.palette_open;
                true
            }
            Action::OpenFind => {
                self.find_open = true;
                true
            }
        }
    }

    pub fn layout(&self) -> Vec<(PaneId, Rect)> {
        self.delegate.tiling().layout(self.window)
    }

    fn surface_spec(&self) -> SurfaceSpec {
        SurfaceSpec::new(
            self.window.w.max(1.0) as u32,
            self.window.h.max(1.0) as u32,
            2,
        )
    }

    /// 合成提交：对活跃 `SurfmanOffscreen` 面插入 GPU Fence。
    pub fn present(&mut self, pane: PaneId) -> Option<u64> {
        self.compositor.present(pane)
    }

    /// 等待 GPU Fence 完成。
    pub fn wait_fence(&mut self, fence_seq: u64) -> bool {
        self.compositor.wait_fence(fence_seq)
    }

    fn record(&self, session_id: &str, url: &str) -> EvictedSessionRecord {
        EvictedSessionRecord {
            session_id: session_id.to_string(),
            url: url.to_string(),
            scroll_x: 0.0,
            scroll_y: 0.0,
            viewport_w: self.window.w as u32,
            viewport_h: self.window.h as u32,
            dpr: 1.0,
            page_zoom: 1.0,
            storage_partition: "default".to_string(),
            causal_parent: None,
        }
    }

    /// 打开新窗格（侧边分屏）并登记调度器 / 命令面板 / 内存仲裁器。
    pub fn open_pane(&mut self, session_id: &str, url: &str, title: &str, owner: &str) -> PaneId {
        let pane = self
            .delegate
            .tiling_mut()
            .split_focused(Axis::Horizontal, 0.5);
        self.scheduler.register(pane.0);
        self.scheduler.set_focused(pane.0);
        self.palette
            .add(session_id, title, url, PaletteState::Active);
        let (render, lease) = if owner == "human" {
            (RenderState::AttachedVisible, LeaseState::HumanOwned)
        } else {
            (
                RenderState::DetachedSemantic,
                LeaseState::AgentOwned {
                    agent_id: owner.trim_start_matches("agent:").to_string(),
                },
            )
        };
        let _ = self
            .arbiter
            .request_new_session(self.record(session_id, url), render, lease, 1024);
        let _ = self
            .compositor
            .attach(pane, self.surface_spec(), owner == "human");
        self.panes.push(PaneSession {
            pane,
            session_id: session_id.to_string(),
            url: url.to_string(),
            title: title.to_string(),
            owner: owner.to_string(),
            zoom: 1.0,
        });
        pane
    }

    pub fn focus(&mut self, pane: PaneId) {
        self.delegate.tiling_mut().focused = pane;
        self.scheduler.set_focused(pane.0);
        if let Some(p) = self.panes.iter().find(|p| p.pane == pane) {
            self.arbiter.touch(&p.session_id);
        }
    }

    pub fn tick(&mut self, now_ms: f64) -> Vec<u64> {
        self.scheduler.tick(now_ms)
    }

    /// 一键派生后台 Agent 分屏（Split & Delegate）。
    pub fn delegate_to_agent(&mut self, agent_id: &str, selection: &str) -> DelegatedTask {
        let task = self.delegate.delegate(agent_id, selection);
        self.scheduler.register(task.pane.0);
        self.scheduler.set_focused(task.pane.0);
        self.palette
            .add(&task.session_id, selection, "", PaletteState::Active);
        let _ = self.arbiter.request_new_session(
            self.record(&task.session_id, ""),
            RenderState::DetachedSemantic,
            LeaseState::AgentOwned {
                agent_id: agent_id.to_string(),
            },
            1024,
        );
        let _ = self
            .compositor
            .attach(task.pane, self.surface_spec(), false);
        self.panes.push(PaneSession {
            pane: task.pane,
            session_id: task.session_id.clone(),
            url: String::new(),
            title: selection.to_string(),
            owner: format!("agent:{agent_id}"),
            zoom: 1.0,
        });
        task
    }

    /// 监听 `Handoff-Suspended`：弹出接管浮窗并更新租约态。
    pub fn on_handoff_suspended(&mut self, session_id: &str, reason: &str, url: &str) {
        if let Some(p) = self.panes.iter().find(|p| p.session_id == session_id) {
            let pane = p.pane;
            self.dock
                .on_handoff_suspended(session_id, pane, reason, url);
            self.arbiter.set_lease(
                session_id,
                LeaseState::HandoffSuspended {
                    reason: reason.to_string(),
                },
            );
        }
    }

    /// 人类释放接管：销毁浮窗并发出 `handoff.release`。
    pub fn release_handoff(&mut self, session_id: &str) -> Option<DockAction> {
        let action = self.dock.release(session_id)?;
        self.arbiter.set_lease(session_id, LeaseState::HumanOwned);
        self.arbiter
            .set_render(session_id, RenderState::AttachedVisible);
        Some(action)
    }

    /// 外部逃生舱：转发系统默认浏览器并冷驱逐该会话。
    pub fn escape_to_external(&mut self, session_id: &str) -> Option<DockAction> {
        let action = self.dock.escape_to_external(session_id)?;
        let _ = self.arbiter.evict_cold(session_id);
        self.palette
            .set_state(session_id, PaletteState::ColdEvicted);
        if let Some(p) = self.panes.iter().find(|p| p.session_id == session_id) {
            self.scheduler.set_visible(p.pane.0, false);
            self.compositor.detach(p.pane);
        }
        Some(action)
    }

    /// 显式冷驱逐：隐藏窗格并更新命令面板状态。
    pub fn evict_cold(&mut self, session_id: &str) -> bool {
        if self.arbiter.evict_cold(session_id).is_none() {
            return false;
        }
        self.palette
            .set_state(session_id, PaletteState::ColdEvicted);
        if let Some(p) = self.panes.iter().find(|p| p.session_id == session_id) {
            self.scheduler.set_visible(p.pane.0, false);
            self.compositor.detach(p.pane);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_compositor::SurfaceBackend;

    #[test]
    fn frame_scheduler_tiered_refresh() {
        let mut s = FrameScheduler::new(FrameBudget::default());
        s.register(1);
        s.register(2);
        s.register(3);
        s.set_focused(1);
        s.set_visible(3, false);
        // t=0：可见窗格首帧都到期；隐藏窗格不渲染
        assert_eq!(s.tick(0.0), vec![1, 2]);
        // t=10ms：聚焦窗格 60fps（16.67ms）未到期，非聚焦 20fps（50ms）未到期
        assert!(s.tick(10.0).is_empty());
        // t=17ms：只有聚焦窗格到期
        assert_eq!(s.tick(17.0), vec![1]);
        // t=34ms：聚焦窗格再次到期（34-17=17ms ≥ 16.67ms）
        assert_eq!(s.tick(34.0), vec![1]);
        // t=50ms：非聚焦窗格到期（50-0=50ms）；聚焦窗格 50-34=16ms < 16.67ms 未到期
        assert_eq!(s.tick(50.0), vec![2]);
        // 切换焦点：2 变聚焦（60fps），1 变非聚焦（20fps）
        s.set_focused(2);
        assert_eq!(s.tick(67.0), vec![2]); // 2 聚焦：67-50=17ms ≥ 16.67ms；1 非聚焦：67-34=33ms < 50ms
        assert_eq!(s.tick(84.0), vec![1, 2]); // 1：84-34=50ms；2：84-67=17ms
                                              // 重新显示隐藏窗格：立即到期
        s.set_visible(3, true);
        assert_eq!(s.tick(85.0), vec![3]);
    }

    #[test]
    fn keychain_origin_binding() {
        let mut kc = Keychain::default();
        assert!(kc.add("https://bank.example/login", "alice", "s3cret"));
        assert!(kc.add("http://localhost:8080/", "bob", "pw"));
        // 精确匹配（路径/查询/片段不影响 origin）
        assert_eq!(
            kc.fill_for("https://bank.example/other?x=1")
                .unwrap()
                .username,
            "alice"
        );
        assert_eq!(
            kc.fill_for("HTTPS://Bank.Example:443/").unwrap().username,
            "alice"
        );
        // 换端口 / 换 scheme / 子域 → 不匹配
        assert!(kc.fill_for("https://bank.example:8443/").is_none());
        assert!(kc.fill_for("http://bank.example/").is_none());
        assert!(kc.fill_for("https://sub.bank.example/").is_none());
        // 非默认端口保留
        assert_eq!(
            kc.fill_for("http://localhost:8080/x").unwrap().username,
            "bob"
        );
        assert!(kc.fill_for("http://localhost:9090/x").is_none());
        // 规范化
        assert_eq!(
            normalize_origin("https://a.example:443/p").as_deref(),
            Some("https://a.example")
        );
        assert_eq!(
            normalize_origin("http://a.example:80").as_deref(),
            Some("http://a.example")
        );
        assert_eq!(normalize_origin("not a url"), None);
    }

    #[test]
    fn shell_session_wires_handoff_delegate_and_palette() {
        let mut s = ShellSession::new(Rect::new(0.0, 0.0, 1000.0, 800.0));
        // 打开人类窗格：侧边分屏 + 调度器登记
        let p2 = s.open_pane("human-s1", "https://docs.rs/servo", "Servo 文档", "human");
        assert_eq!(s.layout().len(), 2);
        assert_eq!(s.tick(0.0), vec![1, p2.0]);
        assert_eq!(s.arbiter.in_use(), 1024);

        // 一键派生后台 Agent 分屏
        let task = s.delegate_to_agent("a7", "渲染管线");
        assert_eq!(s.layout().len(), 3);
        assert_eq!(s.panes.len(), 3);
        assert_eq!(s.arbiter.in_use(), 2048);
        assert_eq!(
            s.arbiter.get(&task.session_id).unwrap().lease,
            LeaseState::AgentOwned {
                agent_id: "a7".into()
            }
        );

        // 命令面板模糊检索活跃会话
        s.palette.set_query("servo");
        assert_eq!(s.palette.results().len(), 1);
        assert_eq!(s.palette.selected().unwrap().session_id, "human-s1");
        s.palette.set_query("渲染");
        assert_eq!(s.palette.selected().unwrap().session_id, task.session_id);

        // Handoff-Suspended → 接管浮窗 + 租约挂起
        s.on_handoff_suspended(&task.session_id, "egress blocked", "https://evil.example/x");
        assert_eq!(s.dock.entries().len(), 1);
        assert!(s.dock.entries()[0].highlighted);
        assert!(matches!(
            s.arbiter.get(&task.session_id).unwrap().lease,
            LeaseState::HandoffSuspended { .. }
        ));

        // 人类释放接管 → handoff.release + 恢复 Human-Owned
        let act = s.release_handoff(&task.session_id).unwrap();
        assert_eq!(
            act,
            DockAction::HandoffRelease {
                session_id: task.session_id.clone()
            }
        );
        assert!(s.dock.entries().is_empty());
        assert_eq!(
            s.arbiter.get(&task.session_id).unwrap().lease,
            LeaseState::HumanOwned
        );

        // 再次挂起后走外部逃生舱 → OpenExternalBrowser + 冷驱逐 + 面板标记 ColdEvicted
        s.on_handoff_suspended(
            &task.session_id,
            "cloudflare challenge",
            "https://challenge.example/",
        );
        let act = s.escape_to_external(&task.session_id).unwrap();
        assert_eq!(
            act,
            DockAction::OpenExternalBrowser {
                session_id: task.session_id.clone(),
                url: "https://challenge.example/".to_string()
            }
        );
        assert!(s.dock.is_blocked_external(&task.session_id));
        assert!(s
            .arbiter
            .evicted()
            .iter()
            .any(|r| r.session_id == task.session_id));
        s.palette.set_query(&task.session_id);
        assert_eq!(
            s.palette.selected().unwrap().state,
            PaletteState::ColdEvicted
        );

        // 显式冷驱逐人类窗格：隐藏后不再参与帧调度
        assert!(s.evict_cold("human-s1"));
        let due = s.tick(1000.0);
        assert!(
            !due.contains(&p2.0),
            "evicted pane must not be scheduled: {due:?}"
        );
    }

    #[test]
    fn keymap_and_full_keyboard_tiling() {
        let km = Keymap::default_map();
        assert_eq!(km.resolve("Ctrl+Shift+H"), Some(Action::SplitHorizontal));
        assert_eq!(km.resolve("Ctrl+Shift+V"), Some(Action::SplitVertical));
        assert_eq!(km.resolve("Ctrl+Shift+W"), Some(Action::ClosePane));
        assert_eq!(km.resolve("Alt+H"), Some(Action::FocusLeft));
        assert_eq!(km.resolve("Alt+L"), Some(Action::FocusRight));
        assert_eq!(km.resolve("Ctrl+Shift+="), Some(Action::ResizeGrow));
        assert_eq!(km.resolve("Ctrl+Shift+P"), Some(Action::TogglePalette));
        assert_eq!(km.resolve("Ctrl+F"), Some(Action::OpenFind));
        assert_eq!(km.resolve("Ctrl+Q"), None);

        let mut s = ShellSession::new(Rect::new(0.0, 0.0, 1000.0, 800.0));
        assert!(s.apply_action(Action::SplitHorizontal));
        assert_eq!(s.layout().len(), 2);
        assert_eq!(s.panes.len(), 2);
        // 焦点在右侧新窗格；Alt+H 回到左侧
        assert_eq!(s.delegate.tiling().focused, PaneId(2));
        assert!(s.apply_action(Action::FocusLeft));
        assert_eq!(s.delegate.tiling().focused, PaneId(1));
        // 调整比例
        let before = s
            .layout()
            .iter()
            .find(|(id, _)| *id == PaneId(1))
            .unwrap()
            .1
            .w;
        assert!(s.apply_action(Action::ResizeGrow));
        let after = s
            .layout()
            .iter()
            .find(|(id, _)| *id == PaneId(1))
            .unwrap()
            .1
            .w;
        assert!(after > before, "ratio should grow: {before} -> {after}");
        // 垂直分割 + 关闭聚焦窗格
        assert!(s.apply_action(Action::SplitVertical));
        assert_eq!(s.layout().len(), 3);
        assert!(s.apply_action(Action::ClosePane));
        assert_eq!(s.layout().len(), 2);
        // 命令面板与页内查找开关
        assert!(!s.palette_open);
        assert!(s.apply_action(Action::TogglePalette));
        assert!(s.palette_open);
        assert!(s.apply_action(Action::TogglePalette));
        assert!(!s.palette_open);
        assert!(s.apply_action(Action::OpenFind));
        assert!(s.find_open);
    }

    #[test]
    fn shell_session_workspace_save_and_restore() {
        let mut s = ShellSession::new(Rect::new(0.0, 0.0, 1000.0, 800.0));
        let p2 = s.open_pane("human-s1", "https://docs.rs/servo", "Servo 文档", "human");
        s.focus(p2);
        assert!(s.apply_action(Action::SplitHorizontal));
        let json = s.save_workspace();

        let mut restored = ShellSession::new(Rect::new(0.0, 0.0, 1000.0, 800.0));
        assert!(restored.load_workspace(&json));
        assert_eq!(restored.panes.len(), 3);
        assert_eq!(restored.delegate.tiling().layout(restored.window).len(), 3);
        assert!(restored
            .panes
            .iter()
            .any(|p| p.session_id == "human-s1" && p.url == "https://docs.rs/servo"));
        // 恢复后仍可继续分割
        assert!(restored.apply_action(Action::SplitVertical));
        assert_eq!(restored.panes.len(), 4);
        // 非法 JSON 不破坏现有布局
        assert!(!restored.load_workspace("not json"));
        assert_eq!(restored.panes.len(), 4);
    }

    #[test]
    fn shell_session_compositor_surfaces_and_fences() {
        let mut s = ShellSession::new(Rect::new(0.0, 0.0, 1000.0, 800.0));
        let p2 = s.open_pane("human-s1", "https://docs.rs/servo", "Servo 文档", "human");
        assert_eq!(s.compositor.active_count(), 1);
        assert_eq!(
            s.compositor.surface(p2).unwrap().backend,
            SurfaceBackend::SurfmanOffscreen
        );

        let task = s.delegate_to_agent("a7", "渲染管线");
        assert_eq!(s.compositor.active_count(), 2);

        // present 插入 GPU Fence，wait_fence 按序完成
        let f1 = s.present(p2).unwrap();
        let f2 = s.present(task.pane).unwrap();
        assert_eq!((f1, f2), (1, 2));
        assert!(s.wait_fence(f1));
        assert!(s.wait_fence(f2));
        assert!(!s.wait_fence(f2));

        // 冷驱逐 → detach 释放显存
        assert!(s.evict_cold("human-s1"));
        assert_eq!(s.compositor.active_count(), 1);
        assert!(s.compositor.surface(p2).is_none());

        // 关闭窗格 → detach
        s.focus(task.pane);
        assert!(s.apply_action(Action::ClosePane));
        assert_eq!(s.compositor.active_count(), 0);
    }

    #[test]
    fn shell_session_workspace_zoom_roundtrip() {
        let mut s = ShellSession::new(Rect::new(0.0, 0.0, 1000.0, 800.0));
        s.panes[0].zoom = 1.25;
        let json = s.save_workspace();
        assert!(json.contains("\"zoom\":1.25"));
        let mut restored = ShellSession::new(Rect::new(0.0, 0.0, 1000.0, 800.0));
        assert!(restored.load_workspace(&json));
        assert_eq!(restored.panes[0].zoom, 1.25);
        // 旧版 workspace（无 zoom 字段）按 1.0 恢复，越界值被夹紧
        let legacy = r#"{"version":1,"tiling":{"root":{"Leaf":1},"focused":1,"next_id":2},"panes":[{"pane":1,"session_id":"human-root","url":"https://a.example/","title":"A","owner":"human"}]}"#;
        assert!(restored.load_workspace(legacy));
        assert_eq!(restored.panes[0].zoom, 1.0);
        let extreme = r#"{"version":1,"tiling":{"root":{"Leaf":1},"focused":1,"next_id":2},"panes":[{"pane":1,"session_id":"human-root","url":"","title":"","owner":"human","zoom":9.0}]}"#;
        assert!(restored.load_workspace(extreme));
        assert_eq!(restored.panes[0].zoom, 2.5);
    }
}
