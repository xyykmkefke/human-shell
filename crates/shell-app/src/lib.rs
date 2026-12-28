//! shell-app — 逐 `WebView` 帧调度器（分级刷新率）与 OS Keychain 来源绑定填充逻辑（总书 2.2 / 2.3）。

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

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(kc.fill_for("https://bank.example/other?x=1").unwrap().username, "alice");
        assert_eq!(kc.fill_for("HTTPS://Bank.Example:443/").unwrap().username, "alice");
        // 换端口 / 换 scheme / 子域 → 不匹配
        assert!(kc.fill_for("https://bank.example:8443/").is_none());
        assert!(kc.fill_for("http://bank.example/").is_none());
        assert!(kc.fill_for("https://sub.bank.example/").is_none());
        // 非默认端口保留
        assert_eq!(kc.fill_for("http://localhost:8080/x").unwrap().username, "bob");
        assert!(kc.fill_for("http://localhost:9090/x").is_none());
        // 规范化
        assert_eq!(normalize_origin("https://a.example:443/p").as_deref(), Some("https://a.example"));
        assert_eq!(normalize_origin("http://a.example:80").as_deref(), Some("http://a.example"));
        assert_eq!(normalize_origin("not a url"), None);
    }
}
