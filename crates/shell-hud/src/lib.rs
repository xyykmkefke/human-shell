//! shell-hud — Gate 3 协同闭环的平台无关核心（总书 2.2 / 2.4 / Gate 3 第 1 项）：
//! `Handoff Dock` 接管/外部逃生舱、一键派生协同（Split & Delegate）、
//! 租约感知的 `Cold-Evicted` 内存仲裁与背压控制。

use serde::{Deserialize, Serialize};
use shell_tiling::{Axis, PaneId, Tiling};

// ---------------------------------------------------------------------------
// 租约态（总书 2.4）
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LeaseState {
    HumanOwned,
    AgentOwned { agent_id: String },
    HandoffSuspended { reason: String },
    Unowned,
}

// ---------------------------------------------------------------------------
// Handoff Dock：接管浮窗 + 外部逃生舱
// ---------------------------------------------------------------------------

/// Dock 发出的控制面动作（由壳层转发给 `servo-core` 控制面 / 系统默认浏览器）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DockAction {
    /// 人类完成接管操作后释放：调用控制面 `handoff.release`。
    HandoffRelease { session_id: String },
    /// 外部逃生舱：调用系统默认浏览器打开 URL（外部浏览器 Cookie 不回流）。
    OpenExternalBrowser { session_id: String, url: String },
}

/// 一条接管浮窗条目（高亮窗格 + 拦截原因）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DockEntry {
    pub session_id: String,
    pub pane: PaneId,
    pub reason: String,
    pub url: String,
    pub highlighted: bool,
}

/// `Handoff Dock`：监听 `Handoff-Suspended` 事件弹出高亮接管窗格；
/// 人类释放后销毁浮窗并发出 `handoff.release`；对 Cloudflare 挑战 / 强制 2FA 站点
/// 提供一键转发至外部系统浏览器的逃生动作，原 Agent 任务标记 `Blocked-External`。
#[derive(Clone, Debug, Default)]
pub struct HandoffDock {
    entries: Vec<DockEntry>,
    blocked_external: Vec<(String, String)>,
    actions: Vec<DockAction>,
}

impl HandoffDock {
    pub fn new() -> Self {
        Self::default()
    }

    /// 监听 `Handoff-Suspended` 事件：弹出高亮接管窗格并显示拦截原因。
    pub fn on_handoff_suspended(
        &mut self,
        session_id: &str,
        pane: PaneId,
        reason: &str,
        url: &str,
    ) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.session_id == session_id) {
            e.pane = pane;
            e.reason = reason.to_string();
            e.url = url.to_string();
            e.highlighted = true;
            return;
        }
        self.entries.push(DockEntry {
            session_id: session_id.to_string(),
            pane,
            reason: reason.to_string(),
            url: url.to_string(),
            highlighted: true,
        });
    }

    pub fn entries(&self) -> &[DockEntry] {
        &self.entries
    }

    /// 人类完成操作按下释放键：销毁浮窗并发出 `handoff.release`。
    pub fn release(&mut self, session_id: &str) -> Option<DockAction> {
        let idx = self
            .entries
            .iter()
            .position(|e| e.session_id == session_id)?;
        self.entries.remove(idx);
        let action = DockAction::HandoffRelease {
            session_id: session_id.to_string(),
        };
        self.actions.push(action.clone());
        Some(action)
    }

    /// 外部逃生舱：一键转发至系统默认浏览器；原 Agent 任务标记 `Blocked-External`。
    pub fn escape_to_external(&mut self, session_id: &str) -> Option<DockAction> {
        let idx = self
            .entries
            .iter()
            .position(|e| e.session_id == session_id)?;
        let entry = self.entries.remove(idx);
        self.blocked_external
            .push((session_id.to_string(), entry.url.clone()));
        let action = DockAction::OpenExternalBrowser {
            session_id: session_id.to_string(),
            url: entry.url,
        };
        self.actions.push(action.clone());
        Some(action)
    }

    /// 原 Agent 任务是否已被标记为 `Blocked-External`。
    pub fn is_blocked_external(&self, session_id: &str) -> bool {
        self.blocked_external.iter().any(|(s, _)| s == session_id)
    }

    pub fn blocked_external(&self) -> &[(String, String)] {
        &self.blocked_external
    }

    pub fn drain_actions(&mut self) -> Vec<DockAction> {
        std::mem::take(&mut self.actions)
    }
}

// ---------------------------------------------------------------------------
// 一键派生协同（Split & Delegate）
// ---------------------------------------------------------------------------

/// 一个后台派生的隔离 `Agent-Owned` 会话任务。
#[derive(Clone, Debug, PartialEq)]
pub struct DelegatedTask {
    pub session_id: String,
    pub agent_id: String,
    pub pane: PaneId,
    pub source_pane: PaneId,
    pub selection: String,
    pub lease_epoch: u64,
    pub progress: f32,
    pub summary: Option<String>,
}

/// `Split & Delegate`：选中页面文本或链接后按下快捷键，在后台派生隔离的
/// `Agent-Owned` 会话并发检索，并在侧边分屏实时观测进度与摘要回传。
#[derive(Clone, Debug)]
pub struct SplitDelegate {
    tiling: Tiling,
    next_session: u64,
    tasks: Vec<DelegatedTask>,
}

impl SplitDelegate {
    pub fn new(tiling: Tiling) -> Self {
        Self {
            tiling,
            next_session: 1,
            tasks: Vec::new(),
        }
    }

    /// 在当前聚焦窗格右侧分屏，派生一个新的隔离 `Agent-Owned` 会话。
    pub fn delegate(&mut self, agent_id: &str, selection: &str) -> DelegatedTask {
        let source_pane = self.tiling.focused;
        let pane = self.tiling.split_focused(Axis::Horizontal, 0.5);
        let session_id = format!("agent-{agent_id}-s{}", self.next_session);
        self.next_session += 1;
        let task = DelegatedTask {
            session_id,
            agent_id: agent_id.to_string(),
            pane,
            source_pane,
            selection: selection.to_string(),
            lease_epoch: 1,
            progress: 0.0,
            summary: None,
        };
        self.tasks.push(task.clone());
        task
    }

    /// 进度 / 摘要回传（`progress` 夹在 0.0..=1.0）。
    pub fn update_progress(
        &mut self,
        session_id: &str,
        progress: f32,
        summary: Option<&str>,
    ) -> bool {
        let Some(t) = self.tasks.iter_mut().find(|t| t.session_id == session_id) else {
            return false;
        };
        t.progress = progress.clamp(0.0, 1.0);
        if let Some(s) = summary {
            t.summary = Some(s.to_string());
        }
        true
    }

    pub fn tasks(&self) -> &[DelegatedTask] {
        &self.tasks
    }

    pub fn tiling(&self) -> &Tiling {
        &self.tiling
    }

    pub fn tiling_mut(&mut self) -> &mut Tiling {
        &mut self.tiling
    }
}

// ---------------------------------------------------------------------------
// 租约感知的 Cold-Evicted 内存仲裁与背压控制（总书 2.4）
// ---------------------------------------------------------------------------

/// 渲染态（总书 2.4 四态）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderState {
    AttachedVisible,
    DetachedSemantic,
    FrozenSuspended,
    ColdEvicted,
}

/// `Cold-Evicted` 归档态保留的轻量元数据（< 1KB），用于 `servo-core` 原地重建恢复。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EvictedSessionRecord {
    pub session_id: String,
    pub url: String,
    pub scroll_x: f64,
    pub scroll_y: f64,
    pub viewport_w: u32,
    pub viewport_h: u32,
    pub dpr: f64,
    pub page_zoom: f64,
    pub storage_partition: String,
    pub causal_parent: Option<String>,
}

#[derive(Clone, Debug)]
pub struct SessionMem {
    pub session_id: String,
    pub render: RenderState,
    pub lease: LeaseState,
    pub bytes: u64,
    pub last_used: u64,
    pub record: EvictedSessionRecord,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArbiterError {
    /// 全为活跃任务（不可驱逐）时的背压错误。
    ResourceExhausted {
        requested: u64,
        budget: u64,
        in_use: u64,
    },
}

/// 租约感知内存仲裁器：超预算时仅按 LRU 冷驱逐
/// `Detached-Semantic` / `Frozen-Suspended` 且租约为 `Unowned` 的后台会话；
/// 严禁驱逐 `Attached-Visible`、`Handoff-Suspended` 与持有活跃 `Agent-Owned` 租约的会话。
#[derive(Clone, Debug)]
pub struct MemoryArbiter {
    budget: u64,
    sessions: Vec<SessionMem>,
    tick: u64,
    evicted: Vec<EvictedSessionRecord>,
}

impl MemoryArbiter {
    pub fn new(budget: u64) -> Self {
        Self {
            budget,
            sessions: Vec::new(),
            tick: 0,
            evicted: Vec::new(),
        }
    }

    pub fn budget(&self) -> u64 {
        self.budget
    }

    pub fn in_use(&self) -> u64 {
        self.sessions.iter().map(|s| s.bytes).sum()
    }

    pub fn sessions(&self) -> &[SessionMem] {
        &self.sessions
    }

    pub fn get(&self, session_id: &str) -> Option<&SessionMem> {
        self.sessions.iter().find(|s| s.session_id == session_id)
    }

    pub fn evicted(&self) -> &[EvictedSessionRecord] {
        &self.evicted
    }

    pub fn is_evictable(s: &SessionMem) -> bool {
        matches!(
            s.render,
            RenderState::DetachedSemantic | RenderState::FrozenSuspended
        ) && matches!(s.lease, LeaseState::Unowned)
    }

    /// 登记一个已存在会话（不触发驱逐）。
    pub fn add_session(
        &mut self,
        record: EvictedSessionRecord,
        render: RenderState,
        lease: LeaseState,
        bytes: u64,
    ) {
        self.tick += 1;
        let last_used = self.tick;
        self.sessions.push(SessionMem {
            session_id: record.session_id.clone(),
            render,
            lease,
            bytes,
            last_used,
            record,
        });
    }

    /// 更新 LRU 时间戳。
    pub fn touch(&mut self, session_id: &str) {
        self.tick += 1;
        let tick = self.tick;
        if let Some(s) = self
            .sessions
            .iter_mut()
            .find(|s| s.session_id == session_id)
        {
            s.last_used = tick;
        }
    }

    pub fn set_render(&mut self, session_id: &str, render: RenderState) {
        if let Some(s) = self
            .sessions
            .iter_mut()
            .find(|s| s.session_id == session_id)
        {
            s.render = render;
        }
    }

    pub fn set_lease(&mut self, session_id: &str, lease: LeaseState) {
        if let Some(s) = self
            .sessions
            .iter_mut()
            .find(|s| s.session_id == session_id)
        {
            s.lease = lease;
        }
    }

    /// 新会话创建请求：超预算时按 LRU 冷驱逐可驱逐会话；仍不足则返回
    /// `ResourceExhausted` 背压错误（且不提交任何驱逐）。
    pub fn request_new_session(
        &mut self,
        record: EvictedSessionRecord,
        render: RenderState,
        lease: LeaseState,
        bytes: u64,
    ) -> Result<(), ArbiterError> {
        let in_use = self.in_use();
        if in_use + bytes <= self.budget {
            self.add_session(record, render, lease, bytes);
            return Ok(());
        }
        // 计划：按 LRU 顺序挑选可驱逐会话，先模拟再提交
        let mut candidates: Vec<(u64, usize)> = self
            .sessions
            .iter()
            .enumerate()
            .filter(|(_, s)| Self::is_evictable(s))
            .map(|(i, s)| (s.last_used, i))
            .collect();
        candidates.sort_by_key(|(t, _)| *t);
        let mut freed = 0u64;
        let mut plan: Vec<usize> = Vec::new();
        for (_, idx) in candidates {
            if in_use - freed + bytes <= self.budget {
                break;
            }
            freed += self.sessions[idx].bytes;
            plan.push(idx);
        }
        if in_use - freed + bytes > self.budget {
            return Err(ArbiterError::ResourceExhausted {
                requested: bytes,
                budget: self.budget,
                in_use,
            });
        }
        plan.sort_unstable_by(|a, b| b.cmp(a));
        for idx in plan {
            let s = self.sessions.remove(idx);
            self.evicted.push(s.record);
        }
        self.add_session(record, render, lease, bytes);
        Ok(())
    }

    /// 显式人工接口 `session.evict_cold`（不经控制面自动仲裁）。
    pub fn evict_cold(&mut self, session_id: &str) -> Option<EvictedSessionRecord> {
        let idx = self
            .sessions
            .iter()
            .position(|s| s.session_id == session_id)?;
        let s = self.sessions.remove(idx);
        self.evicted.push(s.record.clone());
        Some(s.record)
    }
}

// ---------------------------------------------------------------------------
// 命令面板（Command Palette）：模糊检索活跃与冷驱逐会话（总书 2.3）
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteState {
    Active,
    ColdEvicted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteEntry {
    pub session_id: String,
    pub title: String,
    pub url: String,
    pub state: PaletteState,
}

/// 模糊匹配：大小写不敏感子序列；连续命中加分，起始位置越靠前分越高。
fn fuzzy_score(query: &str, text: &str) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }
    let q: Vec<char> = query.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let mut qi = 0usize;
    let mut score = 0i32;
    let mut last_match: Option<usize> = None;
    let mut first_match: Option<usize> = None;
    for (ti, ch) in t.iter().enumerate() {
        if qi < q.len() && *ch == q[qi] {
            if first_match.is_none() {
                first_match = Some(ti);
            }
            if last_match == Some(ti.wrapping_sub(1)) {
                score += 2;
            } else {
                score += 1;
            }
            last_match = Some(ti);
            qi += 1;
            if qi == q.len() {
                break;
            }
        }
    }
    if qi < q.len() {
        return None;
    }
    let start = first_match.unwrap_or(0) as i32;
    Some(score * 10 - start)
}

#[derive(Clone, Debug, Default)]
pub struct CommandPalette {
    entries: Vec<PaletteEntry>,
    query: String,
    selected: usize,
}

impl CommandPalette {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, session_id: &str, title: &str, url: &str, state: PaletteState) {
        self.entries.push(PaletteEntry {
            session_id: session_id.to_string(),
            title: title.to_string(),
            url: url.to_string(),
            state,
        });
    }

    pub fn set_query(&mut self, query: &str) {
        self.query = query.to_string();
        self.selected = 0;
    }

    /// 更新某会话在面板中的状态（活跃 / 冷驱逐）。
    pub fn set_state(&mut self, session_id: &str, state: PaletteState) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.session_id == session_id) {
            e.state = state;
        }
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    /// 模糊检索活跃与冷驱逐会话（标题 / URL / session_id），按匹配分数降序稳定排序。
    pub fn results(&self) -> Vec<&PaletteEntry> {
        let mut scored: Vec<(i32, usize, &PaletteEntry)> = Vec::new();
        for (i, e) in self.entries.iter().enumerate() {
            let best = [
                fuzzy_score(&self.query, &e.title),
                fuzzy_score(&self.query, &e.url),
                fuzzy_score(&self.query, &e.session_id),
            ]
            .into_iter()
            .flatten()
            .max();
            if let Some(s) = best {
                scored.push((s, i, e));
            }
        }
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        scored.into_iter().map(|(_, _, e)| e).collect()
    }

    pub fn next(&mut self) {
        let n = self.results().len();
        if n > 0 {
            self.selected = (self.selected + 1) % n;
        }
    }

    pub fn prev(&mut self) {
        let n = self.results().len();
        if n > 0 {
            self.selected = (self.selected + n - 1) % n;
        }
    }

    pub fn selected(&self) -> Option<&PaletteEntry> {
        self.results().into_iter().nth(self.selected)
    }
}

// ---------------------------------------------------------------------------
// Stylo 网页重排规则切换器 + 引擎遥测 HUD（总书 2.3）
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StyleRuleSet {
    #[default]
    Default,
    /// 纯净阅读流
    PureReading,
    /// 代码文档双栏
    CodeDocsTwoColumn,
}

impl StyleRuleSet {
    pub fn label(self) -> &'static str {
        match self {
            StyleRuleSet::Default => "default",
            StyleRuleSet::PureReading => "pure-reading",
            StyleRuleSet::CodeDocsTwoColumn => "code-docs-two-column",
        }
    }

    pub fn next(self) -> Self {
        match self {
            StyleRuleSet::Default => StyleRuleSet::PureReading,
            StyleRuleSet::PureReading => StyleRuleSet::CodeDocsTwoColumn,
            StyleRuleSet::CodeDocsTwoColumn => StyleRuleSet::Default,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct StyleSwitcher {
    current: StyleRuleSet,
    per_pane: std::collections::BTreeMap<u64, StyleRuleSet>,
}

impl StyleSwitcher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn current(&self) -> StyleRuleSet {
        self.current
    }

    /// 全局循环切换规则集。
    pub fn switch(&mut self) -> StyleRuleSet {
        self.current = self.current.next();
        self.current
    }

    pub fn set_for_pane(&mut self, pane: PaneId, set: StyleRuleSet) {
        self.per_pane.insert(pane.0, set);
    }

    pub fn for_pane(&self, pane: PaneId) -> StyleRuleSet {
        self.per_pane.get(&pane.0).copied().unwrap_or(self.current)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TelemetrySnapshot {
    pub fps: f64,
    pub memory_in_use: u64,
    pub memory_budget: u64,
    pub active_sessions: usize,
    pub evicted_sessions: usize,
    pub handoff_suspended: usize,
}

#[derive(Clone, Debug, Default)]
pub struct TelemetryHud {
    snapshot: TelemetrySnapshot,
}

impl TelemetryHud {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update(&mut self, snapshot: TelemetrySnapshot) {
        self.snapshot = snapshot;
    }

    pub fn snapshot(&self) -> &TelemetrySnapshot {
        &self.snapshot
    }

    pub fn memory_ratio(&self) -> f64 {
        if self.snapshot.memory_budget == 0 {
            0.0
        } else {
            self.snapshot.memory_in_use as f64 / self.snapshot.memory_budget as f64
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id: &str) -> EvictedSessionRecord {
        EvictedSessionRecord {
            session_id: id.to_string(),
            url: format!("https://docs.rs/{id}"),
            scroll_x: 0.0,
            scroll_y: 120.0,
            viewport_w: 1280,
            viewport_h: 800,
            dpr: 2.0,
            page_zoom: 1.0,
            storage_partition: "default".to_string(),
            causal_parent: Some("n-parent".to_string()),
        }
    }

    #[test]
    fn handoff_dock_takeover_and_external_escape() {
        let mut dock = HandoffDock::new();
        dock.on_handoff_suspended(
            "s1",
            PaneId(2),
            "egress: POST to non-whitelisted domain",
            "https://bank.example/transfer",
        );
        assert_eq!(dock.entries().len(), 1);
        let e = &dock.entries()[0];
        assert!(e.highlighted);
        assert_eq!(e.pane, PaneId(2));
        assert!(e.reason.contains("egress"));

        // 人类完成操作按下释放键：销毁浮窗并发出 handoff.release
        let act = dock.release("s1").unwrap();
        assert_eq!(
            act,
            DockAction::HandoffRelease {
                session_id: "s1".to_string()
            }
        );
        assert!(dock.entries().is_empty());
        assert!(!dock.is_blocked_external("s1"));

        // Cloudflare 挑战 / 强制 2FA：一键外部逃生舱
        dock.on_handoff_suspended(
            "s2",
            PaneId(3),
            "cloudflare challenge",
            "https://challenge.example/",
        );
        let act = dock.escape_to_external("s2").unwrap();
        assert_eq!(
            act,
            DockAction::OpenExternalBrowser {
                session_id: "s2".to_string(),
                url: "https://challenge.example/".to_string()
            }
        );
        assert!(dock.entries().is_empty());
        assert!(dock.is_blocked_external("s2"));
        assert_eq!(
            dock.blocked_external(),
            &[("s2".to_string(), "https://challenge.example/".to_string())]
        );
        // 未知会话无动作
        assert!(dock.release("missing").is_none());
        assert!(dock.escape_to_external("missing").is_none());
        assert_eq!(dock.drain_actions().len(), 2);
        assert!(dock.drain_actions().is_empty());
    }

    #[test]
    fn split_and_delegate_spawns_isolated_agent_session() {
        let mut sd = SplitDelegate::new(Tiling::new(PaneId(1)));
        let task = sd.delegate("a7", "Servo 渲染管线");
        assert_eq!(task.agent_id, "a7");
        assert_eq!(task.source_pane, PaneId(1));
        assert_ne!(task.pane, PaneId(1));
        assert_eq!(task.lease_epoch, 1);
        assert_eq!(task.progress, 0.0);
        assert!(task.session_id.contains("a7"));

        // 侧边分屏：源窗格在左，派生窗格在右，各占一半
        let panes = sd
            .tiling()
            .layout(shell_tiling::Rect::new(0.0, 0.0, 1000.0, 800.0));
        assert_eq!(panes.len(), 2);
        let src = panes.iter().find(|(id, _)| *id == PaneId(1)).unwrap().1;
        let new = panes.iter().find(|(id, _)| *id == task.pane).unwrap().1;
        assert_eq!((src.x, src.w), (0.0, 500.0));
        assert_eq!((new.x, new.w), (500.0, 500.0));

        // 进度与摘要回传
        assert!(sd.update_progress(&task.session_id, 0.5, Some("已检索 3 条相关文档")));
        let t = &sd.tasks()[0];
        assert_eq!(t.progress, 0.5);
        assert_eq!(t.summary.as_deref(), Some("已检索 3 条相关文档"));
        assert!(sd.update_progress(&task.session_id, 2.0, None));
        assert_eq!(sd.tasks()[0].progress, 1.0);
        assert!(!sd.update_progress("missing", 0.1, None));

        // 再次派生：独立会话与窗格
        let task2 = sd.delegate("a7", "https://servo.org/");
        assert_ne!(task2.session_id, task.session_id);
        assert_ne!(task2.pane, task.pane);
        assert_eq!(
            sd.tiling()
                .layout(shell_tiling::Rect::new(0.0, 0.0, 1000.0, 800.0))
                .len(),
            3
        );
    }

    #[test]
    fn lease_aware_cold_eviction_and_backpressure() {
        let mut arb = MemoryArbiter::new(1000);
        arb.add_session(
            record("s1"),
            RenderState::AttachedVisible,
            LeaseState::HumanOwned,
            300,
        );
        arb.add_session(
            record("s2"),
            RenderState::DetachedSemantic,
            LeaseState::Unowned,
            300,
        );
        arb.add_session(
            record("s3"),
            RenderState::FrozenSuspended,
            LeaseState::Unowned,
            300,
        );
        arb.add_session(
            record("s4"),
            RenderState::DetachedSemantic,
            LeaseState::AgentOwned {
                agent_id: "a7".into(),
            },
            100,
        );
        assert_eq!(arb.in_use(), 1000);

        // 新会话 200B：按 LRU 驱逐 s2（t=2），s1/s4 不可驱逐
        arb.request_new_session(
            record("s5"),
            RenderState::AttachedVisible,
            LeaseState::HumanOwned,
            200,
        )
        .unwrap();
        assert_eq!(arb.evicted().len(), 1);
        assert_eq!(arb.evicted()[0].session_id, "s2");
        assert!(arb.sessions().iter().all(|s| s.session_id != "s2"));
        assert!(arb.sessions().iter().any(|s| s.session_id == "s4"));
        assert_eq!(arb.in_use(), 900);

        // 新会话 500B：仅剩 s3 可驱逐（300B），仍不足 → 背压错误，且不提交驱逐
        let err = arb
            .request_new_session(
                record("s6"),
                RenderState::AttachedVisible,
                LeaseState::HumanOwned,
                500,
            )
            .unwrap_err();
        assert_eq!(
            err,
            ArbiterError::ResourceExhausted {
                requested: 500,
                budget: 1000,
                in_use: 900
            }
        );
        assert_eq!(arb.evicted().len(), 1);
        assert!(arb.sessions().iter().any(|s| s.session_id == "s3"));

        // Handoff-Suspended 即使 Unowned 也不可驱逐
        arb.set_lease(
            "s3",
            LeaseState::HandoffSuspended {
                reason: "2fa".into(),
            },
        );
        assert!(!MemoryArbiter::is_evictable(
            arb.sessions()
                .iter()
                .find(|s| s.session_id == "s3")
                .unwrap()
        ));

        // 显式人工接口 session.evict_cold
        let rec = arb.evict_cold("s1").unwrap();
        assert_eq!(rec.session_id, "s1");
        assert_eq!(arb.in_use(), 600);
        assert_eq!(arb.evicted().len(), 2);

        // 归档记录 < 1KB
        let bytes = serde_json::to_vec(&rec).unwrap();
        assert!(bytes.len() < 1024, "record is {} bytes", bytes.len());
    }

    #[test]
    fn command_palette_fuzzy_search_active_and_evicted() {
        let mut p = CommandPalette::new();
        p.add(
            "s1",
            "Servo 渲染管线文档",
            "https://docs.rs/servo",
            PaletteState::Active,
        );
        p.add(
            "s2",
            "银行账户",
            "https://bank.example/account",
            PaletteState::ColdEvicted,
        );
        p.add(
            "s3",
            "Servo 博客",
            "https://servo.org/blog",
            PaletteState::Active,
        );

        // 空查询：全部会话
        assert_eq!(p.results().len(), 3);
        assert_eq!(p.selected().unwrap().session_id, "s1");

        // 大小写不敏感 + 只命中 Servo 相关
        p.set_query("SERVO");
        let ids: Vec<&str> = p.results().iter().map(|e| e.session_id.as_str()).collect();
        assert_eq!(ids, vec!["s1", "s3"]);

        // 模糊子序列（srv → Servo）
        p.set_query("srv");
        let ids: Vec<&str> = p.results().iter().map(|e| e.session_id.as_str()).collect();
        assert_eq!(ids, vec!["s1", "s3"]);

        // 冷驱逐会话也能被检索到
        p.set_query("银行");
        assert_eq!(p.results().len(), 1);
        assert_eq!(p.selected().unwrap().state, PaletteState::ColdEvicted);

        // 无命中
        p.set_query("zzz");
        assert!(p.results().is_empty());
        assert!(p.selected().is_none());

        // next / prev 循环回绕
        p.set_query("servo");
        assert_eq!(p.selected().unwrap().session_id, "s1");
        p.next();
        assert_eq!(p.selected().unwrap().session_id, "s3");
        p.next();
        assert_eq!(p.selected().unwrap().session_id, "s1");
        p.prev();
        assert_eq!(p.selected().unwrap().session_id, "s3");
    }

    #[test]
    fn style_switcher_and_telemetry_hud() {
        let mut sw = StyleSwitcher::new();
        assert_eq!(sw.current(), StyleRuleSet::Default);
        assert_eq!(sw.switch(), StyleRuleSet::PureReading);
        assert_eq!(sw.switch(), StyleRuleSet::CodeDocsTwoColumn);
        assert_eq!(sw.switch(), StyleRuleSet::Default);
        // 逐窗格覆盖
        sw.set_for_pane(PaneId(2), StyleRuleSet::PureReading);
        assert_eq!(sw.for_pane(PaneId(2)), StyleRuleSet::PureReading);
        assert_eq!(sw.for_pane(PaneId(1)), StyleRuleSet::Default);
        sw.switch();
        assert_eq!(sw.for_pane(PaneId(1)), StyleRuleSet::PureReading);
        assert_eq!(sw.for_pane(PaneId(2)), StyleRuleSet::PureReading);
        assert_eq!(
            StyleRuleSet::CodeDocsTwoColumn.label(),
            "code-docs-two-column"
        );

        let mut hud = TelemetryHud::new();
        assert_eq!(hud.memory_ratio(), 0.0);
        hud.update(TelemetrySnapshot {
            fps: 59.5,
            memory_in_use: 750,
            memory_budget: 1000,
            active_sessions: 3,
            evicted_sessions: 2,
            handoff_suspended: 1,
        });
        assert_eq!(hud.snapshot().fps, 59.5);
        assert_eq!(hud.snapshot().evicted_sessions, 2);
        assert!((hud.memory_ratio() - 0.75).abs() < 1e-9);
    }

    #[test]
    fn hud_state_snapshot() {
        let mut dock = HandoffDock::new();
        dock.on_handoff_suspended(
            "s1",
            PaneId(2),
            "egress: POST to non-whitelisted domain",
            "https://bank.example/transfer",
        );
        dock.on_handoff_suspended(
            "s2",
            PaneId(3),
            "cloudflare challenge",
            "https://challenge.example/",
        );
        dock.escape_to_external("s2");

        let mut pal = CommandPalette::new();
        pal.add(
            "s1",
            "Servo 渲染管线",
            "https://docs.rs/servo",
            PaletteState::Active,
        );
        pal.add(
            "s2",
            "Cloudflare Challenge",
            "https://challenge.example/",
            PaletteState::ColdEvicted,
        );
        pal.add(
            "s3",
            "Example Domain",
            "https://example.com",
            PaletteState::Active,
        );
        pal.set_query("servo");
        pal.next();

        let mut sw = StyleSwitcher::new();
        sw.switch();
        sw.set_for_pane(PaneId(2), StyleRuleSet::CodeDocsTwoColumn);

        let mut hud = TelemetryHud::new();
        hud.update(TelemetrySnapshot {
            fps: 60.0,
            memory_in_use: 512,
            memory_budget: 1024,
            active_sessions: 2,
            evicted_sessions: 1,
            handoff_suspended: 1,
        });

        let snapshot = serde_json::json!({
            "dock": dock.entries().iter().map(|e| serde_json::json!({
                "session_id": e.session_id,
                "pane": e.pane.0,
                "reason": e.reason,
                "url": e.url,
                "highlighted": e.highlighted,
            })).collect::<Vec<_>>(),
            "blocked_external": dock.blocked_external().iter().map(|(s, u)| serde_json::json!({
                "session_id": s,
                "url": u,
            })).collect::<Vec<_>>(),
            "palette": {
                "query": pal.query(),
                "results": pal.results().iter().map(|e| serde_json::json!({
                    "session_id": e.session_id,
                    "title": e.title,
                    "state": format!("{:?}", e.state),
                })).collect::<Vec<_>>(),
                "selected": pal.selected().map(|e| e.session_id.clone()),
            },
            "style": {
                "current": sw.current().label(),
                "pane1": sw.for_pane(PaneId(1)).label(),
                "pane2": sw.for_pane(PaneId(2)).label(),
            },
            "telemetry": {
                "fps": hud.snapshot().fps,
                "memory_ratio": hud.memory_ratio(),
                "active_sessions": hud.snapshot().active_sessions,
                "evicted_sessions": hud.snapshot().evicted_sessions,
                "handoff_suspended": hud.snapshot().handoff_suspended,
            },
        });
        assert_eq!(
            snapshot,
            serde_json::json!({
                "dock": [{
                    "session_id": "s1",
                    "pane": 2,
                    "reason": "egress: POST to non-whitelisted domain",
                    "url": "https://bank.example/transfer",
                    "highlighted": true,
                }],
                "blocked_external": [{"session_id": "s2", "url": "https://challenge.example/"}],
                "palette": {
                    "query": "servo",
                    "results": [{"session_id": "s1", "title": "Servo 渲染管线", "state": "Active"}],
                    "selected": "s1",
                },
                "style": {
                    "current": "pure-reading",
                    "pane1": "pure-reading",
                    "pane2": "code-docs-two-column",
                },
                "telemetry": {
                    "fps": 60.0,
                    "memory_ratio": 0.5,
                    "active_sessions": 2,
                    "evicted_sessions": 1,
                    "handoff_suspended": 1,
                },
            })
        );
    }

    #[test]
    fn command_palette_filtering_order_and_wrap() {
        let mut pal = CommandPalette::new();
        pal.add(
            "s1",
            "Servo 渲染管线",
            "https://servo.org/docs",
            PaletteState::Active,
        );
        pal.add(
            "s2",
            "Rust 异步运行时",
            "https://docs.rs/tokio",
            PaletteState::ColdEvicted,
        );
        pal.add(
            "s3",
            "离线阅读笔记",
            "https://example.com/reading",
            PaletteState::Active,
        );
        pal.add(
            "s4",
            "Servo 样式重排",
            "https://servo.org/style",
            PaletteState::ColdEvicted,
        );

        // 空查询：全部条目按加入顺序返回
        let all: Vec<&str> = pal
            .results()
            .iter()
            .map(|e| e.session_id.as_str())
            .collect();
        assert_eq!(all, ["s1", "s2", "s3", "s4"]);
        assert_eq!(pal.selected().map(|e| e.session_id.as_str()), Some("s1"));

        // 大小写不敏感子序列匹配；同分按加入顺序稳定排序
        pal.set_query("SERVO");
        let hits: Vec<&str> = pal
            .results()
            .iter()
            .map(|e| e.session_id.as_str())
            .collect();
        assert_eq!(hits, ["s1", "s4"]);

        // URL 命中：标题不匹配也能找到
        pal.set_query("tokio");
        let hits: Vec<&str> = pal
            .results()
            .iter()
            .map(|e| e.session_id.as_str())
            .collect();
        assert_eq!(hits, ["s2"]);

        pal.set_query("srv");
        let hits: Vec<&str> = pal
            .results()
            .iter()
            .map(|e| e.session_id.as_str())
            .collect();
        assert_eq!(hits, ["s1", "s4"]);

        // 无命中：next/prev 不越界，selected 为 None
        pal.set_query("zzz");
        assert!(pal.results().is_empty());
        pal.next();
        pal.prev();
        assert!(pal.selected().is_none());

        // 选中项循环 + 状态更新
        pal.set_query("servo");
        pal.next();
        assert_eq!(pal.selected().map(|e| e.session_id.as_str()), Some("s4"));
        pal.next();
        assert_eq!(pal.selected().map(|e| e.session_id.as_str()), Some("s1"));
        pal.prev();
        assert_eq!(pal.selected().map(|e| e.session_id.as_str()), Some("s4"));
        pal.set_state("s4", PaletteState::Active);
        assert_eq!(pal.results()[1].state, PaletteState::Active);
        assert_eq!(pal.query(), "servo");
    }

    #[test]
    fn handoff_dock_multi_entry_state_snapshot() {
        let mut dock = HandoffDock::new();
        dock.on_handoff_suspended(
            "s1",
            PaneId(1),
            "egress: POST to non-whitelisted domain",
            "https://bank.example/transfer",
        );
        dock.on_handoff_suspended(
            "s2",
            PaneId(2),
            "cloudflare challenge",
            "https://challenge.example/",
        );
        dock.on_handoff_suspended("s3", PaneId(3), "captcha", "https://captcha.example/");

        let snapshot: Vec<(String, u64, bool)> = dock
            .entries()
            .iter()
            .map(|e| (e.session_id.clone(), e.pane.0, e.highlighted))
            .collect();
        assert_eq!(
            snapshot,
            vec![
                ("s1".to_string(), 1, true),
                ("s2".to_string(), 2, true),
                ("s3".to_string(), 3, true),
            ]
        );

        // 释放中间条目不影响其余条目
        assert_eq!(
            dock.release("s2"),
            Some(DockAction::HandoffRelease {
                session_id: "s2".to_string()
            })
        );
        assert_eq!(
            dock.entries()
                .iter()
                .map(|e| e.session_id.as_str())
                .collect::<Vec<_>>(),
            ["s1", "s3"]
        );
        // 重复释放无动作
        assert!(dock.release("s2").is_none());

        // 外部逃生舱：从浮窗移除并记录 blocked_external
        assert_eq!(
            dock.escape_to_external("s3"),
            Some(DockAction::OpenExternalBrowser {
                session_id: "s3".to_string(),
                url: "https://captcha.example/".to_string()
            })
        );
        assert_eq!(dock.entries().len(), 1);
        assert_eq!(dock.entries()[0].session_id, "s1");
        assert!(dock.is_blocked_external("s3"));
        assert!(!dock.is_blocked_external("s1"));
        assert_eq!(
            dock.blocked_external(),
            &[("s3".to_string(), "https://captcha.example/".to_string())]
        );
        // 动作队列顺序固定，drain 后清空
        let actions = dock.drain_actions();
        assert_eq!(actions.len(), 2);
        assert_eq!(
            actions[0],
            DockAction::HandoffRelease {
                session_id: "s2".to_string()
            }
        );
        assert!(dock.drain_actions().is_empty());
    }

    #[test]
    fn palette_empty_query_state_and_style_overrides() {
        let mut pal = CommandPalette::new();
        pal.add(
            "s1",
            "GitHub 仓库",
            "https://github.com/x",
            PaletteState::Active,
        );
        pal.add(
            "s2",
            "Servo 渲染",
            "https://servo.org/",
            PaletteState::ColdEvicted,
        );
        // 空查询返回全部条目，保持插入顺序
        assert_eq!(
            pal.results()
                .iter()
                .map(|e| e.session_id.as_str())
                .collect::<Vec<_>>(),
            ["s1", "s2"]
        );
        assert_eq!(pal.selected().map(|e| e.session_id.as_str()), Some("s1"));

        // 大小写不敏感子序列命中；连续命中优先于分散命中
        pal.set_query("GITHUB");
        assert_eq!(
            pal.results()
                .iter()
                .map(|e| e.session_id.as_str())
                .collect::<Vec<_>>(),
            ["s1"]
        );
        // 无匹配：next/prev 不 panic，selected 为 None
        pal.set_query("zzz-no-match");
        assert!(pal.results().is_empty());
        pal.next();
        pal.prev();
        assert!(pal.selected().is_none());

        // 状态更新反映到结果条目
        pal.set_query("");
        pal.set_state("s2", PaletteState::Active);
        assert_eq!(
            pal.results()
                .iter()
                .find(|e| e.session_id == "s2")
                .map(|e| e.state),
            Some(PaletteState::Active)
        );
        // 未知会话的状态更新是 no-op
        pal.set_state("missing", PaletteState::ColdEvicted);
        assert_eq!(pal.results().len(), 2);

        // 样式切换器：全局循环 + 每窗格覆盖回退
        let mut sw = StyleSwitcher::new();
        assert_eq!(sw.current(), StyleRuleSet::Default);
        assert_eq!(sw.switch(), StyleRuleSet::PureReading);
        assert_eq!(sw.for_pane(PaneId(1)), StyleRuleSet::PureReading);
        sw.set_for_pane(PaneId(1), StyleRuleSet::CodeDocsTwoColumn);
        assert_eq!(sw.for_pane(PaneId(1)), StyleRuleSet::CodeDocsTwoColumn);
        assert_eq!(sw.for_pane(PaneId(2)), StyleRuleSet::PureReading);
        assert_eq!(sw.switch(), StyleRuleSet::CodeDocsTwoColumn);
        assert_eq!(sw.switch(), StyleRuleSet::Default);
    }
}
