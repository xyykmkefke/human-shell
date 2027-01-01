//! human-shell · 日常入口 `shell-launch`（M1–M4）：
//! 真实 winit 窗口 + `ShellSession` + 每窗格独立 Servo `WebView`/`RenderingContext`，
//! 按平铺布局把各窗格像素合成到主画面（CPU 拼接）；支持地址栏（`Ctrl+L`）、
//! 页内查找（`Ctrl+F`，滚动定位 + Enter 下一个命中）、命令面板（`Ctrl+Shift+P`）、
//! 平铺键位（`Ctrl+Shift+H/V/W`、`Alt+H/J/K/L`）、工作区持久化（`--workspace`）
//! 与 Handoff Dock 接管闭环（`--mcp`/`--bridge`/`--spool`，经 `browserd-mcp` 控制面）。
//!
//! 用法：
//!   shell-launch [url] [--frames N] [--seconds S] [--title TEXT]
//!                [--workspace PATH] [--mcp PATH --bridge PATH --spool DIR]
//!                [--auto-release-ms N]

use std::cell::{Cell, RefCell};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ab_glyph::{Font, FontArc, FontVec, PxScale, ScaleFont};
use dpi::PhysicalSize;
use euclid::Scale;
use gleam::gl;
use serde_json::{json, Value};
use servo::{
    ClipboardDelegate, Code, ColorPicker as ServoColorPicker, CompositionEvent, CompositionState,
    ContextMenu, ContextMenuAction, ContextMenuItem, DevicePoint, EmbedderControl,
    EmbedderControlId, FilePicker as ServoFilePicker, ImeEvent, InputEvent, KeyState,
    KeyboardEvent, Location, Modifiers, MouseButton, MouseButtonAction, MouseButtonEvent,
    MouseMoveEvent, RenderingContext, RgbColor, SelectElement, SelectElementOptionOrOptgroup,
    ServoBuilder, SimpleDialog as ServoSimpleDialog, StringRequest, TooltipControl,
    UserContentManager, UserScript, WebView, WebViewBuilder, WebViewDelegate, WebViewPoint,
    WheelDelta, WheelEvent, WheelMode,
};
use shell_app::{Action, Keymap, ShellSession};
use shell_compositor::SurfaceSpec;
use shell_hud::PaletteState;
use shell_tiling::{PaneId, PaneTransform, Rect};
use shell_widgets as widgets;
use surfman::{
    Connection, ContextAttributeFlags, ContextAttributes, GLApi, GLVersion, SurfaceAccess,
    SurfaceType,
};
use url::Url;
use webrender_api::units::DeviceIntRect;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition};
use winit::event::{
    ElementState, Ime, KeyEvent, MouseButton as WinitMouseButton, MouseScrollDelta, WindowEvent,
};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::raw_window_handle::HasWindowHandle;
use winit::window::{Window, WindowId};

const WIDTH: u32 = 800;
const HEIGHT: u32 = 600;

fn log(msg: &str) {
    println!("[shell-launch] {msg}");
}

struct Cli {
    url: String,
    frames: Option<u32>,
    seconds: Option<u64>,
    title: Option<String>,
    workspace: Option<String>,
    mcp: Option<String>,
    bridge: Option<String>,
    spool: Option<String>,
    auto_release_ms: u64,
    bookmarks: Option<String>,
    history: Option<String>,
    graph_spool: Option<String>,
    graph_stream: Option<String>,
    graph_root: Option<String>,
    bg_cli: Option<String>,
}

fn parse_cli() -> Result<Cli, String> {
    let mut cli = Cli {
        url: "about:blank".to_string(),
        frames: None,
        seconds: None,
        title: None,
        workspace: None,
        mcp: None,
        bridge: None,
        spool: None,
        auto_release_ms: 1500,
        bookmarks: None,
        history: None,
        graph_spool: None,
        graph_stream: None,
        graph_root: None,
        bg_cli: None,
    };
    let mut args = std::env::args().skip(1);
    let mut url_set = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--frames" => {
                let v = args.next().ok_or("--frames requires a value")?;
                cli.frames = Some(v.parse().map_err(|_| format!("bad --frames: {v}"))?);
            }
            "--seconds" => {
                let v = args.next().ok_or("--seconds requires a value")?;
                cli.seconds = Some(v.parse().map_err(|_| format!("bad --seconds: {v}"))?);
            }
            "--title" => {
                cli.title = Some(args.next().ok_or("--title requires a value")?);
            }
            "--workspace" => {
                cli.workspace = Some(args.next().ok_or("--workspace requires a value")?);
            }
            "--mcp" => {
                cli.mcp = Some(args.next().ok_or("--mcp requires a value")?);
            }
            "--bridge" => {
                cli.bridge = Some(args.next().ok_or("--bridge requires a value")?);
            }
            "--spool" => {
                cli.spool = Some(args.next().ok_or("--spool requires a value")?);
            }
            "--auto-release-ms" => {
                let v = args.next().ok_or("--auto-release-ms requires a value")?;
                cli.auto_release_ms = v
                    .parse()
                    .map_err(|_| format!("bad --auto-release-ms: {v}"))?;
            }
            "--bookmarks" => {
                cli.bookmarks = Some(args.next().ok_or("--bookmarks requires a value")?);
            }
            "--history" => {
                cli.history = Some(args.next().ok_or("--history requires a value")?);
            }
            "--graph-spool" => {
                cli.graph_spool = Some(args.next().ok_or("--graph-spool requires a value")?);
            }
            "--graph-stream" => {
                cli.graph_stream = Some(args.next().ok_or("--graph-stream requires a value")?);
            }
            "--graph-root" => {
                cli.graph_root = Some(args.next().ok_or("--graph-root requires a value")?);
            }
            "--bg-cli" => {
                cli.bg_cli = Some(args.next().ok_or("--bg-cli requires a value")?);
            }
            "-h" | "--help" => {
                println!(
                    "usage: shell-launch [url] [--frames N] [--seconds S] [--title TEXT]\n  \
                     [--workspace PATH] [--bookmarks PATH] [--history PATH]\n  \
                     [--graph-spool DIR] [--graph-stream ID] [--graph-root DIR] [--bg-cli PATH]\n  \
                     [--mcp PATH --bridge PATH --spool DIR] [--auto-release-ms N]\n  \
                     url defaults to about:blank"
                );
                std::process::exit(0);
            }
            other if !url_set => {
                cli.url = other.to_string();
                url_set = true;
            }
            other => return Err(format!("unexpected argument: {other}")),
        }
    }
    Ok(cli)
}

fn normalize_url(raw: &str) -> Option<Url> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    let candidate = if t.contains("://")
        || t.starts_with("about:")
        || t.starts_with("data:")
        || t.starts_with("file:")
    {
        t.to_string()
    } else if t.starts_with("localhost") || t.starts_with("127.0.0.1") {
        format!("http://{t}")
    } else {
        format!("https://{t}")
    };
    Url::parse(&candidate).ok()
}

// ---------------------------------------------------------------------------
// 进程内 Servo RenderingContext（surfman + gleam/glow）
// ---------------------------------------------------------------------------

fn s<T, E: std::fmt::Debug>(r: Result<T, E>) -> Result<T, String> {
    r.map_err(|e| format!("{e:?}"))
}

#[derive(Debug, Clone)]
enum ShellUserEvent {
    ServoWake,
    McpEvent,
}

#[derive(Clone)]
struct WinitWaker(EventLoopProxy<ShellUserEvent>);

impl servo::EventLoopWaker for WinitWaker {
    fn clone_box(&self) -> Box<dyn servo::EventLoopWaker> {
        Box::new(self.clone())
    }
    fn wake(&self) {
        let _ = self.0.send_event(ShellUserEvent::ServoWake);
    }
}

struct ShellClipboard {
    fallback: Mutex<String>,
}

impl ShellClipboard {
    fn new() -> Self {
        Self {
            fallback: Mutex::new(String::new()),
        }
    }
    fn read_text(&self) -> String {
        if let Ok(mut cb) = arboard::Clipboard::new() {
            if let Ok(text) = cb.get_text() {
                if let Ok(mut f) = self.fallback.lock() {
                    *f = text.clone();
                }
                return text;
            }
        }
        self.fallback.lock().map(|g| g.clone()).unwrap_or_default()
    }
    fn write_text(&self, text: &str) {
        if let Ok(mut f) = self.fallback.lock() {
            *f = text.to_string();
        }
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_text(text.to_string());
        }
    }
    fn clear_text(&self) {
        if let Ok(mut f) = self.fallback.lock() {
            f.clear();
        }
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.clear();
        }
    }
}

impl ClipboardDelegate for ShellClipboard {
    fn clear(&self, _webview: WebView) {
        self.clear_text();
        log("clipboard clear");
    }
    fn get_text(&self, _webview: WebView, request: StringRequest) {
        let text = self.read_text();
        log(&format!("clipboard get text_len={}", text.chars().count()));
        request.success(text);
    }
    fn set_text(&self, _webview: WebView, new_contents: String) {
        log(&format!(
            "clipboard set text_len={}",
            new_contents.chars().count()
        ));
        self.write_text(&new_contents);
    }
}

struct PaneControls {
    ime_id: Option<EmbedderControlId>,
    ime_area: Option<(i32, i32, i32, i32)>,
    menu: Option<ContextMenu>,
    select: Option<SelectElement>,
    color: Option<ServoColorPicker>,
    file: Option<ServoFilePicker>,
    dialog: Option<(EmbedderControlId, ServoSimpleDialog)>,
    downloads: Vec<(EmbedderControlId, ServoSimpleDialog, String)>,
    tooltip: Option<TooltipControl>,
    hidden: Vec<EmbedderControlId>,
}

struct LaunchDelegate {
    pane: PaneId,
    frames: Cell<u32>,
    dirty: Cell<bool>,
    complete: Cell<bool>,
    saw_progress: Cell<bool>,
    controls: Rc<RefCell<PaneControls>>,
}

impl WebViewDelegate for LaunchDelegate {
    fn notify_new_frame_ready(&self, _: WebView) {
        self.frames.set(self.frames.get() + 1);
        self.dirty.set(true);
    }
    fn notify_load_status_changed(&self, _: WebView, status: servo::LoadStatus) {
        if format!("{status:?}") == "Complete" {
            self.complete.set(true);
        } else {
            self.saw_progress.set(true);
        }
    }
    fn show_embedder_control(&self, _: WebView, control: EmbedderControl) {
        let control_id = control.id();
        match control {
            EmbedderControl::InputMethod(ime) => {
                let pos = ime.position();
                let area = (pos.min.x, pos.min.y, pos.width(), pos.height());
                log(&format!(
                    "ime control pane={} type={:?} position=({},{},{},{}) insertion={:?} text_len={} multiline={}",
                    self.pane.0,
                    ime.input_method_type(),
                    area.0,
                    area.1,
                    area.2,
                    area.3,
                    ime.insertion_point(),
                    ime.text().chars().count(),
                    ime.multiline()
                ));
                let mut c = self.controls.borrow_mut();
                c.ime_id = Some(ime.id());
                c.ime_area = Some(area);
            }
            EmbedderControl::ContextMenu(menu) => {
                let pos = menu.position();
                log(&format!(
                    "context menu request pane={} position=({},{},{},{}) items={}",
                    self.pane.0,
                    pos.min.x,
                    pos.min.y,
                    pos.width(),
                    pos.height(),
                    menu.items().len()
                ));
                self.controls.borrow_mut().menu = Some(menu);
            }
            EmbedderControl::SelectElement(select) => {
                let pos = select.position();
                log(&format!(
                    "select control pane={} position=({},{},{},{}) options={} multiple={}",
                    self.pane.0,
                    pos.min.x,
                    pos.min.y,
                    pos.width(),
                    pos.height(),
                    select.options().len(),
                    select.allow_select_multiple()
                ));
                self.controls.borrow_mut().select = Some(select);
            }
            EmbedderControl::ColorPicker(picker) => {
                let pos = picker.position();
                log(&format!(
                    "color picker control pane={} position=({},{},{},{}) color={}",
                    self.pane.0,
                    pos.min.x,
                    pos.min.y,
                    pos.width(),
                    pos.height(),
                    picker
                        .current_color()
                        .map(hex_from_rgb)
                        .unwrap_or_else(|| "none".to_string())
                ));
                self.controls.borrow_mut().color = Some(picker);
            }
            EmbedderControl::FilePicker(picker) => {
                let filters: Vec<String> = picker
                    .filter_patterns()
                    .iter()
                    .map(|f| f.0.clone())
                    .collect();
                log(&format!(
                    "file picker control pane={} multiple={} directory={} filters={:?} current={}",
                    self.pane.0,
                    picker.allow_select_multiple(),
                    picker.select_directory(),
                    filters,
                    picker.current_paths().len()
                ));
                self.controls.borrow_mut().file = Some(picker);
            }
            EmbedderControl::SimpleDialog(dialog) => {
                let message = dialog.message().to_string();
                if message.starts_with(DOWNLOAD_SENTINEL) {
                    self.controls
                        .borrow_mut()
                        .downloads
                        .push((control_id, dialog, message));
                    return;
                }
                let kind = match &dialog {
                    ServoSimpleDialog::Alert(_) => "Alert",
                    ServoSimpleDialog::Confirm(_) => "Confirm",
                    ServoSimpleDialog::Prompt(_) => "Prompt",
                };
                log(&format!(
                    "dialog control pane={} kind={} message={:?}",
                    self.pane.0, kind, message
                ));
                self.controls.borrow_mut().dialog = Some((control_id, dialog));
            }
            EmbedderControl::Tooltip(tooltip) => {
                log(&format!(
                    "tooltip control pane={} text={:?}",
                    self.pane.0, tooltip.text
                ));
                self.controls.borrow_mut().tooltip = Some(tooltip);
            }
        }
    }
    fn hide_embedder_control(&self, _: WebView, control_id: EmbedderControlId) {
        let mut c = self.controls.borrow_mut();
        c.hidden.push(control_id);
        if c.ime_id == Some(control_id) {
            c.ime_id = None;
            c.ime_area = None;
            log(&format!("ime control hidden pane={}", self.pane.0));
        }
        if c.tooltip.as_ref().map(|t| t.id) == Some(control_id) {
            c.tooltip = None;
        }
        if c.select.as_ref().map(|s| s.id()) == Some(control_id) {
            c.select = None;
        }
        if c.color.as_ref().map(|s| s.id()) == Some(control_id) {
            c.color = None;
        }
        if c.file.as_ref().map(|s| s.id()) == Some(control_id) {
            c.file = None;
        }
        if c.dialog.as_ref().map(|(id, _)| *id) == Some(control_id) {
            c.dialog = None;
        }
        log(&format!(
            "embedder control hidden pane={} id={:?}",
            self.pane.0, control_id
        ));
    }
}

// ---------------------------------------------------------------------------
// Handoff Dock 控制面（browserd-mcp stdio JSON-RPC 2.0）
// ---------------------------------------------------------------------------

enum ShellEvent {
    AgentSuspended {
        session_id: String,
        reason: String,
        url: String,
    },
    ReleaseDone {
        summary: String,
    },
}

struct McpClient {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl McpClient {
    fn spawn(program: &str, bridge: &str, spool: &str) -> Result<Self, String> {
        let mut child = Command::new(program)
            .env("BROWSERD_SERVO_BRIDGE", bridge)
            .env("BROWSERD_SPOOL", spool)
            .env("BROWSERD_STREAM", "shell-launch")
            .env("BROWSERD_WHITELIST", "agent-a7-s1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("spawn {program}: {e}"))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = BufReader::new(child.stdout.take().ok_or("no stdout")?);
        Ok(Self {
            child,
            stdin,
            stdout,
            next_id: 0,
        })
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next_id += 1;
        let req = json!({
            "jsonrpc": "2.0",
            "id": self.next_id,
            "method": method,
            "params": params,
        });
        writeln!(self.stdin, "{req}").map_err(|e| format!("write: {e}"))?;
        self.stdin.flush().map_err(|e| format!("flush: {e}"))?;
        loop {
            let mut line = String::new();
            let n = self
                .stdout
                .read_line(&mut line)
                .map_err(|e| format!("read: {e}"))?;
            if n == 0 {
                return Err("mcp closed stdout".into());
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let v: Value = serde_json::from_str(trimmed).map_err(|e| format!("bad json: {e}"))?;
            if let Some(err) = v.get("error") {
                return Err(format!("rpc error: {err}"));
            }
            return Ok(v.get("result").cloned().unwrap_or(Value::Null));
        }
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        let _ = writeln!(self.stdin, "{}", json!({ "id": 0, "method": "shutdown" }));
        let _ = self.stdin.flush();
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(2) {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn serve_handoff_page(listener: TcpListener) {
    let body = "<!doctype html><html><head><title>Shell Launch Handoff</title></head>\
<body><h1>日常入口 Handoff 演示</h1>\
<p id=\"p\">Handoff Dock 接管闭环 password=hunter2</p>\
</body></html>";
    for stream in listener.incoming() {
        let Ok(mut s) = stream else { continue };
        let mut buf = [0u8; 2048];
        let _ = s.read(&mut buf);
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = s.write_all(resp.as_bytes());
        let _ = s.flush();
    }
}

fn run_mcp_handoff(
    mcp: &str,
    bridge: &str,
    spool: &str,
    events: Sender<ShellEvent>,
    release_rx: Receiver<()>,
    wake: EventLoopProxy<ShellUserEvent>,
) -> String {
    let listener = match TcpListener::bind(("127.0.0.1", 0)) {
        Ok(l) => l,
        Err(e) => return format!("bind failed: {e}"),
    };
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
    std::thread::spawn(move || serve_handoff_page(listener));
    std::thread::sleep(Duration::from_millis(100));

    let mut client = match McpClient::spawn(mcp, bridge, spool) {
        Ok(c) => c,
        Err(e) => return format!("spawn failed: {e}"),
    };
    let human = "human-socketpair-token";
    let agent = "agent-pairing-issued-token";
    let created = client.call(
        "session.create",
        json!({
            "_capability_token": human,
            "session_id": "human-s1",
            "lease_epoch": 1,
            "request_id": "launch-c1",
        }),
    );
    match created {
        Ok(v) => log(&format!("mcp session.create ok owner={}", v["owner"])),
        Err(e) => return format!("session.create failed: {e}"),
    }
    let url = format!("http://127.0.0.1:{port}/page.html");
    let nav = match client.call(
        "navigate",
        json!({
            "_capability_token": human,
            "session_id": "human-s1",
            "url": url,
            "lease_epoch": 1,
            "request_id": "launch-n1",
        }),
    ) {
        Ok(v) => v,
        Err(e) => return format!("navigate failed: {e}"),
    };
    log(&format!(
        "mcp navigate title={} load_status={}",
        nav["title"], nav["load_status"]
    ));
    let tree = match client.call(
        "semantic.get_tree",
        json!({ "_capability_token": human, "session_id": "human-s1" }),
    ) {
        Ok(v) => v,
        Err(e) => return format!("semantic.get_tree failed: {e}"),
    };
    let nodes = tree["nodes"].as_array().cloned().unwrap_or_default();
    let names: Vec<String> = nodes
        .iter()
        .filter_map(|n| n["name"].as_str().map(|s| s.to_string()))
        .collect();
    let redacted = names.iter().any(|n| n.contains("password=[REDACTED]"));
    let leaked = names.iter().any(|n| n.contains("hunter2"));
    log(&format!(
        "mcp semantic.get_tree nodes={} redacted={} leaked={}",
        nodes.len(),
        redacted,
        leaked
    ));

    let agent_created = client.call(
        "session.create",
        json!({
            "_capability_token": agent,
            "session_id": "agent-a7-s1",
            "agent_id": "a7",
            "domains": ["docs.rs"],
            "lease_epoch": 1,
            "request_id": "launch-a1",
        }),
    );
    match agent_created {
        Ok(v) => log(&format!(
            "mcp agent session.create owner={} whitelist={}",
            v["owner"], v["policy"]["domain_whitelist"]
        )),
        Err(e) => return format!("agent session.create failed: {e}"),
    }
    let reason = match client.call(
        "navigate",
        json!({
            "_capability_token": agent,
            "session_id": "agent-a7-s1",
            "url": url,
            "lease_epoch": 1,
            "request_id": "launch-a2",
        }),
    ) {
        Ok(v) => return format!("agent navigate unexpectedly allowed: {v}"),
        Err(e) => {
            log(&format!("mcp agent navigate blocked: {e}"));
            e
        }
    };
    let _ = events.send(ShellEvent::AgentSuspended {
        session_id: "agent-a7-s1".to_string(),
        reason,
        url: url.clone(),
    });
    let _ = wake.send_event(ShellUserEvent::McpEvent);
    if release_rx.recv_timeout(Duration::from_secs(10)).is_err() {
        return "timed out waiting for shell handoff.release".to_string();
    }
    let released = match client.call(
        "handoff.release",
        json!({ "_capability_token": human, "session_id": "agent-a7-s1" }),
    ) {
        Ok(v) => v,
        Err(e) => return format!("handoff.release failed: {e}"),
    };
    log(&format!(
        "mcp handoff.release released={} was_suspended={} owner={}",
        released["released"], released["was_suspended"], released["owner"]
    ));
    let list = match client.call("session.list", json!({ "_capability_token": human })) {
        Ok(v) => v,
        Err(e) => return format!("session.list failed: {e}"),
    };
    let agent_state = list["sessions"]
        .as_array()
        .and_then(|a| a.iter().find(|s| s["session_id"] == "agent-a7-s1"))
        .cloned()
        .unwrap_or(Value::Null);
    let restored = agent_state["owner"] == "human" && agent_state["handoff_suspended"].is_null();
    log(&format!(
        "mcp session.list agent-a7-s1 owner={} handoff_suspended={} restored={}",
        agent_state["owner"], agent_state["handoff_suspended"], restored
    ));
    let summary = format!(
        "title={} nodes={} redacted={} leaked={} released={} was_suspended={} restored={}",
        nav["title"],
        nodes.len(),
        redacted,
        leaked,
        released["released"],
        released["was_suspended"],
        restored
    );
    let _ = events.send(ShellEvent::ReleaseDone {
        summary: summary.clone(),
    });
    summary
}

// ---------------------------------------------------------------------------
// 每窗格独立 WebView 视图 + JS 辅助
// ---------------------------------------------------------------------------

struct PaneView {
    pane: PaneId,
    context: Rc<GpuPaneContext>,
    delegate: Rc<LaunchDelegate>,
    webview: WebView,
    zoom: f32,
}

const DOWNLOAD_SENTINEL: &str = "\u{1}SLDL:";

const DOWNLOAD_HOOK_JS: &str = r#"
(() => {
  if (window.__shellLaunchDownloadHook) return;
  window.__shellLaunchDownloadHook = true;
  const SENT = '\u0001SLDL:';
  const enc = (u8) => {
    let s = '';
    for (let i = 0; i < u8.length; i += 0x8000) {
      s += String.fromCharCode.apply(null, u8.subarray(i, i + 0x8000));
    }
    return btoa(s);
  };
  const send = (obj) => { try { window.alert(SENT + JSON.stringify(obj)); } catch (e) {} };
  const run = async (url, name) => {
    try {
      const r = await fetch(url, { credentials: 'include' });
      if (!r.ok) throw new Error('http ' + r.status);
      const buf = new Uint8Array(await r.arrayBuffer());
      if (buf.length > 16 * 1024 * 1024) throw new Error('too large: ' + buf.length);
      send({ name: name || '', mime: r.headers.get('content-type') || '', url: url, b64: enc(buf) });
    } catch (e) {
      send({ name: name || '', url: url, error: String(e && e.message ? e.message : e) });
    }
  };
  document.addEventListener('click', (ev) => {
    const t = ev.target;
    const a = t && t.closest ? t.closest('a[download],area[download]') : null;
    if (!a) return;
    ev.preventDefault();
    const raw = a.getAttribute('href') || '';
    if (!raw) return;
    let abs;
    try { abs = new URL(raw, document.baseURI || location.href).href; } catch (e) { return; }
    run(abs, a.getAttribute('download') || '');
  }, true);
})();
"#;

fn base64_decode(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for &b in input.as_bytes() {
        if b == b'=' || b == b'\n' || b == b'\r' {
            continue;
        }
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Some(out)
}

fn http_get(raw: &str) -> Option<(Vec<u8>, String)> {
    let url = Url::parse(raw).ok()?;
    if url.scheme() != "http" {
        return None;
    }
    let host = url.host_str()?;
    let port = url.port().unwrap_or(80);
    let mut stream = std::net::TcpStream::connect((host, port)).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(4000)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(4000)));
    let mut path = url.path().to_string();
    if path.is_empty() {
        path.push('/');
    }
    if let Some(q) = url.query() {
        path.push('?');
        path.push_str(q);
    }
    let req = format!(
        "GET {path} HTTP/1.0\r\nHost: {host}\r\nUser-Agent: shell-launch\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).ok()?;
    let mut resp = Vec::new();
    stream.read_to_end(&mut resp).ok()?;
    let split = resp.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&resp[..split]).to_string();
    let status = head.lines().next()?.split_whitespace().nth(1)?;
    if status != "200" {
        return None;
    }
    let mime = head
        .lines()
        .find_map(|l| {
            let low = l.to_lowercase();
            low.strip_prefix("content-type:")
                .map(|v| v.trim().to_string())
        })
        .unwrap_or_default();
    Some((resp[split + 4..].to_vec(), mime))
}

fn sanitize_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').trim().to_string();
    if trimmed.is_empty() {
        return String::new();
    }
    trimmed.chars().take(120).collect()
}

fn download_file_name(name: &str, url: &str) -> String {
    let from_attr = sanitize_file_name(name);
    if !from_attr.is_empty() {
        return from_attr;
    }
    let from_url = Url::parse(url)
        .ok()
        .and_then(|u| {
            u.path_segments()
                .and_then(|mut segs| segs.next_back().map(|s| s.to_string()))
        })
        .map(|s| sanitize_file_name(&s))
        .unwrap_or_default();
    if from_url.is_empty() {
        "download.bin".to_string()
    } else {
        from_url
    }
}

#[derive(Clone, Debug, Default)]
struct DownloadRequest {
    name: String,
    mime: String,
    url: String,
    b64: String,
    error: String,
}

impl DownloadRequest {
    fn parse(message: &str) -> Option<Self> {
        let payload = message.strip_prefix(DOWNLOAD_SENTINEL)?;
        let value = serde_json::from_str::<Value>(payload).ok()?;
        let field = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        Some(Self {
            name: field("name"),
            mime: field("mime"),
            url: field("url"),
            b64: field("b64"),
            error: field("error"),
        })
    }
}

const SAVE_PAGE_JS: &str = r#"
(() => {
  const root = document.documentElement;
  if (!root) return '';
  const clone = root.cloneNode(true);
  const base = document.baseURI || location.href;
  const abs = (v) => { try { return new URL(v, base).href; } catch (e) { return v; } };
  const skip = /^(data:|blob:|javascript:|about:|mailto:|tel:|#)/i;
  const fix = (el, attr) => {
    const v = el.getAttribute(attr);
    if (v && !skip.test(v.trim())) el.setAttribute(attr, abs(v.trim()));
  };
  const pairs = [['a','href'],['area','href'],['link','href'],['img','src'],['script','src'],['iframe','src'],['frame','src'],['embed','src'],['source','src'],['track','src'],['video','src'],['audio','src'],['video','poster'],['form','action'],['input','formaction'],['button','formaction'],['object','data'],['use','href']];
  for (const [tag, attr] of pairs) {
    for (const el of clone.querySelectorAll(tag + '[' + attr + ']')) fix(el, attr);
  }
  for (const el of clone.querySelectorAll('[srcset]')) {
    const parts = (el.getAttribute('srcset') || '').split(',').map((part) => {
      const t = part.trim();
      if (!t) return t;
      const sp = t.search(/\s/);
      if (sp < 0) return abs(t);
      return abs(t.slice(0, sp)) + t.slice(sp);
    });
    el.setAttribute('srcset', parts.join(', '));
  }
  return '<!DOCTYPE html>\n' + clone.outerHTML;
})()
"#;

fn eval_js(
    webview: &WebView,
    servo: &servo::Servo,
    script: &str,
    timeout_ms: u64,
) -> Option<String> {
    let slot: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let slot2 = slot.clone();
    webview.evaluate_javascript(script, move |r| {
        let s = match r {
            Ok(servo::JSValue::String(s)) => s,
            Ok(other) => format!("{other:?}"),
            Err(e) => format!("err:{e:?}"),
        };
        *slot2.borrow_mut() = Some(s);
    });
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(timeout_ms) && slot.borrow().is_none() {
        servo.spin_event_loop();
        std::thread::sleep(Duration::from_millis(2));
    }
    let out = slot.borrow().clone();
    out
}

// ---------------------------------------------------------------------------
// 屏幕文字与窗口上屏（winit 窗口 widget surface + CPU 合成缓冲上传）
// ---------------------------------------------------------------------------

struct UiFonts {
    fonts: Vec<FontArc>,
}

impl UiFonts {
    fn load() -> Self {
        let mut paths: Vec<String> = Vec::new();
        if let Ok(p) = std::env::var("SHELL_LAUNCH_FONT") {
            if !p.is_empty() {
                paths.push(p);
            }
        }
        #[cfg(target_os = "windows")]
        {
            for p in [
                "C:/Windows/Fonts/consola.ttf",
                "C:/Windows/Fonts/segoeui.ttf",
                "C:/Windows/Fonts/arial.ttf",
                "C:/Windows/Fonts/msyh.ttc",
                "C:/Windows/Fonts/simsun.ttc",
            ] {
                paths.push(p.to_string());
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            for p in [
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
                "/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf",
                "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
            ] {
                paths.push(p.to_string());
            }
        }
        let mut fonts = Vec::new();
        for path in paths {
            let Ok(data) = std::fs::read(&path) else {
                continue;
            };
            let parsed = if path.to_ascii_lowercase().ends_with(".ttc") {
                FontVec::try_from_vec_and_index(data, 0)
                    .ok()
                    .map(FontArc::new)
            } else {
                FontArc::try_from_vec(data).ok()
            };
            if let Some(f) = parsed {
                fonts.push(f);
            }
        }
        Self { fonts }
    }

    fn pick(&self, ch: char) -> Option<&FontArc> {
        self.fonts.iter().find(|f| f.glyph_id(ch).0 != 0)
    }

    fn draw_text(
        &self,
        buf: &mut [u8],
        buf_w: usize,
        buf_h: usize,
        x: f32,
        y: f32,
        text: &str,
        size: f32,
        color: (u8, u8, u8, u8),
    ) -> f32 {
        let mut caret = x;
        let alpha_scale = color.3 as f32 / 255.0;
        for ch in text.chars() {
            let Some(font) = self.pick(ch) else {
                caret += size * 0.5;
                continue;
            };
            let scaled = font.as_scaled(PxScale::from(size));
            let gid = font.glyph_id(ch);
            let glyph = gid.with_scale_and_position(
                PxScale::from(size),
                ab_glyph::point(caret, y + scaled.ascent()),
            );
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                let gx0 = bounds.min.x as i32;
                let gy0 = bounds.min.y as i32;
                outlined.draw(|gx, gy, c| {
                    let px = gx0 + gx as i32;
                    let py = gy0 + gy as i32;
                    if px < 0 || py < 0 || px >= buf_w as i32 || py >= buf_h as i32 {
                        return;
                    }
                    let idx = (py as usize * buf_w + px as usize) * 4;
                    let a = (c * alpha_scale).clamp(0.0, 1.0);
                    blend_over(buf, idx, color.0, color.1, color.2, a);
                });
            }
            caret += scaled.h_advance(gid);
        }
        caret
    }
}

fn blend_over(buf: &mut [u8], idx: usize, r: u8, g: u8, b: u8, a: f32) {
    if a <= 0.0 {
        return;
    }
    let sa = a.clamp(0.0, 1.0);
    let da = buf[idx + 3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.0 {
        return;
    }
    let src = [r as f32, g as f32, b as f32];
    for k in 0..3 {
        let d = buf[idx + k] as f32;
        let out = (src[k] * sa + d * da * (1.0 - sa)) / out_a;
        buf[idx + k] = out.round().clamp(0.0, 255.0) as u8;
    }
    buf[idx + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

fn fill_rect(
    buf: &mut [u8],
    buf_w: usize,
    buf_h: usize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    color: (u8, u8, u8, u8),
) {
    let x0 = x.max(0);
    let y0 = y.max(0);
    let x1 = (x + w).min(buf_w as i32);
    let y1 = (y + h).min(buf_h as i32);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let a = color.3 as f32 / 255.0;
    for py in y0..y1 {
        for px in x0..x1 {
            let idx = (py as usize * buf_w + px as usize) * 4;
            blend_over(buf, idx, color.0, color.1, color.2, a);
        }
    }
}

#[cfg(target_os = "linux")]
type WinConnection = surfman::x11::connection::Connection;
#[cfg(target_os = "linux")]
type WinDevice = surfman::x11::device::Device;
#[cfg(target_os = "linux")]
type WinContext = surfman::x11::context::Context;
#[cfg(not(target_os = "linux"))]
type WinConnection = surfman::Connection;
#[cfg(not(target_os = "linux"))]
type WinDevice = surfman::Device;
#[cfg(not(target_os = "linux"))]
type WinContext = surfman::Context;

struct WindowPresenter {
    device: WinDevice,
    context: WinContext,
    gl: Rc<dyn gl::Gl>,
    texture: gl::GLuint,
    fbo: gl::GLuint,
    canvas_w: i32,
    canvas_h: i32,
    win_w: i32,
    win_h: i32,
    flip: Vec<u8>,
    present_frames: u32,
}

impl WindowPresenter {
    fn new(window: &Window, canvas_w: u32, canvas_h: u32) -> Result<Self, String> {
        let connection = s(WinConnection::new())?;
        let adapter = s(connection.create_low_power_adapter())?;
        let device = s(connection.create_device(&adapter))?;
        let gl_api = connection.gl_api();
        let version = match gl_api {
            GLApi::GLES => GLVersion { major: 3, minor: 0 },
            GLApi::GL => GLVersion { major: 3, minor: 2 },
        };
        let descriptor = s(device.create_context_descriptor(&ContextAttributes {
            flags: ContextAttributeFlags::ALPHA,
            version,
        }))?;
        let mut context = s(device.create_context(&descriptor, None))?;
        let size = window.inner_size();
        let (win_w, win_h) = (size.width.max(1) as i32, size.height.max(1) as i32);
        let handle = window
            .window_handle()
            .map_err(|e| format!("window_handle: {e:?}"))?;
        let native_widget = s(connection.create_native_widget_from_window_handle(
            handle,
            euclid::default::Size2D::new(win_w, win_h),
        ))?;
        let surface = s(device.create_surface(
            &context,
            SurfaceAccess::GPUOnly,
            SurfaceType::Widget { native_widget },
        ))?;
        s(device
            .bind_surface_to_context(&mut context, surface)
            .map_err(|(e, _)| e))?;
        s(device.make_context_current(&context))?;
        let gl: Rc<dyn gl::Gl> = match gl_api {
            GLApi::GL => unsafe {
                gl::GlFns::load_with(|name| device.get_proc_address(&context, name))
            },
            GLApi::GLES => unsafe {
                gl::GlesFns::load_with(|name| device.get_proc_address(&context, name))
            },
        };
        let texture = gl.gen_textures(1)[0];
        gl.bind_texture(gl::TEXTURE_2D, texture);
        gl.tex_image_2d(
            gl::TEXTURE_2D,
            0,
            gl::RGBA8 as i32,
            canvas_w as i32,
            canvas_h as i32,
            0,
            gl::RGBA,
            gl::UNSIGNED_BYTE,
            None,
        );
        gl.tex_parameter_i(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::LINEAR as i32);
        gl.tex_parameter_i(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::LINEAR as i32);
        gl.tex_parameter_i(gl::TEXTURE_2D, gl::TEXTURE_WRAP_S, gl::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i(gl::TEXTURE_2D, gl::TEXTURE_WRAP_T, gl::CLAMP_TO_EDGE as i32);
        let fbo = gl.gen_framebuffers(1)[0];
        gl.bind_framebuffer(gl::FRAMEBUFFER, fbo);
        gl.framebuffer_texture_2d(
            gl::FRAMEBUFFER,
            gl::COLOR_ATTACHMENT0,
            gl::TEXTURE_2D,
            texture,
            0,
        );
        let status = gl.check_frame_buffer_status(gl::FRAMEBUFFER);
        gl.bind_framebuffer(gl::FRAMEBUFFER, 0);
        if status != gl::FRAMEBUFFER_COMPLETE {
            return Err(format!("presenter fbo incomplete: {status:#x}"));
        }
        Ok(Self {
            device,
            context,
            gl,
            texture,
            fbo,
            canvas_w: canvas_w as i32,
            canvas_h: canvas_h as i32,
            win_w,
            win_h,
            flip: vec![0u8; (canvas_w * canvas_h * 4) as usize],
            present_frames: 0,
        })
    }

    fn size(&self) -> (i32, i32) {
        (self.win_w, self.win_h)
    }

    /// 把 RGBA（顶行在前）画布上传到纹理，经 FBO blit 铺满窗口 widget surface，再 swap 上屏。
    /// 返回上屏帧的 (red, blue, bright, total) 像素统计（从窗口默认帧缓冲回读，证明实际画到窗口上的内容）。
    fn present(&mut self, buf: &[u8]) -> (usize, usize, usize, usize) {
        let cw = self.canvas_w as usize;
        let ch = self.canvas_h as usize;
        if buf.len() != cw * ch * 4 {
            return (0, 0, 0, 0);
        }
        for y in 0..ch {
            let src = y * cw * 4;
            let dst = (ch - 1 - y) * cw * 4;
            self.flip[dst..dst + cw * 4].copy_from_slice(&buf[src..src + cw * 4]);
        }
        let _ = self.device.make_context_current(&self.context);
        let gl = &self.gl;
        gl.bind_texture(gl::TEXTURE_2D, self.texture);
        gl.tex_sub_image_2d(
            gl::TEXTURE_2D,
            0,
            0,
            0,
            self.canvas_w,
            self.canvas_h,
            gl::RGBA,
            gl::UNSIGNED_BYTE,
            &self.flip,
        );
        gl.bind_framebuffer(gl::READ_FRAMEBUFFER, self.fbo);
        gl.bind_framebuffer(gl::DRAW_FRAMEBUFFER, 0);
        gl.blit_framebuffer(
            0,
            0,
            self.canvas_w,
            self.canvas_h,
            0,
            0,
            self.win_w,
            self.win_h,
            gl::COLOR_BUFFER_BIT,
            gl::LINEAR,
        );
        gl.bind_framebuffer(gl::FRAMEBUFFER, 0);
        gl.flush();
        let raw = gl.read_pixels(0, 0, self.win_w, self.win_h, gl::RGBA, gl::UNSIGNED_BYTE);
        let mut red = 0usize;
        let mut blue = 0usize;
        let mut bright = 0usize;
        for px in raw.chunks_exact(4) {
            let (r, g, b) = (px[0], px[1], px[2]);
            if r > 180 && g < 80 && b < 80 {
                red += 1;
            } else if b > 180 && r < 80 && g < 80 {
                blue += 1;
            }
            if r > 170 && g > 170 && b > 170 {
                bright += 1;
            }
        }
        let _ = self.device.present_bound_surface(&mut self.context);
        self.present_frames += 1;
        (red, blue, bright, raw.len() / 4)
    }
}

impl Drop for WindowPresenter {
    fn drop(&mut self) {
        let _ = self.device.make_context_current(&self.context);
        if let Ok(Some(mut surface)) = self.device.unbind_surface_from_context(&mut self.context) {
            let _ = self.device.destroy_surface(&mut self.context, &mut surface);
        }
        let _ = self.device.destroy_context(&mut self.context);
    }
}

// ---------------------------------------------------------------------------
// GPU 合成：共享 GL 上下文（窗口 widget surface）+ 每窗格 FBO 纹理 + blit 合成
// ---------------------------------------------------------------------------

fn create_color_target(
    gl: &Rc<dyn gl::Gl>,
    w: i32,
    h: i32,
) -> Result<(gl::GLuint, gl::GLuint), String> {
    let w = w.max(1);
    let h = h.max(1);
    let texture = gl.gen_textures(1)[0];
    gl.bind_texture(gl::TEXTURE_2D, texture);
    gl.tex_image_2d(
        gl::TEXTURE_2D,
        0,
        gl::RGBA8 as i32,
        w,
        h,
        0,
        gl::RGBA,
        gl::UNSIGNED_BYTE,
        None,
    );
    gl.tex_parameter_i(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::LINEAR as i32);
    gl.tex_parameter_i(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::LINEAR as i32);
    gl.tex_parameter_i(gl::TEXTURE_2D, gl::TEXTURE_WRAP_S, gl::CLAMP_TO_EDGE as i32);
    gl.tex_parameter_i(gl::TEXTURE_2D, gl::TEXTURE_WRAP_T, gl::CLAMP_TO_EDGE as i32);
    let fbo = gl.gen_framebuffers(1)[0];
    gl.bind_framebuffer(gl::FRAMEBUFFER, fbo);
    gl.framebuffer_texture_2d(
        gl::FRAMEBUFFER,
        gl::COLOR_ATTACHMENT0,
        gl::TEXTURE_2D,
        texture,
        0,
    );
    let status = gl.check_frame_buffer_status(gl::FRAMEBUFFER);
    gl.bind_framebuffer(gl::FRAMEBUFFER, 0);
    if status != gl::FRAMEBUFFER_COMPLETE {
        gl.delete_framebuffers(&[fbo]);
        gl.delete_textures(&[texture]);
        return Err(format!("fbo incomplete: {status:#x}"));
    }
    Ok((texture, fbo))
}

struct SharedGl {
    device: WinDevice,
    context: RefCell<WinContext>,
    gl: Rc<dyn gl::Gl>,
    glow_gl: Arc<glow::Context>,
    gl_api: GLApi,
}

impl SharedGl {
    fn new(window: &Window) -> Result<Rc<Self>, String> {
        let connection = s(WinConnection::new())?;
        let adapter = s(connection.create_low_power_adapter())?;
        let device = s(connection.create_device(&adapter))?;
        let gl_api = connection.gl_api();
        let version = match gl_api {
            GLApi::GLES => GLVersion { major: 3, minor: 0 },
            GLApi::GL => GLVersion { major: 3, minor: 2 },
        };
        let descriptor = s(device.create_context_descriptor(&ContextAttributes {
            flags: ContextAttributeFlags::ALPHA,
            version,
        }))?;
        let mut context = s(device.create_context(&descriptor, None))?;
        let size = window.inner_size();
        let (win_w, win_h) = (size.width.max(1) as i32, size.height.max(1) as i32);
        let handle = window
            .window_handle()
            .map_err(|e| format!("window_handle: {e:?}"))?;
        let native_widget = s(connection.create_native_widget_from_window_handle(
            handle,
            euclid::default::Size2D::new(win_w, win_h),
        ))?;
        let surface = s(device.create_surface(
            &context,
            SurfaceAccess::GPUOnly,
            SurfaceType::Widget { native_widget },
        ))?;
        s(device
            .bind_surface_to_context(&mut context, surface)
            .map_err(|(e, _)| e))?;
        s(device.make_context_current(&context))?;
        let gl: Rc<dyn gl::Gl> = match gl_api {
            GLApi::GL => unsafe {
                gl::GlFns::load_with(|name| device.get_proc_address(&context, name))
            },
            GLApi::GLES => unsafe {
                gl::GlesFns::load_with(|name| device.get_proc_address(&context, name))
            },
        };
        let glow_gl = unsafe {
            glow::Context::from_loader_function(|name| device.get_proc_address(&context, name))
        };
        Ok(Rc::new(Self {
            device,
            context: RefCell::new(context),
            gl,
            glow_gl: Arc::new(glow_gl),
            gl_api,
        }))
    }

    fn make_current(&self) -> Result<(), surfman::Error> {
        let context = self.context.borrow();
        self.device.make_context_current(&context)
    }

    fn resize_surface(&self, w: i32, h: i32) -> Result<(), surfman::Error> {
        let mut context = self.context.borrow_mut();
        self.device
            .resize_bound_surface(&mut context, euclid::default::Size2D::new(w, h))
    }

    fn present_surface(&self) {
        let mut context = self.context.borrow_mut();
        let _ = self.device.present_bound_surface(&mut context);
    }
}

impl Drop for SharedGl {
    fn drop(&mut self) {
        let mut context = self.context.borrow_mut();
        if let Ok(Some(mut surface)) = self.device.unbind_surface_from_context(&mut context) {
            let _ = self.device.destroy_surface(&mut context, &mut surface);
        }
        let _ = self.device.destroy_context(&mut context);
    }
}

struct GpuPaneContext {
    shared: Rc<SharedGl>,
    texture: Cell<gl::GLuint>,
    fbo: Cell<gl::GLuint>,
    size: Cell<PhysicalSize<u32>>,
}

impl GpuPaneContext {
    fn new(shared: Rc<SharedGl>, width: u32, height: u32) -> Result<Rc<Self>, String> {
        let _ = shared.make_current();
        let (texture, fbo) = create_color_target(&shared.gl, width as i32, height as i32)?;
        Ok(Rc::new(Self {
            shared,
            texture: Cell::new(texture),
            fbo: Cell::new(fbo),
            size: Cell::new(PhysicalSize::new(width.max(1), height.max(1))),
        }))
    }

    fn recreate(&self, w: u32, h: u32) {
        let w = w.max(1);
        let h = h.max(1);
        let _ = self.shared.make_current();
        let gl = &self.shared.gl;
        gl.delete_framebuffers(&[self.fbo.get()]);
        gl.delete_textures(&[self.texture.get()]);
        match create_color_target(gl, w as i32, h as i32) {
            Ok((texture, fbo)) => {
                self.texture.set(texture);
                self.fbo.set(fbo);
                self.size.set(PhysicalSize::new(w, h));
            }
            Err(e) => eprintln!("[shell-launch] pane fbo recreate({w}x{h}) failed: {e}"),
        }
    }
}

impl Drop for GpuPaneContext {
    fn drop(&mut self) {
        let _ = self.shared.make_current();
        let gl = &self.shared.gl;
        gl.delete_framebuffers(&[self.fbo.get()]);
        gl.delete_textures(&[self.texture.get()]);
    }
}

impl RenderingContext for GpuPaneContext {
    fn prepare_for_rendering(&self) {
        let _ = self.shared.make_current();
        let gl = &self.shared.gl;
        let size = self.size.get();
        gl.bind_framebuffer(gl::FRAMEBUFFER, self.fbo.get());
        gl.viewport(0, 0, size.width as i32, size.height as i32);
    }

    fn read_to_image(&self, source_rectangle: DeviceIntRect) -> Option<servo::RgbaImage> {
        let _ = self.shared.make_current();
        let gl = &self.shared.gl;
        gl.bind_framebuffer(gl::FRAMEBUFFER, self.fbo.get());
        gl.bind_vertex_array(0);
        let w = source_rectangle.width().max(0) as usize;
        let h = source_rectangle.height().max(0) as usize;
        if w == 0 || h == 0 {
            return None;
        }
        let mut pixels = gl.read_pixels(
            source_rectangle.min.x,
            source_rectangle.min.y,
            w as i32,
            h as i32,
            gl::RGBA,
            gl::UNSIGNED_BYTE,
        );
        if pixels.len() < w * h * 4 {
            return None;
        }
        let stride = w * 4;
        for y in 0..h / 2 {
            let (top, bottom) = pixels.split_at_mut((h - y - 1) * stride);
            top[y * stride..(y + 1) * stride].swap_with_slice(&mut bottom[..stride]);
        }
        servo::RgbaImage::from_raw(w as u32, h as u32, pixels)
    }

    fn size(&self) -> PhysicalSize<u32> {
        self.size.get()
    }

    fn resize(&self, size: PhysicalSize<u32>) {
        if self.size.get() == size {
            return;
        }
        self.recreate(size.width, size.height);
    }

    fn present(&self) {}

    fn make_current(&self) -> Result<(), surfman::Error> {
        self.shared.make_current()
    }

    fn gleam_gl_api(&self) -> Rc<dyn gl::Gl> {
        self.shared.gl.clone()
    }

    fn glow_gl_api(&self) -> Arc<glow::Context> {
        self.shared.glow_gl.clone()
    }

    fn connection(&self) -> Option<Connection> {
        None
    }

    fn adapter(&self) -> Option<surfman::Adapter> {
        None
    }
}

struct GpuPresenter {
    shared: Rc<SharedGl>,
    ui_tex: gl::GLuint,
    ui_program: gl::GLuint,
    ui_vao: gl::GLuint,
    ui_vbo: gl::GLuint,
    canvas_w: i32,
    canvas_h: i32,
    win_w: i32,
    win_h: i32,
    flip: Vec<u8>,
    present_frames: u32,
}

fn compile_shader(gl: &Rc<dyn gl::Gl>, ty: gl::GLenum, src: &str) -> Result<gl::GLuint, String> {
    let shader = gl.create_shader(ty);
    gl.shader_source(shader, &[src.as_bytes()]);
    gl.compile_shader(shader);
    let mut ok = [0i32];
    unsafe {
        gl.get_shader_iv(shader, gl::COMPILE_STATUS, &mut ok);
    }
    if ok[0] == 0 {
        let info = gl.get_shader_info_log(shader);
        gl.delete_shader(shader);
        return Err(format!("shader compile failed: {info}"));
    }
    Ok(shader)
}

impl GpuPresenter {
    fn new(window: &Window, canvas_w: u32, canvas_h: u32) -> Result<Self, String> {
        let shared = SharedGl::new(window)?;
        let gl = shared.gl.clone();
        let _ = shared.make_current();
        let (ui_tex, ui_fbo) = create_color_target(&gl, canvas_w as i32, canvas_h as i32)?;
        gl.delete_framebuffers(&[ui_fbo]);
        let (vs_src, fs_src) = if shared.gl_api == GLApi::GLES {
            (
                "#version 300 es\nin vec2 a_pos; in vec2 a_uv; out vec2 v_uv;\nvoid main(){ v_uv = a_uv; gl_Position = vec4(a_pos, 0.0, 1.0); }\n",
                "#version 300 es\nprecision mediump float;\nin vec2 v_uv; out vec4 o_color; uniform sampler2D u_tex;\nvoid main(){ o_color = texture(u_tex, v_uv); }\n",
            )
        } else {
            (
                "#version 150\nin vec2 a_pos; in vec2 a_uv; out vec2 v_uv;\nvoid main(){ v_uv = a_uv; gl_Position = vec4(a_pos, 0.0, 1.0); }\n",
                "#version 150\nin vec2 v_uv; out vec4 o_color; uniform sampler2D u_tex;\nvoid main(){ o_color = texture(u_tex, v_uv); }\n",
            )
        };
        let vs = compile_shader(&gl, gl::VERTEX_SHADER, vs_src)?;
        let fs = compile_shader(&gl, gl::FRAGMENT_SHADER, fs_src)?;
        let program = gl.create_program();
        gl.attach_shader(program, vs);
        gl.attach_shader(program, fs);
        gl.bind_attrib_location(program, 0, "a_pos");
        gl.bind_attrib_location(program, 1, "a_uv");
        gl.link_program(program);
        let mut linked = [0i32];
        unsafe {
            gl.get_program_iv(program, gl::LINK_STATUS, &mut linked);
        }
        gl.delete_shader(vs);
        gl.delete_shader(fs);
        if linked[0] == 0 {
            let info = gl.get_program_info_log(program);
            gl.delete_program(program);
            return Err(format!("program link failed: {info}"));
        }
        let vao = gl.gen_vertex_arrays(1)[0];
        let vbo = gl.gen_buffers(1)[0];
        let verts: [f32; 16] = [
            -1.0, -1.0, 0.0, 0.0, 1.0, -1.0, 1.0, 0.0, -1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0,
        ];
        gl.bind_vertex_array(vao);
        gl.bind_buffer(gl::ARRAY_BUFFER, vbo);
        gl::buffer_data(&*gl, gl::ARRAY_BUFFER, &verts, gl::STATIC_DRAW);
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer(0, 2, gl::FLOAT, false, 16, 0);
        gl.enable_vertex_attrib_array(1);
        gl.vertex_attrib_pointer(1, 2, gl::FLOAT, false, 16, 8);
        gl.bind_vertex_array(0);
        gl.bind_buffer(gl::ARRAY_BUFFER, 0);
        let size = window.inner_size();
        let (win_w, win_h) = (size.width.max(1) as i32, size.height.max(1) as i32);
        Ok(Self {
            shared,
            ui_tex,
            ui_program: program,
            ui_vao: vao,
            ui_vbo: vbo,
            canvas_w: canvas_w as i32,
            canvas_h: canvas_h as i32,
            win_w,
            win_h,
            flip: vec![0u8; (canvas_w * canvas_h * 4) as usize],
            present_frames: 0,
        })
    }

    fn size(&self) -> (i32, i32) {
        (self.win_w, self.win_h)
    }

    fn canvas_size(&self) -> (i32, i32) {
        (self.canvas_w, self.canvas_h)
    }

    fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        let (w, h) = (width as i32, height as i32);
        if (w, h) == (self.win_w, self.win_h) && (w, h) == (self.canvas_w, self.canvas_h) {
            return;
        }
        if (w, h) != (self.win_w, self.win_h) {
            if let Err(e) = self.shared.resize_surface(w, h) {
                eprintln!("[shell-launch] presenter resize({w}x{h}) failed: {e:?}");
                return;
            }
            self.win_w = w;
            self.win_h = h;
        }
        if (w, h) != (self.canvas_w, self.canvas_h) {
            let gl = self.shared.gl.clone();
            let _ = self.shared.make_current();
            gl.delete_textures(&[self.ui_tex]);
            match create_color_target(&gl, w, h) {
                Ok((tex, fbo)) => {
                    gl.delete_framebuffers(&[fbo]);
                    self.ui_tex = tex;
                }
                Err(e) => eprintln!("[shell-launch] presenter ui texture failed: {e}"),
            }
            self.canvas_w = w;
            self.canvas_h = h;
            self.flip = vec![0u8; (w as usize) * (h as usize) * 4];
        }
        log(&format!(
            "presenter resized physical={w}x{h} canvas={}x{}",
            self.canvas_w, self.canvas_h
        ));
    }

    /// GPU 合成：把各窗格 FBO 纹理 blit 到窗口 widget surface，再叠加透明 UI 覆盖层纹理，
    /// 回读窗口帧缓冲统计像素（证明实际画到窗口上的内容）并 swap 上屏。
    fn present(
        &mut self,
        panes: &[(Rect, gl::GLuint, i32, i32)],
        ui_buf: &[u8],
    ) -> (usize, usize, usize, usize, usize) {
        let gl = self.shared.gl.clone();
        let _ = self.shared.make_current();
        gl.disable(gl::SCISSOR_TEST);
        gl.disable(gl::BLEND);
        gl.bind_framebuffer(gl::FRAMEBUFFER, 0);
        gl.viewport(0, 0, self.win_w, self.win_h);
        gl.clear_color(0.0, 0.0, 0.0, 1.0);
        gl.clear(gl::COLOR_BUFFER_BIT);
        let cw = self.canvas_w.max(1) as f64;
        let ch = self.canvas_h.max(1) as f64;
        for (rect, fbo, pw, ph) in panes {
            if *fbo == 0 || *pw <= 0 || *ph <= 0 {
                continue;
            }
            let dx0 = (rect.x / cw * self.win_w as f64).round() as i32;
            let dx1 = ((rect.x + rect.w) / cw * self.win_w as f64).round() as i32;
            let top0 = (rect.y / ch * self.win_h as f64).round() as i32;
            let top1 = ((rect.y + rect.h) / ch * self.win_h as f64).round() as i32;
            let dy0 = self.win_h - top1;
            let dy1 = self.win_h - top0;
            gl.bind_framebuffer(gl::READ_FRAMEBUFFER, *fbo);
            gl.bind_framebuffer(gl::DRAW_FRAMEBUFFER, 0);
            gl.blit_framebuffer(
                0,
                0,
                *pw,
                *ph,
                dx0,
                dy0,
                dx1,
                dy1,
                gl::COLOR_BUFFER_BIT,
                gl::LINEAR,
            );
        }
        gl.bind_framebuffer(gl::FRAMEBUFFER, 0);
        let cw_u = self.canvas_w as usize;
        let ch_u = self.canvas_h as usize;
        if ui_buf.len() == cw_u * ch_u * 4 && self.flip.len() == ui_buf.len() {
            for y in 0..ch_u {
                let src = y * cw_u * 4;
                let dst = (ch_u - 1 - y) * cw_u * 4;
                self.flip[dst..dst + cw_u * 4].copy_from_slice(&ui_buf[src..src + cw_u * 4]);
            }
            gl.bind_texture(gl::TEXTURE_2D, self.ui_tex);
            gl.tex_sub_image_2d(
                gl::TEXTURE_2D,
                0,
                0,
                0,
                self.canvas_w,
                self.canvas_h,
                gl::RGBA,
                gl::UNSIGNED_BYTE,
                &self.flip,
            );
            gl.enable(gl::BLEND);
            gl.blend_func(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl.use_program(self.ui_program);
            gl.active_texture(gl::TEXTURE0);
            gl.bind_texture(gl::TEXTURE_2D, self.ui_tex);
            let loc = gl.get_uniform_location(self.ui_program, "u_tex");
            gl.uniform_1i(loc, 0);
            gl.bind_vertex_array(self.ui_vao);
            gl.draw_arrays(gl::TRIANGLE_STRIP, 0, 4);
            gl.bind_vertex_array(0);
            gl.use_program(0);
            gl.disable(gl::BLEND);
        }
        gl.flush();
        let raw = gl.read_pixels(0, 0, self.win_w, self.win_h, gl::RGBA, gl::UNSIGNED_BYTE);
        let mut red = 0usize;
        let mut blue = 0usize;
        let mut bright = 0usize;
        let mut non_blank = 0usize;
        for px in raw.chunks_exact(4) {
            let (r, g, b) = (px[0], px[1], px[2]);
            if r > 0 || g > 0 || b > 0 {
                non_blank += 1;
            }
            if r > 180 && g < 80 && b < 80 {
                red += 1;
            } else if b > 180 && r < 80 && g < 80 {
                blue += 1;
            }
            if r > 170 && g > 170 && b > 170 {
                bright += 1;
            }
        }
        self.shared.present_surface();
        self.present_frames += 1;
        (red, blue, bright, raw.len() / 4, non_blank)
    }
}

impl Drop for GpuPresenter {
    fn drop(&mut self) {
        let gl = self.shared.gl.clone();
        let _ = self.shared.make_current();
        gl.delete_textures(&[self.ui_tex]);
        gl.delete_buffers(&[self.ui_vbo]);
        gl.delete_vertex_arrays(&[self.ui_vao]);
        gl.delete_program(self.ui_program);
    }
}

fn draw_dock_canvas(
    buf: &mut [u8],
    w: usize,
    h: usize,
    fonts: &UiFonts,
    session: &str,
    reason: &str,
    auto_ms: u64,
) {
    for px in buf.chunks_exact_mut(4) {
        px.copy_from_slice(&[20, 22, 28, 255]);
    }
    fill_rect(buf, w, h, 0, 0, 10, h as i32, (255, 184, 41, 255));
    fill_rect(buf, w, h, 10, 0, w as i32 - 10, 4, (255, 184, 41, 255));
    fonts.draw_text(
        buf,
        w,
        h,
        20.0,
        14.0,
        "HANDOFF DOCK",
        16.0,
        (255, 210, 120, 255),
    );
    fonts.draw_text(
        buf,
        w,
        h,
        20.0,
        38.0,
        &format!("session: {session}"),
        13.0,
        (235, 235, 240, 255),
    );
    let mut short: String = reason.chars().take(46).collect();
    if reason.chars().count() > 46 {
        short.push_str("...");
    }
    fonts.draw_text(buf, w, h, 20.0, 58.0, &short, 11.0, (200, 200, 210, 255));
    fonts.draw_text(
        buf,
        w,
        h,
        20.0,
        86.0,
        &format!("[Enter] release   auto-release {auto_ms}ms"),
        12.0,
        (160, 200, 255, 255),
    );
}

fn flatten_select_options(options: &[SelectElementOptionOrOptgroup]) -> Vec<widgets::SelectOption> {
    let mut out = Vec::new();
    for item in options {
        match item {
            SelectElementOptionOrOptgroup::Option(opt) => out.push(widgets::SelectOption {
                label: opt.label.clone(),
                value: opt.id.to_string(),
                disabled: opt.is_disabled,
            }),
            SelectElementOptionOrOptgroup::Optgroup { options, .. } => {
                for opt in options {
                    out.push(widgets::SelectOption {
                        label: opt.label.clone(),
                        value: opt.id.to_string(),
                        disabled: opt.is_disabled,
                    });
                }
            }
        }
    }
    out
}

const COLOR_PALETTE: [(&str, (u8, u8, u8)); 16] = [
    ("#000000", (0, 0, 0)),
    ("#ffffff", (255, 255, 255)),
    ("#ff0000", (255, 0, 0)),
    ("#00ff00", (0, 255, 0)),
    ("#0000ff", (0, 0, 255)),
    ("#ffff00", (255, 255, 0)),
    ("#00ffff", (0, 255, 255)),
    ("#ff00ff", (255, 0, 255)),
    ("#808080", (128, 128, 128)),
    ("#c0c0c0", (192, 192, 192)),
    ("#800000", (128, 0, 0)),
    ("#008000", (0, 128, 0)),
    ("#000080", (0, 0, 128)),
    ("#808000", (128, 128, 0)),
    ("#008080", (0, 128, 128)),
    ("#800080", (128, 0, 128)),
];

fn hex_from_rgb(c: RgbColor) -> String {
    format!("#{:02x}{:02x}{:02x}", c.red, c.green, c.blue)
}

fn rgb_from_hex(raw: &str) -> Option<RgbColor> {
    let s = raw.trim().trim_start_matches('#');
    if s.len() != 6 || !s.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some(RgbColor {
        red: r,
        green: g,
        blue: b,
    })
}

fn palette_index(hex: &str) -> Option<usize> {
    COLOR_PALETTE
        .iter()
        .position(|(h, _)| h.eq_ignore_ascii_case(hex))
}

#[derive(Clone)]
struct HistoryEntry {
    url: String,
    title: String,
}

#[derive(Clone)]
struct Bookmark {
    url: String,
    title: String,
}

#[derive(Clone)]
struct TabState {
    title: String,
    urls: Vec<(PaneId, String)>,
    focused: PaneId,
}

struct SpoolWriter {
    dir: PathBuf,
    stream_id: String,
    epoch: u64,
    seq: u64,
    segment: Option<std::fs::File>,
}

impl SpoolWriter {
    fn open(dir: &str, stream: &str) -> Result<Self, String> {
        let stream_dir = PathBuf::from(dir).join(stream);
        std::fs::create_dir_all(&stream_dir)
            .map_err(|e| format!("create {}: {e}", stream_dir.display()))?;
        let mut max_epoch = 0u64;
        let mut max_seq = 0u64;
        if let Ok(entries) = std::fs::read_dir(&stream_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                    continue;
                }
                if let Ok(text) = std::fs::read_to_string(&path) {
                    for line in text.lines() {
                        if let Ok(v) = serde_json::from_str::<Value>(line) {
                            let epoch = v
                                .get("producer_epoch")
                                .and_then(|x| x.as_u64())
                                .unwrap_or(0);
                            let seq = v.get("event_seq").and_then(|x| x.as_u64()).unwrap_or(0);
                            max_epoch = max_epoch.max(epoch);
                            max_seq = max_seq.max(seq);
                        }
                    }
                }
            }
        }
        let epoch = if max_epoch == 0 && max_seq == 0 {
            1
        } else {
            max_epoch + 1
        };
        log(&format!(
            "graph spool ready dir={} stream={} epoch={} next_seq={}",
            stream_dir.display(),
            stream,
            epoch,
            max_seq + 1
        ));
        Ok(Self {
            dir: stream_dir,
            stream_id: stream.to_string(),
            epoch,
            seq: max_seq,
            segment: None,
        })
    }

    fn next_node_id(&self) -> String {
        format!("n-{:04}-{:06}", self.epoch, self.seq + 1)
    }

    fn write_visit(&mut self, body: Value) -> Result<(u64, u64), String> {
        if self.segment.is_none() {
            let first = self.seq + 1;
            let path = self.dir.join(format!("{first:010}.jsonl"));
            let file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .map_err(|e| format!("open {}: {e}", path.display()))?;
            self.segment = Some(file);
        }
        let canonical = canonical_json(&body);
        let crc = format!("{:08x}", crc32fast::hash(&canonical));
        self.seq += 1;
        let envelope = json!({
            "stream_id": self.stream_id,
            "producer_epoch": self.epoch,
            "event_seq": self.seq,
            "kind": "visit",
            "crc32": crc,
            "body": body,
        });
        let line = format!(
            "{}\n",
            serde_json::to_string(&envelope).map_err(|e| format!("envelope: {e}"))?
        );
        use std::io::Write as _;
        if let Some(file) = self.segment.as_mut() {
            file.write_all(line.as_bytes())
                .map_err(|e| format!("write: {e}"))?;
            file.flush().map_err(|e| format!("flush: {e}"))?;
        }
        Ok((self.epoch, self.seq))
    }
}

fn canonical_json(value: &Value) -> Vec<u8> {
    fn sort_value(v: &Value) -> Value {
        match v {
            Value::Object(map) => {
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort();
                let mut out = serde_json::Map::new();
                for k in keys {
                    out.insert(k.clone(), sort_value(&map[k]));
                }
                Value::Object(out)
            }
            Value::Array(arr) => Value::Array(arr.iter().map(sort_value).collect()),
            other => other.clone(),
        }
    }
    serde_json::to_vec(&sort_value(value)).expect("body is a JSON value")
}

fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[derive(Clone)]
struct PendingVisit {
    url: String,
    parent: Option<String>,
    edge_type: String,
}

#[derive(Clone)]
struct GraphHit {
    node_id: String,
    title: String,
    url: String,
    snippet: String,
}

fn filter_history(history: &[HistoryEntry], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    let mut out: Vec<usize> = history
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, e)| {
            q.is_empty() || e.url.to_lowercase().contains(&q) || e.title.to_lowercase().contains(&q)
        })
        .map(|(i, _)| i)
        .collect();
    out.truncate(8);
    out
}

fn filter_bookmarks(bookmarks: &[Bookmark], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    let mut out: Vec<usize> = bookmarks
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            q.is_empty() || e.url.to_lowercase().contains(&q) || e.title.to_lowercase().contains(&q)
        })
        .map(|(i, _)| i)
        .collect();
    out.truncate(8);
    out
}

#[derive(Clone, Debug, PartialEq)]
struct AddressSuggestion {
    url: String,
    title: String,
    source: &'static str,
}

fn address_suggestions(
    history: &[HistoryEntry],
    bookmarks: &[Bookmark],
    query: &str,
) -> Vec<AddressSuggestion> {
    let q = query.trim().to_lowercase();
    let mut out: Vec<AddressSuggestion> = Vec::new();
    if q.is_empty() {
        return out;
    }
    let mut seen: Vec<String> = Vec::new();
    if q.starts_with("about:") || q.starts_with("file:") || q.starts_with("data:") {
        let typed = query.trim();
        let normalized = normalize_url(typed)
            .map(|u| u.to_string())
            .unwrap_or_else(|| typed.to_string());
        seen.push(normalized.clone());
        out.push(AddressSuggestion {
            url: normalized,
            title: "直接打开".to_string(),
            source: "typed",
        });
    }
    let mut push = |url: &str, title: &str, source: &'static str| {
        if url.is_empty() || url == "about:blank" || seen.iter().any(|u| u == url) {
            return;
        }
        seen.push(url.to_string());
        out.push(AddressSuggestion {
            url: url.to_string(),
            title: title.to_string(),
            source,
        });
    };
    for b in bookmarks.iter().rev() {
        if b.url.to_lowercase().contains(&q) || b.title.to_lowercase().contains(&q) {
            push(&b.url, &b.title, "bookmark");
        }
    }
    for h in history.iter().rev() {
        if h.url.to_lowercase().contains(&q) || h.title.to_lowercase().contains(&q) {
            push(&h.url, &h.title, "history");
        }
    }
    out.truncate(8);
    out
}

fn ime_composition(prev: &str, next: &str) -> Option<(CompositionState, String)> {
    if next.is_empty() {
        if prev.is_empty() {
            None
        } else {
            Some((CompositionState::End, String::new()))
        }
    } else if prev.is_empty() {
        Some((CompositionState::Start, next.to_string()))
    } else {
        Some((CompositionState::Update, next.to_string()))
    }
}

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------

enum InputMode {
    Normal,
    Address(String),
    Find(String),
    Palette,
    History(String),
    Bookmarks(String),
    Graph(String),
}

#[derive(Clone)]
struct MenuEntry {
    label: String,
    action: ContextMenuAction,
    enabled: bool,
}

struct ContextMenuState {
    pane: PaneId,
    x: i32,
    y: i32,
    items: Vec<MenuEntry>,
    selected: usize,
    menu: Option<ContextMenu>,
}

struct SelectOverlay {
    pane: PaneId,
    control: SelectElement,
    popup: widgets::SelectPopup,
    multi: bool,
    multi_selected: Vec<usize>,
}

struct ColorOverlay {
    pane: PaneId,
    control: ServoColorPicker,
    picker: widgets::ColorPicker,
    typing: bool,
}

struct DialogOverlay {
    pane: PaneId,
    id: EmbedderControlId,
    control: ServoSimpleDialog,
    dialog: widgets::SimpleDialog,
}

struct FileOverlay {
    pane: PaneId,
    control: ServoFilePicker,
    picker: widgets::FilePicker,
    input: String,
    multiple: bool,
    directory: bool,
}

enum Overlay {
    Select(SelectOverlay),
    Color(ColorOverlay),
    Dialog(DialogOverlay),
    File(FileOverlay),
}

impl Overlay {
    fn control_id(&self) -> EmbedderControlId {
        match self {
            Overlay::Select(s) => s.control.id(),
            Overlay::Color(c) => c.control.id(),
            Overlay::Dialog(d) => d.id,
            Overlay::File(f) => f.control.id(),
        }
    }
    fn pane(&self) -> PaneId {
        match self {
            Overlay::Select(s) => s.pane,
            Overlay::Color(c) => c.pane,
            Overlay::Dialog(d) => d.pane,
            Overlay::File(f) => f.pane,
        }
    }
}

struct TooltipState {
    pane: PaneId,
    id: EmbedderControlId,
    tooltip: widgets::Tooltip,
}

struct App {
    cli: Cli,
    session: ShellSession,
    keymap: Keymap,
    window: Option<Window>,
    servo: Option<servo::Servo>,
    views: Vec<PaneView>,
    frames: u32,
    fences_ok: u32,
    gl_fences_ok: u32,
    started: Instant,
    exiting: bool,
    last_readback: Option<(usize, usize, usize)>,
    last_blue: usize,
    last_sig: Option<(usize, usize, bool, bool)>,
    readback_count: u32,
    exit_code: i32,
    restored: bool,
    current_url: String,
    modifiers: ModifiersState,
    mode: InputMode,
    pending_quit: bool,
    find_last: Option<(String, usize)>,
    mcp: Option<JoinHandle<String>>,
    mcp_summary: Option<String>,
    events_rx: Option<Receiver<ShellEvent>>,
    release_tx: Option<Sender<()>>,
    dock_window: Option<Window>,
    dock_session: Option<String>,
    dock_release_at: Option<Instant>,
    presenter: Option<GpuPresenter>,
    fonts: Rc<UiFonts>,
    find_rect: Option<(PaneId, Rect)>,
    find_ui: (usize, usize),
    last_page_title: String,
    hover_pane: Option<PaneId>,
    present_sig: Option<(i32, i32, bool, bool)>,
    present_frames: u32,
    cursor: Option<(f64, f64)>,
    canvas_w: u32,
    canvas_h: u32,
    ui_scale: f64,
    dock_presenter: Option<WindowPresenter>,
    dock_canvas: (usize, usize),
    dock_dirty: bool,
    dock_present_logged: bool,
    proxy: EventLoopProxy<ShellUserEvent>,
    ui_dirty: bool,
    last_status: String,
    clipboard: Rc<ShellClipboard>,
    ime_preedit: String,
    ime_area_last: Option<(i32, i32, i32, i32)>,
    ime_allowed: bool,
    context_menu: Option<ContextMenuState>,
    overlay: Option<Overlay>,
    tooltip: Option<TooltipState>,
    history: Vec<HistoryEntry>,
    bookmarks: Vec<Bookmark>,
    history_path: Option<String>,
    bookmarks_path: Option<String>,
    tabs_path: Option<String>,
    tabs: Vec<TabState>,
    closed_tabs: Vec<TabState>,
    tabs_restored: Vec<TabState>,
    tabs_restored_active: usize,
    active_tab: usize,
    bookmark_edit: Option<(usize, String)>,
    user_content_manager: Option<Rc<UserContentManager>>,
    panel_selected: usize,
    pending_nav: Option<(PaneId, String, Instant)>,
    graph_spool: Option<SpoolWriter>,
    pending_visit: Option<PendingVisit>,
    last_node_id: Option<String>,
    next_edge_type: Option<String>,
    graph_hits: Vec<GraphHit>,
    graph_selected: usize,
    graph_query_last: Option<String>,
}

impl App {
    fn new(cli: Cli, proxy: EventLoopProxy<ShellUserEvent>) -> Self {
        let mut session = ShellSession::new(Rect::new(0.0, 0.0, WIDTH as f64, HEIGHT as f64));
        let mut restored = false;
        if let Some(path) = &cli.workspace {
            if let Ok(json) = std::fs::read_to_string(path) {
                if session.load_workspace(&json) {
                    restored = true;
                    log(&format!(
                        "workspace restored path={} panes={} focused={} layout={}",
                        path,
                        session.panes.len(),
                        session.delegate.tiling().focused.0,
                        session.layout().len()
                    ));
                }
            }
        }
        for (id, title) in [
            ("cmd:address", "Address Bar"),
            ("cmd:back", "Back"),
            ("cmd:forward", "Forward"),
            ("cmd:find", "Find in Page"),
            ("cmd:split-h", "Split Horizontal"),
            ("cmd:split-v", "Split Vertical"),
            ("cmd:close", "Close Pane"),
            ("cmd:reload", "Reload Page"),
            ("cmd:history", "History"),
            ("cmd:bookmarks", "Bookmarks"),
            ("cmd:new-tab", "New Tab"),
            ("cmd:next-tab", "Next Tab"),
            ("cmd:bookmark-add", "Bookmark This Page"),
            ("cmd:zoom-in", "Zoom In"),
            ("cmd:zoom-out", "Zoom Out"),
            ("cmd:zoom-reset", "Zoom Reset"),
            ("cmd:save-page", "Save Page"),
            ("cmd:graph-search", "Graph Search"),
            ("cmd:graph-ingest", "Graph Ingest"),
            ("cmd:save", "Save Workspace"),
            ("cmd:quit", "Quit"),
        ] {
            session.palette.add(id, title, "", PaletteState::Active);
        }
        let (mcp, events_rx, release_tx) = match (&cli.mcp, &cli.bridge) {
            (Some(mcp), Some(bridge)) if !mcp.is_empty() && !bridge.is_empty() => {
                let spool = cli
                    .spool
                    .clone()
                    .unwrap_or_else(|| "/tmp/shell-launch-spool".to_string());
                let _ = std::fs::create_dir_all(&spool);
                let (events_tx, events_rx) = mpsc::channel();
                let (release_tx, release_rx) = mpsc::channel();
                let mcp_c = mcp.clone();
                let bridge_c = bridge.clone();
                let wake = proxy.clone();
                let handle = std::thread::spawn(move || {
                    run_mcp_handoff(&mcp_c, &bridge_c, &spool, events_tx, release_rx, wake)
                });
                (Some(handle), Some(events_rx), Some(release_tx))
            }
            _ => (None, None, None),
        };
        let current_url = cli.url.clone();
        let history_path = cli
            .history
            .clone()
            .or_else(|| cli.workspace.as_ref().map(|w| format!("{w}.history.json")));
        let bookmarks_path = cli.bookmarks.clone().or_else(|| {
            cli.workspace
                .as_ref()
                .map(|w| format!("{w}.bookmarks.json"))
        });
        let tabs_path = cli.workspace.as_ref().map(|w| format!("{w}.tabs.json"));
        let graph_stream = cli
            .graph_stream
            .clone()
            .unwrap_or_else(|| "shell-launch".to_string());
        let graph_spool =
            cli.graph_spool
                .as_ref()
                .and_then(|dir| match SpoolWriter::open(dir, &graph_stream) {
                    Ok(w) => Some(w),
                    Err(e) => {
                        eprintln!("[shell-launch] graph spool disabled: {e}");
                        None
                    }
                });
        let mut app = Self {
            cli,
            session,
            keymap: Keymap::default_map(),
            window: None,
            servo: None,
            views: Vec::new(),
            frames: 0,
            fences_ok: 0,
            gl_fences_ok: 0,
            started: Instant::now(),
            exiting: false,
            last_readback: None,
            last_blue: 0,
            last_sig: None,
            readback_count: 0,
            exit_code: 0,
            restored,
            current_url,
            modifiers: ModifiersState::empty(),
            mode: InputMode::Normal,
            pending_quit: false,
            find_last: None,
            mcp,
            mcp_summary: None,
            events_rx,
            release_tx,
            dock_window: None,
            dock_session: None,
            dock_release_at: None,
            presenter: None,
            fonts: Rc::new(UiFonts::load()),
            find_rect: None,
            find_ui: (0, 0),
            last_page_title: String::new(),
            hover_pane: None,
            present_sig: None,
            present_frames: 0,
            cursor: None,
            canvas_w: WIDTH,
            canvas_h: HEIGHT,
            ui_scale: 1.0,
            dock_presenter: None,
            dock_canvas: (0, 0),
            dock_dirty: false,
            dock_present_logged: false,
            proxy,
            ui_dirty: false,
            last_status: String::new(),
            clipboard: Rc::new(ShellClipboard::new()),
            ime_preedit: String::new(),
            ime_area_last: None,
            ime_allowed: true,
            context_menu: None,
            overlay: None,
            tooltip: None,
            history: Vec::new(),
            bookmarks: Vec::new(),
            history_path,
            bookmarks_path,
            tabs_path,
            tabs: Vec::new(),
            closed_tabs: Vec::new(),
            tabs_restored: Vec::new(),
            tabs_restored_active: 0,
            active_tab: 0,
            bookmark_edit: None,
            user_content_manager: None,
            panel_selected: 0,
            pending_nav: None,
            graph_spool,
            pending_visit: None,
            last_node_id: None,
            next_edge_type: None,
            graph_hits: Vec::new(),
            graph_selected: 0,
            graph_query_last: None,
        };
        app.load_history();
        app.load_bookmarks();
        app.load_tabs();
        app
    }

    fn auto_exit(&self) -> bool {
        self.cli.frames.is_some() || self.cli.seconds.is_some()
    }

    fn focused_pane(&self) -> PaneId {
        self.session.delegate.tiling().focused
    }

    fn focused_view(&self) -> Option<&PaneView> {
        let focused = self.focused_pane();
        self.views.iter().find(|v| v.pane == focused)
    }

    fn load_complete(&self) -> bool {
        self.focused_view()
            .map(|v| v.delegate.complete.get())
            .unwrap_or(false)
    }

    fn should_finish(&self) -> bool {
        if !self.auto_exit() || self.exiting {
            return false;
        }
        if self.frames < 5 || self.readback_count == 0 {
            return false;
        }
        let elapsed = self.started.elapsed();
        let frames_ok = self.cli.frames.map_or(true, |n| self.frames >= n);
        let seconds_ok = self
            .cli
            .seconds
            .map_or(true, |s| elapsed >= Duration::from_secs(s));
        if self.load_complete() && frames_ok && seconds_ok {
            return true;
        }
        match self.cli.seconds {
            Some(s) => elapsed >= Duration::from_secs(s + 5),
            None => elapsed >= Duration::from_secs(25),
        }
    }

    fn refresh_title(&mut self) {
        let page = self
            .focused_view()
            .and_then(|v| v.webview.page_title())
            .unwrap_or_default();
        let title = match &self.mode {
            InputMode::Address(q) => format!("地址栏: {q} — shell-launch"),
            InputMode::Find(q) => format!("查找: {q} — shell-launch"),
            InputMode::Palette => {
                format!("命令面板: {} — shell-launch", self.session.palette.query())
            }
            InputMode::History(q) => format!("历史: {q} — shell-launch"),
            InputMode::Bookmarks(q) => match &self.bookmark_edit {
                Some((_, buf)) => format!("书签改名: {buf} — shell-launch"),
                None => format!("书签: {q} — shell-launch"),
            },
            InputMode::Graph(q) => format!("图谱: {q} — shell-launch"),
            InputMode::Normal => {
                if page.is_empty() {
                    format!(
                        "{} — shell-launch",
                        self.cli
                            .title
                            .clone()
                            .unwrap_or_else(|| self.current_url.clone())
                    )
                } else {
                    format!("{page} — shell-launch")
                }
            }
        };
        if let Some(w) = &self.window {
            w.set_title(&title);
        }
    }

    fn create_view(&mut self, pane: PaneId, url: Url, width: u32, height: u32) {
        let Some(servo) = self.servo.as_ref() else {
            return;
        };
        let Some(shared) = self.presenter.as_ref().map(|p| p.shared.clone()) else {
            eprintln!(
                "[shell-launch] GpuPaneContext failed for pane {}: no presenter",
                pane.0
            );
            return;
        };
        let context = match GpuPaneContext::new(shared, width, height) {
            Ok(c) => c,
            Err(e) => {
                eprintln!(
                    "[shell-launch] GpuPaneContext failed for pane {}: {e}",
                    pane.0
                );
                return;
            }
        };
        let controls = Rc::new(RefCell::new(PaneControls {
            ime_id: None,
            ime_area: None,
            menu: None,
            select: None,
            color: None,
            file: None,
            dialog: None,
            downloads: Vec::new(),
            tooltip: None,
            hidden: Vec::new(),
        }));
        let delegate = Rc::new(LaunchDelegate {
            pane,
            frames: Cell::new(0),
            dirty: Cell::new(false),
            complete: Cell::new(false),
            saw_progress: Cell::new(false),
            controls,
        });
        let rc: Rc<dyn RenderingContext> = context.clone();
        let mut builder = WebViewBuilder::new(servo, rc)
            .url(url.clone())
            .hidpi_scale_factor(Scale::new(1.0))
            .delegate(delegate.clone())
            .clipboard_delegate(self.clipboard.clone());
        if let Some(ucm) = self.user_content_manager.clone() {
            builder = builder.user_content_manager(ucm);
        }
        let webview = builder.build();
        let zoom = self
            .session
            .panes
            .iter()
            .find(|p| p.pane == pane)
            .map(|p| p.zoom)
            .unwrap_or(1.0)
            .clamp(0.5, 2.5);
        if (zoom - 1.0).abs() > 0.005 {
            webview.set_page_zoom(zoom);
        }
        log(&format!(
            "view created pane={} url={} size={}x{}",
            pane.0, url, width, height
        ));
        if (zoom - 1.0).abs() > 0.005 {
            log(&format!("zoom restored factor={zoom:.2} pane={}", pane.0));
        }
        self.views.push(PaneView {
            pane,
            context,
            delegate,
            webview,
            zoom,
        });
        if self.session.compositor.surface(pane).is_none() {
            let _ = self
                .session
                .compositor
                .attach(pane, SurfaceSpec::new(width, height, 2), true);
        }
    }

    fn sync_views(&mut self) {
        if self.servo.is_none() {
            return;
        }
        let layout = self.session.layout();
        let keep: Vec<PaneId> = layout.iter().map(|(p, _)| *p).collect();
        self.views.retain(|v| keep.contains(&v.pane));
        for (pane, rect) in &layout {
            let w = rect.w.round().max(1.0) as u32;
            let h = rect.h.round().max(1.0) as u32;
            if let Some(view) = self.views.iter_mut().find(|v| v.pane == *pane) {
                if view.context.size() != PhysicalSize::new(w, h) {
                    view.webview.resize(PhysicalSize::new(w, h));
                    log(&format!("view resized pane={} size={w}x{h}", pane.0));
                }
            } else {
                let url_str = self
                    .session
                    .panes
                    .iter()
                    .find(|p| p.pane == *pane)
                    .map(|p| p.url.clone())
                    .unwrap_or_default();
                let url = normalize_url(if url_str.is_empty() {
                    "about:blank"
                } else {
                    &url_str
                })
                .unwrap_or_else(|| Url::parse("about:blank").expect("about:blank"));
                self.create_view(*pane, url, w, h);
            }
        }
        for (pane, rect) in &layout {
            let w = rect.w.round().max(1.0) as u32;
            let h = rect.h.round().max(1.0) as u32;
            if self.session.compositor.surface(*pane).is_none() {
                let _ = self
                    .session
                    .compositor
                    .attach(*pane, SurfaceSpec::new(w, h, 2), true);
            }
        }
        let focused = self.focused_pane();
        self.current_url = self
            .session
            .panes
            .iter()
            .find(|p| p.pane == focused)
            .map(|p| p.url.clone())
            .unwrap_or_default();
        for view in self.views.iter() {
            view.webview.set_focused(view.pane == focused);
        }
    }

    fn init_servo(&mut self) {
        let focused = self.focused_pane();
        let start_url = if self.restored && self.cli.url == "about:blank" {
            self.session
                .panes
                .iter()
                .find(|p| p.pane == focused)
                .map(|p| p.url.clone())
                .filter(|u| !u.is_empty())
                .unwrap_or_else(|| self.cli.url.clone())
        } else {
            self.cli.url.clone()
        };
        let url = match normalize_url(&start_url) {
            Some(u) => u,
            None => {
                eprintln!("[shell-launch] invalid url {start_url:?}");
                self.exit_code = 2;
                self.exiting = true;
                return;
            }
        };
        if !self.restored {
            let title = self.cli.title.clone().unwrap_or_else(|| url.to_string());
            if let Some(ps) = self.session.panes.iter_mut().find(|p| p.pane == focused) {
                ps.session_id = "human-s1".to_string();
                ps.url = url.to_string();
                ps.title = title.clone();
                ps.owner = "human".to_string();
            }
            self.session
                .palette
                .add("human-s1", &title, url.as_str(), PaletteState::Active);
        }
        let mut opts = servo::Opts::default();
        opts.multiprocess = false;
        opts.hard_fail = false;
        let servo = ServoBuilder::default()
            .opts(opts)
            .preferences(servo::Preferences::default())
            .event_loop_waker(Box::new(WinitWaker(self.proxy.clone())))
            .build();
        let ucm = Rc::new(UserContentManager::new(&servo));
        ucm.add_script(Rc::new(UserScript::new(DOWNLOAD_HOOK_JS.to_string(), None)));
        self.user_content_manager = Some(ucm);
        self.servo = Some(servo);
        self.current_url = url.to_string();
        self.sync_views();
        self.started = Instant::now();
        log(&format!(
            "servo ready url={} restored={} panes={} views={}",
            url,
            self.restored,
            self.session.panes.len(),
            self.views.len()
        ));
        let urls: Vec<(PaneId, String)> = self
            .session
            .layout()
            .into_iter()
            .map(|(pane, _)| {
                let u = self
                    .session
                    .panes
                    .iter()
                    .find(|p| p.pane == pane)
                    .map(|p| p.url.clone())
                    .filter(|u| !u.is_empty())
                    .unwrap_or_else(|| "about:blank".to_string());
                (pane, u)
            })
            .collect();
        let tab_title = self
            .cli
            .title
            .clone()
            .unwrap_or_else(|| "Tab 1".to_string());
        let pane_count = urls.len();
        if self.tabs_restored.is_empty() {
            self.tabs = vec![TabState {
                title: tab_title,
                urls,
                focused,
            }];
            self.active_tab = 0;
            log(&format!(
                "tab init index=1/1 panes={pane_count} focused={}",
                focused.0
            ));
        } else {
            self.tabs = std::mem::take(&mut self.tabs_restored);
            self.active_tab = self
                .tabs_restored_active
                .min(self.tabs.len().saturating_sub(1));
            if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                tab.urls = urls;
                tab.focused = focused;
            }
            log(&format!(
                "tabs restored path={} tabs={} active={}",
                self.tabs_path.clone().unwrap_or_default(),
                self.tabs.len(),
                self.active_tab
            ));
        }
        self.refresh_title();
    }

    fn navigate(&mut self, raw: &str) {
        let Some(url) = normalize_url(raw) else {
            log(&format!("navigate invalid url={raw:?}"));
            return;
        };
        let focused = self.focused_pane();
        if let Some(view) = self.views.iter().find(|v| v.pane == focused) {
            view.delegate.complete.set(false);
            view.delegate.saw_progress.set(false);
            view.webview.load(url.clone());
            self.pending_nav = Some((
                focused,
                url.to_string(),
                Instant::now() + Duration::from_millis(900),
            ));
        }
        self.current_url = url.to_string();
        if let Some(ps) = self.session.panes.iter_mut().find(|p| p.pane == focused) {
            ps.url = url.to_string();
        }
        log(&format!(
            "navigate url={} pane={} views={}",
            url,
            focused.0,
            self.views.len()
        ));
        self.refresh_title();
    }

    fn history_back(&mut self) {
        let focused = self.focused_pane();
        if let Some(view) = self.views.iter().find(|v| v.pane == focused) {
            let can = view.webview.can_go_back();
            if can {
                view.webview.go_back(1);
            }
            log(&format!("history back can={can} pane={}", focused.0));
        }
    }

    fn history_forward(&mut self) {
        let focused = self.focused_pane();
        if let Some(view) = self.views.iter().find(|v| v.pane == focused) {
            let can = view.webview.can_go_forward();
            if can {
                view.webview.go_forward(1);
            }
            log(&format!("history forward can={can} pane={}", focused.0));
        }
    }

    fn reload_focused(&mut self) {
        let focused = self.focused_pane();
        if let Some(view) = self.views.iter().find(|v| v.pane == focused) {
            view.delegate.complete.set(false);
            view.delegate.saw_progress.set(false);
            view.webview.reload();
            log(&format!("reload pane={}", focused.0));
        }
    }

    fn zoom_focused(&mut self, factor: f32) {
        let focused = self.focused_pane();
        let Some(view) = self.views.iter_mut().find(|v| v.pane == focused) else {
            return;
        };
        let next = (view.zoom * factor).clamp(0.5, 2.5);
        view.zoom = next;
        view.webview.set_page_zoom(next);
        log(&format!("zoom factor={next:.2} pane={}", focused.0));
        if let Some(ps) = self.session.panes.iter_mut().find(|p| p.pane == focused) {
            ps.zoom = next;
        }
        self.ui_dirty = true;
    }

    fn zoom_reset(&mut self) {
        let focused = self.focused_pane();
        let Some(view) = self.views.iter_mut().find(|v| v.pane == focused) else {
            return;
        };
        view.zoom = 1.0;
        view.webview.set_page_zoom(1.0);
        log(&format!("zoom factor=1.00 pane={}", focused.0));
        if let Some(ps) = self.session.panes.iter_mut().find(|p| p.pane == focused) {
            ps.zoom = 1.0;
        }
        self.ui_dirty = true;
    }

    fn save_page(&mut self) {
        let focused = self.focused_pane();
        let Some(servo) = self.servo.as_ref() else {
            return;
        };
        let Some(view) = self.views.iter().find(|v| v.pane == focused) else {
            return;
        };
        let html = eval_js(&view.webview, servo, SAVE_PAGE_JS, 1500).unwrap_or_default();
        if html.is_empty() {
            log("page save skipped empty");
            return;
        }
        let dir = self.output_dir();
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let path = dir.join(format!("page-{ms}.html"));
        match std::fs::write(&path, html.as_bytes()) {
            Ok(()) => log(&format!(
                "page saved path={} bytes={}",
                path.display(),
                html.len()
            )),
            Err(e) => log(&format!("page save failed path={} err={e}", path.display())),
        }
    }

    fn open_address(&mut self) {
        self.panel_selected = usize::MAX;
        self.mode = InputMode::Address(String::new());
        self.refresh_title();
        log("address open");
    }

    fn open_palette(&mut self) {
        self.session.palette.set_query("");
        self.mode = InputMode::Palette;
        self.refresh_title();
        log(&format!(
            "palette open entries={}",
            self.session.palette.results().len()
        ));
    }

    fn apply_action(&mut self, action: Action, chord: &str) {
        let ok = self.session.apply_action(action);
        self.sync_views();
        log(&format!(
            "key {chord} -> {action:?} ok={ok} panes={} focused={} views={}",
            self.session.panes.len(),
            self.session.delegate.tiling().focused.0,
            self.views.len()
        ));
        match action {
            Action::TogglePalette => {
                if self.session.palette_open {
                    self.open_palette();
                } else {
                    self.mode = InputMode::Normal;
                    self.refresh_title();
                }
            }
            Action::OpenFind => {
                self.mode = InputMode::Find(String::new());
                self.refresh_title();
                log("find open");
            }
            _ => {}
        }
    }

    fn execute_command(&mut self, id: &str) {
        match id {
            "cmd:address" => self.open_address(),
            "cmd:back" => self.history_back(),
            "cmd:forward" => self.history_forward(),
            "cmd:find" => {
                let _ = self.session.apply_action(Action::OpenFind);
                self.mode = InputMode::Find(String::new());
                self.refresh_title();
                log("palette -> find open");
            }
            "cmd:split-h" => self.apply_action(Action::SplitHorizontal, "palette:split-h"),
            "cmd:split-v" => self.apply_action(Action::SplitVertical, "palette:split-v"),
            "cmd:close" => self.apply_action(Action::ClosePane, "palette:close"),
            "cmd:reload" => self.reload_focused(),
            "cmd:history" => self.open_history(),
            "cmd:bookmarks" => self.open_bookmarks(),
            "cmd:new-tab" => self.new_tab(),
            "cmd:next-tab" => self.switch_tab(1),
            "cmd:bookmark-add" => self.toggle_bookmark(),
            "cmd:zoom-in" => self.zoom_focused(1.1),
            "cmd:zoom-out" => self.zoom_focused(1.0 / 1.1),
            "cmd:zoom-reset" => self.zoom_reset(),
            "cmd:save-page" => self.save_page(),
            "cmd:graph-search" => self.open_graph(),
            "cmd:graph-ingest" => self.run_graph_ingest(),
            "cmd:save" => self.save_workspace(),
            "cmd:quit" => {
                log("palette -> quit");
                self.pending_quit = true;
            }
            other => log(&format!("palette select session={other}")),
        }
    }

    fn run_find(&mut self, query: &str, dir: i32) {
        const FIND_JS: &str = r#"(() => {
  const q = __Q__;
  const adv = __ADV__;
  const w = window;
  const restore = () => {
    const old = document.getElementById('__shellFindMark');
    if (old && old.parentNode) {
      const parent = old.parentNode;
      parent.replaceChild(document.createTextNode(old.textContent || ''), old);
      parent.normalize();
    }
  };
  if (!w.__shellFind || w.__shellFind.q !== q) { w.__shellFind = { q: q, idx: 0, count: 0 }; }
  const st = w.__shellFind;
  if (!q) { restore(); return JSON.stringify({ count: 0, index: 0 }); }
  restore();
  if (adv === 'next' && st.count > 0) { st.idx = (st.idx + 1) % st.count; }
  else if (adv === 'prev' && st.count > 0) { st.idx = (st.idx + st.count - 1) % st.count; }
  else { st.idx = 0; }
  const root = document.body || document.documentElement;
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, null);
  const nodes = [];
  let node;
  while ((node = walker.nextNode())) nodes.push(node);
  let count = 0;
  let target = null;
  let off = 0;
  const lower = (s) => {
    const l = s.toLowerCase();
    return l.length === s.length ? l : s;
  };
  const ql = lower(q);
  for (const n of nodes) {
    const t = n.nodeValue || '';
    const tl = lower(t);
    let i = 0;
    while ((i = tl.indexOf(ql, i)) >= 0) {
      if (count === st.idx) { target = n; off = i; }
      count++;
      i += q.length;
    }
  }
  st.count = count;
  if (count > 0 && st.idx >= count) st.idx = 0;
  if (target) {
    try {
      const before = target.nodeValue.slice(0, off);
      const match = target.nodeValue.slice(off, off + q.length);
      const after = target.nodeValue.slice(off + q.length);
      const parent = target.parentNode;
      const mark = document.createElement('mark');
      mark.id = '__shellFindMark';
      mark.style.background = '#ffe600';
      mark.style.color = '#111111';
      mark.textContent = match;
      if (before) parent.insertBefore(document.createTextNode(before), target);
      parent.insertBefore(mark, target);
      if (after) parent.insertBefore(document.createTextNode(after), target);
      parent.removeChild(target);
      mark.scrollIntoView({ block: 'center' });
    } catch (e) {}
  }
  return JSON.stringify({ count: count, index: st.idx });
})()"#;
        let q_json = serde_json::to_string(query).unwrap_or_else(|_| "\"\"".into());
        let adv = match dir {
            d if d > 0 => "next",
            d if d < 0 => "prev",
            _ => "first",
        };
        let script = FIND_JS
            .replace("__Q__", &q_json)
            .replace("__ADV__", &format!("'{adv}'"));
        let result = {
            let (Some(servo), Some(view)) = (self.servo.as_ref(), self.focused_view()) else {
                return;
            };
            let out = eval_js(&view.webview, servo, &script, 2000);
            let parsed: Value = out
                .as_deref()
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or(Value::Null);
            let count = parsed.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
            let index = parsed.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
            let spin_start = Instant::now();
            while spin_start.elapsed() < Duration::from_millis(180) {
                servo.spin_event_loop();
                std::thread::sleep(Duration::from_millis(4));
            }
            const RECT_JS: &str = r#"(() => {
  const out = { scrollY: Math.round(window.scrollY), x: 0, y: 0, w: 0, h: 0 };
  try {
    const m = document.getElementById('__shellFindMark');
    if (m) {
      const r = m.getBoundingClientRect();
      out.x = r.left; out.y = r.top; out.w = r.width; out.h = r.height;
    }
  } catch (e) {}
  return JSON.stringify(out);
})()"#;
            let rect_json: Value = eval_js(&view.webview, servo, RECT_JS, 800)
                .as_deref()
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or(Value::Null);
            let scroll_y = rect_json
                .get("scrollY")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let rx = rect_json.get("x").and_then(Value::as_f64).unwrap_or(0.0);
            let ry = rect_json.get("y").and_then(Value::as_f64).unwrap_or(0.0);
            let rw = rect_json.get("w").and_then(Value::as_f64).unwrap_or(0.0);
            let rh = rect_json.get("h").and_then(Value::as_f64).unwrap_or(0.0);
            (count, index, scroll_y, rx, ry, rw, rh)
        };
        let (count, index, scroll_y, rx, ry, rw, rh) = result;
        self.session.find_open = true;
        self.find_last = Some((query.to_string(), count));
        self.find_ui = (index, count);
        let pane_rect = self
            .session
            .layout()
            .into_iter()
            .find(|(p, _)| *p == self.focused_pane())
            .map(|(_, r)| r);
        self.find_rect = match pane_rect {
            Some(pr) if rw > 0.0 && rh > 0.0 => {
                Some((self.focused_pane(), Rect::new(pr.x + rx, pr.y + ry, rw, rh)))
            }
            _ => None,
        };
        log(&format!(
            "find query={query:?} count={count} index={index} scrollY={scroll_y} rect=({rx:.0},{ry:.0},{rw:.0},{rh:.0}) dir={adv}"
        ));
        self.refresh_title();
    }

    fn save_workspace(&mut self) {
        let Some(path) = self.cli.workspace.clone() else {
            return;
        };
        let json = self.session.save_workspace();
        match std::fs::write(&path, &json) {
            Ok(()) => log(&format!(
                "workspace saved path={} panes={} focused={} layout={}",
                path,
                self.session.panes.len(),
                self.session.delegate.tiling().focused.0,
                self.session.layout().len()
            )),
            Err(e) => eprintln!("[shell-launch] workspace save failed: {e}"),
        }
    }

    fn output_dir(&self) -> PathBuf {
        self.cli
            .workspace
            .as_ref()
            .and_then(|p| {
                std::path::Path::new(p)
                    .parent()
                    .map(|d| d.to_path_buf())
                    .filter(|d| !d.as_os_str().is_empty())
            })
            .unwrap_or_else(|| PathBuf::from("."))
    }

    fn handle_download(&mut self, pane: PaneId, message: &str) {
        let Some(req) = DownloadRequest::parse(message) else {
            log(&format!(
                "download ignored pane={} reason=bad-payload",
                pane.0
            ));
            return;
        };
        let mut bytes: Vec<u8> = Vec::new();
        let mut mime = req.mime.clone();
        let mut failure = req.error.clone();
        if failure.is_empty() {
            match base64_decode(&req.b64) {
                Some(decoded) => bytes = decoded,
                None => failure = "bad-base64".to_string(),
            }
        }
        if bytes.is_empty() {
            match http_get(&req.url) {
                Some((fetched, fetched_mime)) => {
                    bytes = fetched;
                    if mime.is_empty() {
                        mime = fetched_mime;
                    }
                    failure.clear();
                }
                None => {
                    if failure.is_empty() {
                        failure = "empty".to_string();
                    }
                }
            }
        }
        if bytes.is_empty() {
            log(&format!(
                "download failed pane={} url={} reason={failure:?}",
                pane.0, req.url
            ));
            return;
        }
        let name = download_file_name(&req.name, &req.url);
        let dir = self.output_dir();
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let mut path = dir.join(&name);
        if path.exists() {
            path = dir.join(format!("{ms}-{name}"));
        }
        match std::fs::write(&path, &bytes) {
            Ok(()) => log(&format!(
                "download saved path={} bytes={} name={name:?} mime={mime:?} pane={}",
                path.display(),
                bytes.len(),
                pane.0
            )),
            Err(e) => log(&format!(
                "download failed pane={} url={} reason={:?}",
                pane.0,
                req.url,
                format!("{e}")
            )),
        }
    }

    fn load_tabs(&mut self) {
        let Some(path) = self.tabs_path.clone() else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return;
        };
        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            return;
        };
        let tabs: Vec<TabState> = value
            .get("tabs")
            .and_then(|t| t.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|t| {
                        let title = t
                            .get("title")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let focused =
                            PaneId(t.get("focused").and_then(|v| v.as_u64()).unwrap_or(1));
                        let urls: Vec<(PaneId, String)> = t
                            .get("urls")
                            .and_then(|u| u.as_array())
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|e| {
                                        let pane = PaneId(e.get("pane")?.as_u64()?);
                                        let url = e.get("url")?.as_str()?.to_string();
                                        Some((pane, url))
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        Some(TabState {
                            title,
                            urls,
                            focused,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.tabs_restored_active =
            value.get("active").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        self.tabs_restored = tabs;
        log(&format!(
            "tabs loaded path={} tabs={} active={}",
            path,
            self.tabs_restored.len(),
            self.tabs_restored_active
        ));
    }

    fn save_tabs(&mut self) {
        let Some(path) = self.tabs_path.clone() else {
            return;
        };
        self.save_current_tab();
        let tabs: Vec<Value> = self
            .tabs
            .iter()
            .map(|t| {
                json!({
                    "title": t.title,
                    "focused": t.focused.0,
                    "urls": t.urls.iter().map(|(p, u)| json!({"pane": p.0, "url": u})).collect::<Vec<Value>>(),
                })
            })
            .collect();
        let body = json!({ "version": 1, "active": self.active_tab, "tabs": tabs }).to_string();
        match std::fs::write(&path, &body) {
            Ok(()) => log(&format!(
                "tabs saved path={} tabs={} active={}",
                path,
                self.tabs.len(),
                self.active_tab
            )),
            Err(e) => eprintln!("[shell-launch] tabs save failed: {e}"),
        }
    }

    fn load_history(&mut self) {
        let Some(path) = self.history_path.clone() else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return;
        };
        let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&text) else {
            return;
        };
        self.history = arr
            .iter()
            .filter_map(|e| {
                let url = e.get("url")?.as_str()?.to_string();
                let title = e
                    .get("title")
                    .and_then(|t| t.as_str())
                    .unwrap_or("")
                    .to_string();
                Some(HistoryEntry { url, title })
            })
            .collect();
        log(&format!(
            "history loaded path={} count={}",
            path,
            self.history.len()
        ));
    }

    fn save_history(&mut self) {
        let Some(path) = self.history_path.clone() else {
            return;
        };
        let arr: Vec<Value> = self
            .history
            .iter()
            .map(|e| json!({ "url": e.url, "title": e.title }))
            .collect();
        let body = Value::Array(arr).to_string();
        match std::fs::write(&path, &body) {
            Ok(()) => log(&format!(
                "history saved path={} count={}",
                path,
                self.history.len()
            )),
            Err(e) => eprintln!("[shell-launch] history save failed: {e}"),
        }
    }

    fn load_bookmarks(&mut self) {
        let Some(path) = self.bookmarks_path.clone() else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return;
        };
        let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&text) else {
            return;
        };
        self.bookmarks = arr
            .iter()
            .filter_map(|e| {
                let url = e.get("url")?.as_str()?.to_string();
                let title = e
                    .get("title")
                    .and_then(|t| t.as_str())
                    .unwrap_or("")
                    .to_string();
                Some(Bookmark { url, title })
            })
            .collect();
        log(&format!(
            "bookmarks loaded path={} count={}",
            path,
            self.bookmarks.len()
        ));
    }

    fn save_bookmarks(&mut self) {
        let Some(path) = self.bookmarks_path.clone() else {
            return;
        };
        let arr: Vec<Value> = self
            .bookmarks
            .iter()
            .map(|e| json!({ "url": e.url, "title": e.title }))
            .collect();
        let body = Value::Array(arr).to_string();
        match std::fs::write(&path, &body) {
            Ok(()) => log(&format!(
                "bookmarks saved path={} count={}",
                path,
                self.bookmarks.len()
            )),
            Err(e) => eprintln!("[shell-launch] bookmarks save failed: {e}"),
        }
    }

    fn record_visit(&mut self, url: &str) {
        if url.is_empty() || url == "about:blank" {
            return;
        }
        let title = self
            .focused_view()
            .and_then(|v| v.webview.page_title())
            .unwrap_or_default();
        if let Some(last) = self.history.last_mut() {
            if last.url == url {
                return;
            }
        }
        self.history.push(HistoryEntry {
            url: url.to_string(),
            title: title.clone(),
        });
        if self.history.len() > 200 {
            self.history.remove(0);
        }
        log(&format!(
            "history add url={url} title={title:?} count={}",
            self.history.len()
        ));
        if self.graph_spool.is_some() {
            let edge_type = self
                .next_edge_type
                .take()
                .unwrap_or_else(|| "LINK_CLICK".to_string());
            self.pending_visit = Some(PendingVisit {
                url: url.to_string(),
                parent: self.last_node_id.clone(),
                edge_type,
            });
        }
    }

    fn update_titles(&mut self, page_title: &str) {
        let url = self.current_url.clone();
        if let Some(last) = self.history.last_mut() {
            if last.url == url && last.title != page_title {
                last.title = page_title.to_string();
                log(&format!("history title url={url} title={page_title:?}"));
            }
        }
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            if tab.title != page_title {
                tab.title = page_title.to_string();
                log(&format!(
                    "tab title index={}/{} title={page_title:?}",
                    self.active_tab + 1,
                    self.tabs.len()
                ));
            }
        }
    }

    fn save_current_tab(&mut self) {
        if self.tabs.is_empty() {
            return;
        }
        let focused = self.focused_pane();
        let mut urls: Vec<(PaneId, String)> = Vec::new();
        for (pane, _) in self.session.layout() {
            let url = self
                .views
                .iter()
                .find(|v| v.pane == pane)
                .and_then(|v| v.webview.url().map(|u| u.to_string()))
                .filter(|u| !u.is_empty())
                .or_else(|| {
                    self.session
                        .panes
                        .iter()
                        .find(|p| p.pane == pane)
                        .map(|p| p.url.clone())
                })
                .unwrap_or_else(|| "about:blank".to_string());
            urls.push((pane, url));
        }
        let title = self
            .focused_view()
            .and_then(|v| v.webview.page_title())
            .unwrap_or_default();
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            tab.urls = urls;
            tab.focused = focused;
            if !title.is_empty() {
                tab.title = title;
            }
        }
    }

    fn load_tab(&mut self, index: usize, why: &str) {
        let Some(tab) = self.tabs.get(index).cloned() else {
            return;
        };
        self.active_tab = index;
        let layout = self.session.layout();
        let mut urls: Vec<String> = Vec::new();
        for (pane, _) in &layout {
            let target = tab
                .urls
                .iter()
                .find(|(p, _)| p == pane)
                .map(|(_, u)| u.clone())
                .unwrap_or_else(|| "about:blank".to_string());
            urls.push(target.clone());
            if let Some(view) = self.views.iter().find(|v| v.pane == *pane) {
                let current = view
                    .webview
                    .url()
                    .map(|u| u.to_string())
                    .unwrap_or_default();
                if current != target {
                    view.delegate.complete.set(false);
                    view.delegate.saw_progress.set(false);
                    let url = normalize_url(&target)
                        .unwrap_or_else(|| Url::parse("about:blank").expect("about:blank"));
                    view.webview.load(url);
                    if let Some(ps) = self.session.panes.iter_mut().find(|p| p.pane == *pane) {
                        ps.url = target.clone();
                    }
                }
            }
        }
        if layout.iter().any(|(p, _)| *p == tab.focused) {
            self.session.focus(tab.focused);
            self.sync_views();
        }
        self.current_url = tab
            .urls
            .iter()
            .find(|(p, _)| *p == tab.focused)
            .map(|(_, u)| u.clone())
            .unwrap_or_else(|| "about:blank".to_string());
        log(&format!(
            "tab {why} index={}/{} title={:?} focused={} urls={:?}",
            index + 1,
            self.tabs.len(),
            tab.title,
            tab.focused.0,
            urls
        ));
        if layout.iter().any(|(p, _)| *p == tab.focused) {
            self.pending_nav = Some((
                tab.focused,
                self.current_url.clone(),
                Instant::now() + Duration::from_millis(900),
            ));
        }
        self.refresh_title();
    }

    fn new_tab(&mut self) {
        if self.tabs.is_empty() {
            log("tab new ignored no-tabs");
            return;
        }
        self.save_current_tab();
        let focused = self.focused_pane();
        self.tabs.push(TabState {
            title: "New Tab".to_string(),
            urls: vec![(focused, "about:blank".to_string())],
            focused,
        });
        let idx = self.tabs.len() - 1;
        self.load_tab(idx, "new");
        log(&format!("tab new count={}", self.tabs.len()));
    }

    fn switch_tab(&mut self, delta: i32) {
        if self.tabs.len() <= 1 {
            log(&format!(
                "tab switch ignored single index=1/{}",
                self.tabs.len().max(1)
            ));
            return;
        }
        self.save_current_tab();
        let n = self.tabs.len() as i32;
        let next = ((self.active_tab as i32 + delta).rem_euclid(n)) as usize;
        self.load_tab(next, "switch");
    }

    fn close_tab(&mut self) {
        if self.tabs.len() <= 1 {
            log(&format!(
                "tab close ignored single index=1/{}",
                self.tabs.len().max(1)
            ));
            return;
        }
        self.save_current_tab();
        let removed = self.tabs.remove(self.active_tab);
        self.closed_tabs.push(removed.clone());
        if self.closed_tabs.len() > 16 {
            self.closed_tabs.remove(0);
        }
        let next = self.active_tab.min(self.tabs.len() - 1);
        self.load_tab(next, "close");
        log(&format!(
            "tab closed title={:?} remaining={}",
            removed.title,
            self.tabs.len()
        ));
    }

    fn reopen_tab(&mut self) {
        let Some(tab) = self.closed_tabs.pop() else {
            log("tab reopen ignored none");
            return;
        };
        if self.tabs.is_empty() {
            log("tab reopen ignored no-tabs");
            return;
        }
        self.save_current_tab();
        self.tabs.push(tab);
        let idx = self.tabs.len() - 1;
        self.load_tab(idx, "reopen");
        log(&format!("tab reopen count={}", self.tabs.len()));
    }

    fn open_history(&mut self) {
        self.panel_selected = 0;
        self.mode = InputMode::History(String::new());
        self.refresh_title();
        log(&format!("history open entries={}", self.history.len()));
    }

    fn open_bookmarks(&mut self) {
        self.panel_selected = 0;
        self.mode = InputMode::Bookmarks(String::new());
        self.refresh_title();
        log(&format!("bookmarks open entries={}", self.bookmarks.len()));
    }

    fn toggle_bookmark(&mut self) {
        let url = self.current_url.clone();
        if url.is_empty() || url == "about:blank" {
            log("bookmark ignored blank");
            return;
        }
        let title = self
            .focused_view()
            .and_then(|v| v.webview.page_title())
            .unwrap_or_default();
        if let Some(pos) = self.bookmarks.iter().position(|b| b.url == url) {
            let b = self.bookmarks.remove(pos);
            log(&format!(
                "bookmark remove url={} count={}",
                b.url,
                self.bookmarks.len()
            ));
        } else {
            self.bookmarks.push(Bookmark {
                url: url.clone(),
                title: title.clone(),
            });
            log(&format!(
                "bookmark add url={url} title={title:?} count={}",
                self.bookmarks.len()
            ));
        }
        self.ui_dirty = true;
    }

    fn mode_query_graph(&self) -> String {
        match &self.mode {
            InputMode::Graph(q) => q.clone(),
            _ => String::new(),
        }
    }

    fn open_graph(&mut self) {
        self.graph_hits.clear();
        self.graph_selected = 0;
        self.graph_query_last = None;
        self.run_graph_ingest();
        self.mode = InputMode::Graph(String::new());
        self.refresh_title();
        log("graph open");
    }

    fn run_graph_search(&mut self, query: &str) {
        let Some(bg) = self.cli.bg_cli.clone() else {
            log("graph search unavailable no bg-cli");
            return;
        };
        let root = self
            .cli
            .graph_root
            .clone()
            .unwrap_or_else(|| ".".to_string());
        let q = query.trim();
        if q.is_empty() {
            log("graph search empty query");
            return;
        }
        let out = Command::new(&bg)
            .args(["--root", &root, "search", "--json", "--limit", "8", q])
            .output();
        match out {
            Ok(o) if o.status.success() => {
                let stdout = String::from_utf8_lossy(&o.stdout);
                let hits: Vec<GraphHit> = serde_json::from_str::<Value>(&stdout)
                    .ok()
                    .and_then(|v| v.as_array().cloned())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|h| {
                                Some(GraphHit {
                                    node_id: h.get("node_id")?.as_str()?.to_string(),
                                    title: h
                                        .get("title")
                                        .and_then(|t| t.as_str())
                                        .unwrap_or("")
                                        .to_string(),
                                    url: h.get("url")?.as_str()?.to_string(),
                                    snippet: h
                                        .get("snippet")
                                        .and_then(|t| t.as_str())
                                        .unwrap_or("")
                                        .to_string(),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                log(&format!("graph search query={q:?} hits={}", hits.len()));
                for (i, h) in hits.iter().enumerate() {
                    let snippet: String = h.snippet.chars().take(60).collect();
                    log(&format!(
                        "graph hit index={i} node={} title={:?} url={} snippet={snippet:?}",
                        h.node_id, h.title, h.url
                    ));
                }
                self.graph_hits = hits;
                self.graph_selected = 0;
                self.graph_query_last = Some(query.to_string());
                self.ui_dirty = true;
            }
            Ok(o) => {
                log(&format!(
                    "graph search failed status={:?} stderr={:?}",
                    o.status.code(),
                    String::from_utf8_lossy(&o.stderr).trim()
                ));
            }
            Err(e) => log(&format!("graph search spawn failed: {e}")),
        }
    }

    fn run_graph_ingest(&mut self) {
        let (Some(bg), Some(root), Some(spool)) = (
            self.cli.bg_cli.clone(),
            self.cli.graph_root.clone(),
            self.cli.graph_spool.clone(),
        ) else {
            log("graph ingest skipped no bg-cli/graph-root/graph-spool");
            return;
        };
        let out = Command::new(&bg)
            .args(["--root", &root, "ingest", &spool])
            .output();
        match out {
            Ok(o) => {
                let stdout = String::from_utf8_lossy(&o.stdout);
                let line = stdout.lines().last().unwrap_or("").trim().to_string();
                log(&format!(
                    "graph ingest status={:?} output={:?}",
                    o.status.code(),
                    line
                ));
            }
            Err(e) => log(&format!("graph ingest failed: {e}")),
        }
    }

    fn flush_spool_visit(&mut self, servo: &servo::Servo, focused: PaneId) {
        let Some(pending) = self.pending_visit.clone() else {
            return;
        };
        if self.graph_spool.is_none() {
            self.pending_visit = None;
            return;
        }
        let (title, text) = {
            let Some(view) = self.views.iter().find(|v| v.pane == focused) else {
                return;
            };
            if !view.delegate.complete.get() {
                return;
            }
            let raw = eval_js(
                &view.webview,
                servo,
                "JSON.stringify({title: document.title || '', text: document.body ? document.body.innerText.slice(0, 4000) : ''})",
                600,
            )
            .unwrap_or_default();
            let Ok(snapshot) = serde_json::from_str::<Value>(&raw) else {
                return;
            };
            let title = snapshot
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if title.is_empty() {
                return;
            }
            let text = snapshot
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            (title, text)
        };
        let Some(node_id) = self.graph_spool.as_ref().map(|w| w.next_node_id()) else {
            return;
        };
        let mut body = json!({
            "node_id": node_id,
            "url": pending.url,
            "title": title,
            "text": text,
            "semantic_hash": format!("sha256:{}", sha256_hex(text.as_bytes())),
            "actor": "human",
            "lease_epoch": 1,
        });
        if let Some(parent) = &pending.parent {
            if let Some(obj) = body.as_object_mut() {
                obj.insert("parent".to_string(), json!(parent));
                obj.insert("edge_type".to_string(), json!(pending.edge_type));
            }
        }
        let text_len = text.chars().count();
        let mut logged = None;
        if let Some(writer) = self.graph_spool.as_mut() {
            match writer.write_visit(body) {
                Ok((epoch, seq)) => {
                    logged = Some(format!(
                        "graph spool visit stream={} epoch={epoch} seq={seq} node={node_id} url={} title={:?} text_len={text_len} parent={} edge={}",
                        writer.stream_id,
                        pending.url,
                        title,
                        pending.parent.as_deref().unwrap_or("none"),
                        pending.edge_type
                    ));
                }
                Err(e) => eprintln!("[shell-launch] graph spool write failed: {e}"),
            }
        }
        if let Some(line) = logged {
            log(&line);
            self.last_node_id = Some(node_id);
        }
        self.pending_visit = None;
    }

    fn chord(&self, key: &Key) -> Option<String> {
        let mut parts: Vec<String> = Vec::new();
        if self.modifiers.control_key() {
            parts.push("Ctrl".into());
        }
        if self.modifiers.alt_key() {
            parts.push("Alt".into());
        }
        if self.modifiers.shift_key() {
            parts.push("Shift".into());
        }
        let k = match key {
            Key::Character(c) => c.to_uppercase().to_string(),
            Key::Named(NamedKey::Enter) => "Enter".into(),
            Key::Named(NamedKey::Escape) => "Escape".into(),
            Key::Named(NamedKey::Tab) => "Tab".into(),
            Key::Named(NamedKey::Delete) => "Delete".into(),
            _ => return None,
        };
        parts.push(k);
        Some(parts.join("+"))
    }

    fn on_key(&mut self, key: Key, repeat: bool) {
        self.ui_dirty = true;
        if self.overlay.is_some() {
            self.on_overlay_key(key);
            return;
        }
        if matches!(self.mode, InputMode::Normal) && self.context_menu.is_some() {
            match &key {
                Key::Named(NamedKey::ArrowDown) => {
                    if let Some(m) = self.context_menu.as_mut() {
                        if !m.items.is_empty() {
                            m.selected = (m.selected + 1) % m.items.len();
                        }
                    }
                    return;
                }
                Key::Named(NamedKey::ArrowUp) => {
                    if let Some(m) = self.context_menu.as_mut() {
                        if !m.items.is_empty() {
                            m.selected = (m.selected + m.items.len() - 1) % m.items.len();
                        }
                    }
                    return;
                }
                Key::Named(NamedKey::Enter) => {
                    let entry = self
                        .context_menu
                        .as_ref()
                        .and_then(|m| m.items.get(m.selected))
                        .cloned();
                    match entry {
                        Some(e) if e.enabled => self.resolve_context_menu(Some(e.action)),
                        Some(_) => {}
                        None => self.resolve_context_menu(None),
                    }
                    return;
                }
                Key::Named(NamedKey::Escape) => {
                    self.resolve_context_menu(None);
                    return;
                }
                _ => {
                    self.resolve_context_menu(None);
                }
            }
        }
        if !matches!(self.mode, InputMode::Normal) {
            if self.modifiers.control_key() || self.modifiers.alt_key() {
                if let Some(chord) = self.chord(&key) {
                    if chord == "Ctrl+V" {
                        let text = self.clipboard.read_text();
                        log(&format!(
                            "ui clipboard paste text_len={}",
                            text.chars().count()
                        ));
                        self.insert_ui_text(&text);
                        return;
                    }
                    if chord == "Ctrl+C" {
                        self.ui_text_copy(false);
                        return;
                    }
                    if chord == "Ctrl+X" {
                        self.ui_text_copy(true);
                        return;
                    }
                    if chord == "Ctrl+L" {
                        self.session.find_open = false;
                        self.session.palette_open = false;
                        self.mode = InputMode::Normal;
                        self.open_address();
                        return;
                    }
                    if chord == "Ctrl+Q" {
                        log("key Ctrl+Q -> quit");
                        self.pending_quit = true;
                        return;
                    }
                    if let Some(action) = self.keymap.resolve(&chord) {
                        self.session.find_open = false;
                        self.session.palette_open = false;
                        self.mode = InputMode::Normal;
                        self.apply_action(action, &chord);
                        return;
                    }
                }
            }
            self.on_text_key(key, repeat);
            return;
        }
        if !repeat {
            if self.modifiers.alt_key() {
                match &key {
                    Key::Named(NamedKey::ArrowLeft) => {
                        self.history_back();
                        return;
                    }
                    Key::Named(NamedKey::ArrowRight) => {
                        self.history_forward();
                        return;
                    }
                    _ => {}
                }
            }
            if self.modifiers.control_key() && !self.modifiers.shift_key() {
                if let Key::Character(c) = &key {
                    if c.eq_ignore_ascii_case("r") {
                        self.reload_focused();
                        return;
                    }
                    if c.eq_ignore_ascii_case("q") {
                        log("key Ctrl+Q -> quit");
                        self.pending_quit = true;
                        return;
                    }
                }
            }
            if let Some(chord) = self.chord(&key) {
                match chord.as_str() {
                    "Ctrl+L" => {
                        self.open_address();
                        return;
                    }
                    "Ctrl+T" => {
                        self.new_tab();
                        return;
                    }
                    "Ctrl+Shift+T" => {
                        self.reopen_tab();
                        return;
                    }
                    "Ctrl+Tab" => {
                        self.switch_tab(1);
                        return;
                    }
                    "Ctrl+Shift+Tab" => {
                        self.switch_tab(-1);
                        return;
                    }
                    "Ctrl+W" => {
                        self.close_tab();
                        return;
                    }
                    "Ctrl+H" => {
                        self.open_history();
                        return;
                    }
                    "Ctrl+B" => {
                        self.open_bookmarks();
                        return;
                    }
                    "Ctrl+D" => {
                        self.toggle_bookmark();
                        return;
                    }
                    "Ctrl+G" => {
                        self.open_graph();
                        return;
                    }
                    "Ctrl+=" => {
                        self.zoom_focused(1.1);
                        return;
                    }
                    "Ctrl+-" => {
                        self.zoom_focused(1.0 / 1.1);
                        return;
                    }
                    "Ctrl+0" => {
                        self.zoom_reset();
                        return;
                    }
                    "Ctrl+S" => {
                        self.save_page();
                        return;
                    }
                    _ => {}
                }
                if let Some(action) = self.keymap.resolve(&chord) {
                    self.apply_action(action, &chord);
                    return;
                }
            }
        }
        self.forward_key_to_page(key, repeat);
    }

    fn servo_modifiers(&self) -> Modifiers {
        let mut m = Modifiers::empty();
        if self.modifiers.control_key() {
            m |= Modifiers::CONTROL;
        }
        if self.modifiers.shift_key() {
            m |= Modifiers::SHIFT;
        }
        if self.modifiers.alt_key() {
            m |= Modifiers::ALT;
        }
        if self.modifiers.super_key() {
            m |= Modifiers::META;
        }
        m
    }

    fn servo_key_from_winit(key: &Key) -> Option<(servo::Key, Code)> {
        match key {
            Key::Character(c) => {
                let ch = c.chars().next().unwrap_or('a');
                let lower = ch.to_ascii_lowercase();
                let code = match lower {
                    'a' => Code::KeyA,
                    'b' => Code::KeyB,
                    'c' => Code::KeyC,
                    'd' => Code::KeyD,
                    'e' => Code::KeyE,
                    'f' => Code::KeyF,
                    'g' => Code::KeyG,
                    'h' => Code::KeyH,
                    'i' => Code::KeyI,
                    'j' => Code::KeyJ,
                    'k' => Code::KeyK,
                    'l' => Code::KeyL,
                    'm' => Code::KeyM,
                    'n' => Code::KeyN,
                    'o' => Code::KeyO,
                    'p' => Code::KeyP,
                    'q' => Code::KeyQ,
                    'r' => Code::KeyR,
                    's' => Code::KeyS,
                    't' => Code::KeyT,
                    'u' => Code::KeyU,
                    'v' => Code::KeyV,
                    'w' => Code::KeyW,
                    'x' => Code::KeyX,
                    'y' => Code::KeyY,
                    'z' => Code::KeyZ,
                    '0' => Code::Digit0,
                    '1' => Code::Digit1,
                    '2' => Code::Digit2,
                    '3' => Code::Digit3,
                    '4' => Code::Digit4,
                    '5' => Code::Digit5,
                    '6' => Code::Digit6,
                    '7' => Code::Digit7,
                    '8' => Code::Digit8,
                    '9' => Code::Digit9,
                    ' ' => Code::Space,
                    '-' => Code::Minus,
                    '=' => Code::Equal,
                    '.' => Code::Period,
                    ',' => Code::Comma,
                    '/' => Code::Slash,
                    _ => Code::Unidentified,
                };
                Some((servo::Key::Character(c.to_string()), code))
            }
            Key::Named(n) => {
                let (sk, code) = match n {
                    NamedKey::Enter => (servo::NamedKey::Enter, Code::Enter),
                    NamedKey::Tab => (servo::NamedKey::Tab, Code::Tab),
                    NamedKey::Escape => (servo::NamedKey::Escape, Code::Escape),
                    NamedKey::Backspace => (servo::NamedKey::Backspace, Code::Backspace),
                    NamedKey::Delete => (servo::NamedKey::Delete, Code::Delete),
                    NamedKey::ArrowUp => (servo::NamedKey::ArrowUp, Code::ArrowUp),
                    NamedKey::ArrowDown => (servo::NamedKey::ArrowDown, Code::ArrowDown),
                    NamedKey::ArrowLeft => (servo::NamedKey::ArrowLeft, Code::ArrowLeft),
                    NamedKey::ArrowRight => (servo::NamedKey::ArrowRight, Code::ArrowRight),
                    NamedKey::Home => (servo::NamedKey::Home, Code::Home),
                    NamedKey::End => (servo::NamedKey::End, Code::End),
                    NamedKey::PageUp => (servo::NamedKey::PageUp, Code::PageUp),
                    NamedKey::PageDown => (servo::NamedKey::PageDown, Code::PageDown),
                    NamedKey::Space => {
                        return Some((servo::Key::Character(" ".to_string()), Code::Space));
                    }
                    _ => return None,
                };
                Some((servo::Key::Named(sk), code))
            }
            _ => None,
        }
    }

    fn forward_key_to_page(&mut self, key: Key, repeat: bool) {
        let Some((servo_key, code)) = Self::servo_key_from_winit(&key) else {
            return;
        };
        let mods = self.servo_modifiers();
        let focused = self.focused_pane();
        let Some(view) = self.views.iter().find(|v| v.pane == focused) else {
            return;
        };
        let down = KeyboardEvent::new_without_event(
            KeyState::Down,
            servo_key.clone(),
            code,
            Location::Standard,
            mods,
            repeat,
            false,
        );
        view.webview.notify_input_event(InputEvent::Keyboard(down));
        let up = KeyboardEvent::new_without_event(
            KeyState::Up,
            servo_key,
            code,
            Location::Standard,
            mods,
            false,
            false,
        );
        view.webview.notify_input_event(InputEvent::Keyboard(up));
    }

    fn pane_at_canvas(&self, cx: f64, cy: f64) -> Option<(PaneId, f64, f64, Rect)> {
        for (pane, rect) in self.session.layout() {
            if rect.contains(cx, cy) {
                let t = PaneTransform::new(rect, 1.0, (0.0, 0.0), 1.0);
                let (dx, dy) = t.window_to_device(cx, cy);
                return Some((pane, dx, dy, rect));
            }
        }
        None
    }

    fn canvas_coords(&self, px: f64, py: f64) -> (f64, f64) {
        let (ww, wh) = self
            .presenter
            .as_ref()
            .map(|p| p.size())
            .unwrap_or((self.canvas_w as i32, self.canvas_h as i32));
        (
            px * self.canvas_w as f64 / ww.max(1) as f64,
            py * self.canvas_h as f64 / wh.max(1) as f64,
        )
    }

    fn focus_pane(&mut self, pane: PaneId, why: &str) {
        if pane == self.focused_pane() {
            return;
        }
        self.session.focus(pane);
        self.sync_views();
        log(&format!(
            "focus pane={} via={why} panes={} views={}",
            pane.0,
            self.session.panes.len(),
            self.views.len()
        ));
    }

    fn handle_cursor_moved(&mut self, px: f64, py: f64) {
        let (cx, cy) = self.canvas_coords(px, py);
        let hit = self.pane_at_canvas(cx, cy);
        let new_pane = hit.map(|(p, _, _, _)| p);
        if let Some((pane, dx, dy, _)) = hit {
            if let Some(view) = self.views.iter().find(|v| v.pane == pane) {
                view.webview
                    .notify_input_event(InputEvent::MouseMove(MouseMoveEvent::new(
                        WebViewPoint::Device(DevicePoint::new(dx as f32, dy as f32)),
                    )));
            }
        }
        if new_pane != self.hover_pane {
            if let Some(old) = self.hover_pane {
                if let Some(view) = self.views.iter().find(|v| v.pane == old) {
                    view.webview
                        .notify_input_event(InputEvent::MouseLeftViewport(
                            servo::MouseLeftViewportEvent::default(),
                        ));
                }
            }
            self.hover_pane = new_pane;
            self.ui_dirty = true;
        }
    }

    fn handle_mouse_button(&mut self, state: ElementState, button: WinitMouseButton) {
        if self.overlay.is_some() {
            if state == ElementState::Pressed {
                self.on_overlay_click(button);
            }
            self.ui_dirty = true;
            return;
        }
        if self.context_menu.is_some() {
            if state == ElementState::Pressed {
                if button == WinitMouseButton::Left {
                    if let Some(pos) = self.cursor {
                        let (cx, cy) = self.canvas_coords(pos.0, pos.1);
                        let rects = self.context_menu_rects();
                        let hit = rects.iter().position(|&(x, y, w, h)| {
                            cx >= x as f64
                                && cx < (x + w) as f64
                                && cy >= y as f64
                                && cy < (y + h) as f64
                        });
                        match hit {
                            Some(i) => {
                                let entry = self
                                    .context_menu
                                    .as_ref()
                                    .and_then(|m| m.items.get(i))
                                    .cloned();
                                if let Some(e) = entry {
                                    if e.enabled {
                                        self.resolve_context_menu(Some(e.action));
                                    }
                                }
                            }
                            None => self.resolve_context_menu(None),
                        }
                    }
                } else {
                    self.resolve_context_menu(None);
                }
            }
            self.ui_dirty = true;
            return;
        }
        let Some(pos) = self.cursor else {
            return;
        };
        self.ui_dirty = true;
        let (cx, cy) = self.canvas_coords(pos.0, pos.1);
        let Some((pane, dx, dy, _)) = self.pane_at_canvas(cx, cy) else {
            return;
        };
        if state == ElementState::Pressed {
            self.focus_pane(pane, "click");
        }
        let button = match button {
            WinitMouseButton::Left => MouseButton::Primary,
            WinitMouseButton::Right => MouseButton::Secondary,
            WinitMouseButton::Middle => MouseButton::Auxiliary,
            _ => return,
        };
        let action = if state == ElementState::Pressed {
            MouseButtonAction::Down
        } else {
            MouseButtonAction::Up
        };
        let point = WebViewPoint::Device(DevicePoint::new(dx as f32, dy as f32));
        if let Some(view) = self.views.iter().find(|v| v.pane == pane) {
            view.webview
                .notify_input_event(InputEvent::MouseMove(MouseMoveEvent::new(point)));
            view.webview
                .notify_input_event(InputEvent::MouseButton(MouseButtonEvent::new(
                    action, button, point,
                )));
        }
        log(&format!(
            "mouse button={button:?} action={action:?} pane={} x={dx:.0} y={dy:.0}",
            pane.0
        ));
    }

    fn handle_mouse_wheel(&mut self, delta: MouseScrollDelta) {
        let Some(pos) = self.cursor else {
            return;
        };
        self.ui_dirty = true;
        let (cx, cy) = self.canvas_coords(pos.0, pos.1);
        let Some((pane, dx, dy, _)) = self.pane_at_canvas(cx, cy) else {
            return;
        };
        let (wx, wy, mode) = match delta {
            MouseScrollDelta::LineDelta(x, y) => {
                ((x * 76.0) as f64, (y * 76.0) as f64, WheelMode::DeltaLine)
            }
            MouseScrollDelta::PixelDelta(p) => (p.x, p.y, WheelMode::DeltaPixel),
        };
        let point = WebViewPoint::Device(DevicePoint::new(dx as f32, dy as f32));
        let wheel = WheelEvent::new(
            WheelDelta {
                x: wx,
                y: wy,
                z: 0.0,
                mode,
            },
            point,
            self.servo_modifiers(),
        );
        if let Some(view) = self.views.iter().find(|v| v.pane == pane) {
            view.webview.notify_input_event(InputEvent::Wheel(wheel));
        }
        log(&format!(
            "mouse wheel dy={wy:.0} mode={mode:?} pane={} x={dx:.0} y={dy:.0}",
            pane.0
        ));
    }

    fn sync_ime_allowed(&mut self) {
        let want = self.overlay.is_none();
        if self.ime_allowed == want {
            return;
        }
        self.ime_allowed = want;
        if let Some(w) = &self.window {
            let _ = w.set_ime_allowed(want);
            log(&format!("ime allowed={want}"));
        }
    }

    fn overlay_ime_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let Some(overlay) = self.overlay.as_mut() else {
            return;
        };
        match overlay {
            Overlay::File(f) => f.input.push_str(text),
            Overlay::Dialog(d) if matches!(d.dialog.kind, widgets::DialogKind::Prompt) => {
                for x in text.chars() {
                    d.dialog.type_char(x);
                }
            }
            Overlay::Color(c) => {
                let ch = text.trim_start_matches('#');
                if !ch.is_empty() && ch.chars().all(|x| x.is_ascii_hexdigit()) {
                    if !c.typing {
                        c.picker.value.clear();
                        c.typing = true;
                    }
                    for x in ch.chars() {
                        if c.picker.value.len() < 7 {
                            c.picker.value.push(x);
                        }
                    }
                }
            }
            _ => {}
        }
        self.ui_dirty = true;
    }

    fn handle_ime(&mut self, ime: Ime) {
        self.ui_dirty = true;
        if self.overlay.is_some() {
            match ime {
                Ime::Preedit(text, cursor) => {
                    self.ime_preedit = text;
                    log(&format!(
                        "ime preedit overlay text={:?} cursor={cursor:?}",
                        self.ime_preedit
                    ));
                }
                Ime::Commit(text) => {
                    log(&format!("ime commit overlay text={text:?}"));
                    self.overlay_ime_text(&text);
                    self.ime_preedit.clear();
                }
                Ime::Enabled => log("ime enabled"),
                Ime::Disabled => {
                    self.ime_preedit.clear();
                    log("ime disabled");
                }
            }
            return;
        }
        let focused = self.focused_pane();
        match ime {
            Ime::Preedit(text, cursor) => match self.mode {
                InputMode::Normal => {
                    if let Some((state, data)) = ime_composition(&self.ime_preedit, &text) {
                        if let Some(view) = self.views.iter().find(|v| v.pane == focused) {
                            view.webview.notify_input_event(InputEvent::Ime(
                                ImeEvent::Composition(CompositionEvent { state, data }),
                            ));
                        }
                        log(&format!(
                            "ime preedit state={state:?} text={text:?} cursor={cursor:?} pane={}",
                            focused.0
                        ));
                    }
                    self.ime_preedit = text;
                }
                _ => {
                    self.ime_preedit = text;
                    log(&format!(
                        "ime preedit ui text={:?} cursor={cursor:?}",
                        self.ime_preedit
                    ));
                }
            },
            Ime::Commit(text) => {
                if matches!(self.mode, InputMode::Normal) {
                    if let Some(view) = self.views.iter().find(|v| v.pane == focused) {
                        view.webview
                            .notify_input_event(InputEvent::Ime(ImeEvent::Commit(text.clone())));
                    }
                    log(&format!("ime commit text={text:?} pane={}", focused.0));
                } else {
                    let mode_name = match &self.mode {
                        InputMode::Address(_) => "address",
                        InputMode::Find(_) => "find",
                        InputMode::Palette => "palette",
                        InputMode::History(_) => "history",
                        InputMode::Bookmarks(_) => "bookmarks",
                        InputMode::Graph(_) => "graph",
                        InputMode::Normal => "normal",
                    };
                    log(&format!("ime commit ui mode={mode_name} text={text:?}"));
                    self.insert_ui_text(&text);
                }
                self.ime_preedit.clear();
            }
            Ime::Enabled => log("ime enabled"),
            Ime::Disabled => {
                if let Some(view) = self.views.iter().find(|v| v.pane == focused) {
                    view.webview
                        .notify_input_event(InputEvent::Ime(ImeEvent::Dismissed));
                }
                self.ime_preedit.clear();
                log("ime disabled");
            }
        }
    }

    fn insert_ui_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        match &mut self.mode {
            InputMode::Address(q) => q.push_str(text),
            InputMode::Find(q) => q.push_str(text),
            InputMode::History(q) | InputMode::Bookmarks(q) | InputMode::Graph(q) => {
                q.push_str(text)
            }
            InputMode::Palette => {
                let mut q = self.session.palette.query().to_string();
                q.push_str(text);
                self.session.palette.set_query(&q);
            }
            InputMode::Normal => return,
        }
        self.ui_dirty = true;
        self.refresh_title();
    }

    fn ui_text_copy(&mut self, cut: bool) {
        let text = match &mut self.mode {
            InputMode::Address(q) => {
                let t = q.clone();
                if cut {
                    q.clear();
                }
                t
            }
            InputMode::Find(q) => {
                let t = q.clone();
                if cut {
                    q.clear();
                }
                t
            }
            InputMode::History(q) | InputMode::Bookmarks(q) | InputMode::Graph(q) => {
                let t = q.clone();
                if cut {
                    q.clear();
                }
                t
            }
            InputMode::Palette => {
                let t = self.session.palette.query().to_string();
                if cut {
                    self.session.palette.set_query("");
                }
                t
            }
            InputMode::Normal => return,
        };
        self.clipboard.write_text(&text);
        log(&format!(
            "ui clipboard {} text_len={}",
            if cut { "cut" } else { "copy" },
            text.chars().count()
        ));
        self.ui_dirty = true;
        self.refresh_title();
    }

    fn resolve_context_menu(&mut self, choice: Option<ContextMenuAction>) {
        if let Some(state) = self.context_menu.take() {
            if let Some(menu) = state.menu {
                match choice {
                    Some(action) => {
                        log(&format!(
                            "context menu select pane={} action={action:?}",
                            state.pane.0
                        ));
                        menu.select(action);
                    }
                    None => {
                        log(&format!("context menu dismiss pane={}", state.pane.0));
                        menu.dismiss();
                    }
                }
            }
            self.ui_dirty = true;
        }
    }

    fn context_menu_rects(&self) -> Vec<(i32, i32, i32, i32)> {
        let Some(menu) = &self.context_menu else {
            return Vec::new();
        };
        let s = self.ui_scale as f32;
        let w = (220.0 * s) as i32;
        let row_h = (22.0 * s) as i32;
        let total_h = row_h * menu.items.len() as i32;
        let x = menu.x.clamp(0, (self.canvas_w as i32 - w).max(0));
        let y = menu.y.clamp(0, (self.canvas_h as i32 - total_h).max(0));
        (0..menu.items.len())
            .map(|i| (x, y + row_h * i as i32, w, row_h))
            .collect()
    }

    fn pane_origin(&self, pane: PaneId) -> (i32, i32) {
        self.session
            .layout()
            .into_iter()
            .find(|(p, _)| *p == pane)
            .map(|(_, r)| (r.x.round() as i32, r.y.round() as i32))
            .unwrap_or((0, 0))
    }

    fn poll_controls(&mut self, _focused: PaneId) {
        let mut new_select = None;
        let mut new_color = None;
        let mut new_file = None;
        let mut new_dialog = None;
        let mut new_tooltip = None;
        let mut hidden: Vec<EmbedderControlId> = Vec::new();
        let mut downloads: Vec<(PaneId, ServoSimpleDialog, String)> = Vec::new();
        for view in &self.views {
            let mut c = view.delegate.controls.borrow_mut();
            hidden.append(&mut c.hidden);
            while let Some((_id, dialog, message)) = c.downloads.pop() {
                downloads.push((view.pane, dialog, message));
            }
            if new_select.is_none() {
                if let Some(s) = c.select.take() {
                    new_select = Some((view.pane, s));
                }
            }
            if new_color.is_none() {
                if let Some(s) = c.color.take() {
                    new_color = Some((view.pane, s));
                }
            }
            if new_file.is_none() {
                if let Some(s) = c.file.take() {
                    new_file = Some((view.pane, s));
                }
            }
            if new_dialog.is_none() {
                if let Some(s) = c.dialog.take() {
                    new_dialog = Some((view.pane, s));
                }
            }
            if new_tooltip.is_none() {
                if let Some(s) = c.tooltip.take() {
                    new_tooltip = Some((view.pane, s));
                }
            }
        }
        for (pane, dialog, message) in downloads {
            self.handle_download(pane, &message);
            dialog.dismiss();
        }
        for id in hidden {
            let overlay_hit = self
                .overlay
                .as_ref()
                .map(|o| (o.control_id() == id, o.pane()))
                .filter(|(hit, _)| *hit);
            if let Some((_, pane)) = overlay_hit {
                self.overlay = None;
                log(&format!("overlay hidden pane={} id={id:?}", pane.0));
                self.ui_dirty = true;
            }
            let tt_hit = self.tooltip.as_ref().filter(|t| t.id == id).map(|t| t.pane);
            if let Some(pane) = tt_hit {
                self.tooltip = None;
                log(&format!("tooltip hide pane={}", pane.0));
                self.ui_dirty = true;
            }
        }
        if let Some((pane, select)) = new_select {
            self.open_select_overlay(pane, select);
        }
        if let Some((pane, picker)) = new_color {
            self.open_color_overlay(pane, picker);
        }
        if let Some((pane, picker)) = new_file {
            self.open_file_overlay(pane, picker);
        }
        if let Some((pane, (id, dialog))) = new_dialog {
            self.open_dialog_overlay(pane, id, dialog);
        }
        if let Some((pane, tooltip)) = new_tooltip {
            let (ax, ay) = self
                .cursor
                .map(|(px, py)| self.canvas_coords(px, py))
                .unwrap_or((self.canvas_w as f64 / 2.0, self.canvas_h as f64 / 2.0));
            let widget = widgets::Tooltip::show(&tooltip.text, Rect::new(ax, ay + 18.0, 1.0, 1.0));
            log(&format!(
                "tooltip show pane={} text={:?} x={} y={}",
                pane.0,
                tooltip.text,
                ax.round() as i32,
                (ay + 18.0).round() as i32
            ));
            self.tooltip = Some(TooltipState {
                pane,
                id: tooltip.id,
                tooltip: widget,
            });
            self.ui_dirty = true;
        }
    }

    fn open_select_overlay(&mut self, pane: PaneId, control: SelectElement) {
        if self.overlay.is_some() {
            self.dismiss_overlay("replaced");
        }
        let options = flatten_select_options(control.options());
        let selected_ids = control.selected_options();
        let selected = selected_ids
            .iter()
            .find_map(|id| options.iter().position(|o| o.value == id.to_string()))
            .unwrap_or(0);
        let pos = control.position();
        let (ox, oy) = self.pane_origin(pane);
        let anchor = Rect::new(
            (ox + pos.min.x) as f64,
            (oy + pos.min.y) as f64,
            pos.width() as f64,
            pos.height() as f64,
        );
        let labels: Vec<&str> = options.iter().map(|o| o.label.as_str()).collect();
        let multi = control.allow_select_multiple();
        let multi_selected: Vec<usize> = options
            .iter()
            .enumerate()
            .filter(|(_, o)| {
                o.value
                    .parse::<usize>()
                    .map(|id| selected_ids.contains(&id))
                    .unwrap_or(false)
            })
            .map(|(i, _)| i)
            .collect();
        log(&format!(
            "select open pane={} options={} selected={} multiple={} labels={:?}",
            pane.0,
            options.len(),
            selected,
            multi,
            labels
        ));
        let popup = widgets::SelectPopup::open(anchor, options, selected);
        self.overlay = Some(Overlay::Select(SelectOverlay {
            pane,
            control,
            popup,
            multi,
            multi_selected,
        }));
        self.ui_dirty = true;
    }

    fn open_color_overlay(&mut self, pane: PaneId, control: ServoColorPicker) {
        if self.overlay.is_some() {
            self.dismiss_overlay("replaced");
        }
        let pos = control.position();
        let (ox, oy) = self.pane_origin(pane);
        let anchor = Rect::new(
            (ox + pos.min.x) as f64,
            (oy + pos.min.y) as f64,
            pos.width() as f64,
            pos.height() as f64,
        );
        let initial = control
            .current_color()
            .map(hex_from_rgb)
            .unwrap_or_else(|| "#000000".to_string());
        let picker = widgets::ColorPicker::open(anchor, &initial);
        log(&format!(
            "color picker open pane={} value={} x={} y={}",
            pane.0,
            picker.value,
            anchor.x.round() as i32,
            anchor.y.round() as i32
        ));
        self.overlay = Some(Overlay::Color(ColorOverlay {
            pane,
            control,
            picker,
            typing: false,
        }));
        self.ui_dirty = true;
    }

    fn open_file_overlay(&mut self, pane: PaneId, control: ServoFilePicker) {
        if self.overlay.is_some() {
            self.dismiss_overlay("replaced");
        }
        let multiple = control.allow_select_multiple();
        let directory = control.select_directory();
        let filters: Vec<String> = control
            .filter_patterns()
            .iter()
            .map(|f| f.0.clone())
            .collect();
        let picker = widgets::FilePicker::open(multiple, directory);
        log(&format!(
            "file picker open pane={} multiple={} directory={} filters={:?}",
            pane.0, multiple, directory, filters
        ));
        self.overlay = Some(Overlay::File(FileOverlay {
            pane,
            control,
            picker,
            input: String::new(),
            multiple,
            directory,
        }));
        self.ui_dirty = true;
    }

    fn open_dialog_overlay(
        &mut self,
        pane: PaneId,
        id: EmbedderControlId,
        control: ServoSimpleDialog,
    ) {
        if self.overlay.is_some() {
            self.dismiss_overlay("replaced");
        }
        let message = control.message().to_string();
        let dialog = match &control {
            ServoSimpleDialog::Alert(_) => widgets::SimpleDialog::alert(&message),
            ServoSimpleDialog::Confirm(_) => widgets::SimpleDialog::confirm(&message),
            ServoSimpleDialog::Prompt(prompt) => {
                widgets::SimpleDialog::prompt(&message, prompt.current_value())
            }
        };
        let kind = match &control {
            ServoSimpleDialog::Alert(_) => "Alert",
            ServoSimpleDialog::Confirm(_) => "Confirm",
            ServoSimpleDialog::Prompt(_) => "Prompt",
        };
        log(&format!(
            "dialog open pane={} kind={} message={:?} input={:?}",
            pane.0, kind, message, dialog.input
        ));
        self.overlay = Some(Overlay::Dialog(DialogOverlay {
            pane,
            id,
            control,
            dialog,
        }));
        self.ui_dirty = true;
    }

    fn dismiss_overlay(&mut self, why: &str) {
        let Some(overlay) = self.overlay.take() else {
            return;
        };
        match overlay {
            Overlay::Select(sel) => {
                log(&format!("select dismiss pane={} reason={why}", sel.pane.0));
            }
            Overlay::Color(mut c) => {
                c.picker.cancel();
                log(&format!(
                    "color picker dismiss pane={} reason={why}",
                    c.pane.0
                ));
                c.control.select(None);
                c.control.submit();
            }
            Overlay::Dialog(d) => {
                let kind = match &d.control {
                    ServoSimpleDialog::Alert(_) => "Alert",
                    ServoSimpleDialog::Confirm(_) => "Confirm",
                    ServoSimpleDialog::Prompt(_) => "Prompt",
                };
                log(&format!(
                    "dialog dismiss pane={} kind={kind} reason={why}",
                    d.pane.0
                ));
                d.control.dismiss();
            }
            Overlay::File(f) => {
                log(&format!(
                    "file picker dismiss pane={} reason={why}",
                    f.pane.0
                ));
                f.control.dismiss();
            }
        }
        self.ui_dirty = true;
    }

    fn select_row_rects(&self, sel: &SelectOverlay) -> Vec<(i32, i32, i32, i32)> {
        let s = self.ui_scale as f32;
        let row_h = (20.0 * s) as i32;
        let w = ((200.0 * s).max(sel.popup.anchor.w as f32) as i32)
            .min(self.canvas_w as i32)
            .max(40);
        let total_h = row_h * sel.popup.options.len() as i32;
        let x = (sel.popup.anchor.x.round() as i32).clamp(0, (self.canvas_w as i32 - w).max(0));
        let y = ((sel.popup.anchor.y + sel.popup.anchor.h).round() as i32)
            .clamp(0, (self.canvas_h as i32 - total_h).max(0));
        (0..sel.popup.options.len())
            .map(|i| (x, y + row_h * i as i32, w, row_h))
            .collect()
    }

    fn color_panel_rect(&self, c: &ColorOverlay) -> (i32, i32, i32, i32) {
        let s = self.ui_scale as f32;
        let cell = (22.0 * s) as i32;
        let pad = (6.0 * s) as i32;
        let w = pad * 2 + cell * 8;
        let h = pad * 2 + (18.0 * s) as i32 + cell * 2 + (18.0 * s) as i32 + (22.0 * s) as i32;
        let x = ((c.picker.anchor.x + c.picker.anchor.w).round() as i32 + 2)
            .clamp(0, (self.canvas_w as i32 - w).max(0));
        let y = (c.picker.anchor.y.round() as i32).clamp(0, (self.canvas_h as i32 - h).max(0));
        (x, y, w, h)
    }

    fn color_swatch_rects(&self, c: &ColorOverlay) -> Vec<(i32, i32, i32, i32)> {
        let s = self.ui_scale as f32;
        let (px, py, _, _) = self.color_panel_rect(c);
        let cell = (22.0 * s) as i32;
        let pad = (6.0 * s) as i32;
        let top = py + pad + (18.0 * s) as i32;
        (0..COLOR_PALETTE.len())
            .map(|i| {
                let col = i % 8;
                let row = i / 8;
                (
                    px + pad + cell * col as i32,
                    top + cell * row as i32,
                    cell - 2,
                    cell - 2,
                )
            })
            .collect()
    }

    fn color_button_rects(&self, c: &ColorOverlay) -> Vec<(&'static str, (i32, i32, i32, i32))> {
        let s = self.ui_scale as f32;
        let (px, py, pw, ph) = self.color_panel_rect(c);
        let bw = (52.0 * s) as i32;
        let bh = (18.0 * s) as i32;
        let y = py + ph - bh - (6.0 * s) as i32;
        vec![
            ("Select", (px + pw - bw * 2 - (12.0 * s) as i32, y, bw, bh)),
            ("Dismiss", (px + pw - bw - (6.0 * s) as i32, y, bw, bh)),
        ]
    }

    fn dialog_rect(&self, _d: &DialogOverlay) -> (i32, i32, i32, i32) {
        let s = self.ui_scale as f32;
        let w = (380.0 * s) as i32;
        let h = (110.0 * s) as i32;
        let x = ((self.canvas_w as i32 - w) / 2).max(0);
        let y = ((self.canvas_h as i32 - h) / 2).max(0);
        (x, y, w, h)
    }

    fn dialog_button_rects(&self, d: &DialogOverlay) -> Vec<(&'static str, (i32, i32, i32, i32))> {
        let s = self.ui_scale as f32;
        let (x, y, w, h) = self.dialog_rect(d);
        let bw = (64.0 * s) as i32;
        let bh = (22.0 * s) as i32;
        let by = y + h - bh - (10.0 * s) as i32;
        match d.dialog.kind {
            widgets::DialogKind::Alert => {
                vec![("OK", (x + w - bw - (10.0 * s) as i32, by, bw, bh))]
            }
            _ => vec![
                ("Cancel", (x + w - bw * 2 - (16.0 * s) as i32, by, bw, bh)),
                ("OK", (x + w - bw - (10.0 * s) as i32, by, bw, bh)),
            ],
        }
    }

    fn file_rect(&self) -> (i32, i32, i32, i32) {
        let s = self.ui_scale as f32;
        let w = (420.0 * s) as i32;
        let h = (96.0 * s) as i32;
        let x = ((self.canvas_w as i32 - w) / 2).max(0);
        let y = ((self.canvas_h as i32 - h) / 2).max(0);
        (x, y, w, h)
    }

    fn on_overlay_key(&mut self, key: Key) {
        let Some(overlay) = self.overlay.take() else {
            return;
        };
        self.ui_dirty = true;
        let mut keep: Option<Overlay> = None;
        match overlay {
            Overlay::Select(mut sel) => {
                let mut submit: Option<(Vec<usize>, String)> = None;
                let mut dismiss = false;
                match &key {
                    Key::Named(NamedKey::ArrowDown) => sel.popup.move_highlight(1),
                    Key::Named(NamedKey::ArrowUp) => sel.popup.move_highlight(-1),
                    Key::Named(NamedKey::Space) if sel.multi => {
                        let i = sel.popup.highlighted;
                        if sel
                            .popup
                            .options
                            .get(i)
                            .map(|o| !o.disabled)
                            .unwrap_or(false)
                        {
                            if let Some(pos) = sel.multi_selected.iter().position(|v| *v == i) {
                                sel.multi_selected.remove(pos);
                            } else {
                                sel.multi_selected.push(i);
                            }
                            sel.multi_selected.sort_unstable();
                        }
                    }
                    Key::Named(NamedKey::Enter) => {
                        if sel.multi {
                            let indices = if sel.multi_selected.is_empty() {
                                vec![sel.popup.highlighted]
                            } else {
                                sel.multi_selected.clone()
                            };
                            let ids: Vec<usize> = indices
                                .iter()
                                .filter_map(|i| sel.popup.options.get(*i))
                                .filter_map(|o| o.value.parse::<usize>().ok())
                                .collect();
                            let labels: Vec<String> = indices
                                .iter()
                                .filter_map(|i| sel.popup.options.get(*i))
                                .map(|o| o.label.clone())
                                .collect();
                            submit = Some((
                                ids,
                                format!("multiple=true count={} labels={:?}", labels.len(), labels),
                            ));
                        } else if let Some(idx) = sel.popup.confirm() {
                            if let Some(opt) = sel.popup.options.get(idx) {
                                let id = opt.value.parse::<usize>().unwrap_or(idx);
                                submit =
                                    Some((vec![id], format!("index={idx} label={:?}", opt.label)));
                            }
                        }
                    }
                    Key::Named(NamedKey::Escape) => {
                        sel.popup.cancel();
                        dismiss = true;
                    }
                    _ => {}
                }
                if let Some((ids, detail)) = submit {
                    log(&format!(
                        "select submit pane={} ids={:?} {detail}",
                        sel.pane.0, ids
                    ));
                    sel.control.select(ids);
                    sel.control.submit();
                } else if dismiss {
                    log(&format!("select dismiss pane={}", sel.pane.0));
                } else {
                    keep = Some(Overlay::Select(sel));
                }
            }
            Overlay::Color(mut c) => {
                let mut confirm = false;
                let mut dismiss = false;
                match &key {
                    Key::Named(NamedKey::ArrowLeft) => {
                        let idx = palette_index(&c.picker.value).unwrap_or(0);
                        let next = (idx + COLOR_PALETTE.len() - 1) % COLOR_PALETTE.len();
                        let _ = c.picker.set_value(COLOR_PALETTE[next].0);
                        c.typing = false;
                    }
                    Key::Named(NamedKey::ArrowRight) => {
                        let idx = palette_index(&c.picker.value).unwrap_or(0);
                        let next = (idx + 1) % COLOR_PALETTE.len();
                        let _ = c.picker.set_value(COLOR_PALETTE[next].0);
                        c.typing = false;
                    }
                    Key::Named(NamedKey::ArrowUp) => {
                        let idx = palette_index(&c.picker.value).unwrap_or(0);
                        let next = (idx + COLOR_PALETTE.len() - 8) % COLOR_PALETTE.len();
                        let _ = c.picker.set_value(COLOR_PALETTE[next].0);
                        c.typing = false;
                    }
                    Key::Named(NamedKey::ArrowDown) => {
                        let idx = palette_index(&c.picker.value).unwrap_or(0);
                        let next = (idx + 8) % COLOR_PALETTE.len();
                        let _ = c.picker.set_value(COLOR_PALETTE[next].0);
                        c.typing = false;
                    }
                    Key::Named(NamedKey::Enter) => confirm = true,
                    Key::Named(NamedKey::Escape) => dismiss = true,
                    Key::Named(NamedKey::Backspace) if c.typing => {
                        let mut v = c.picker.value.clone();
                        v.pop();
                        if v.is_empty() || v == "#" {
                            v = "#".to_string();
                        }
                        c.picker.value = v;
                    }
                    Key::Character(ch)
                        if !self.modifiers.control_key() && !self.modifiers.alt_key() =>
                    {
                        let ch = ch.as_str();
                        if !ch.is_empty() && ch.chars().all(|x| x.is_ascii_hexdigit() || x == '#') {
                            if !c.typing {
                                c.picker.value.clear();
                                c.typing = true;
                            }
                            for x in ch.chars() {
                                if c.picker.value.len() < 7 {
                                    c.picker.value.push(x);
                                }
                            }
                        }
                    }
                    _ => {}
                }
                if confirm {
                    match rgb_from_hex(&c.picker.value) {
                        Some(rgb) => {
                            let hex = hex_from_rgb(rgb);
                            let _ = c.picker.set_value(&hex);
                            let _ = c.picker.confirm();
                            log(&format!(
                                "color picker submit pane={} value={} rgb=({},{},{})",
                                c.pane.0, hex, rgb.red, rgb.green, rgb.blue
                            ));
                            c.control.select(Some(rgb));
                            c.control.submit();
                        }
                        None => {
                            log(&format!(
                                "color picker invalid value={:?} pane={}",
                                c.picker.value, c.pane.0
                            ));
                            keep = Some(Overlay::Color(c));
                        }
                    }
                } else if dismiss {
                    c.picker.cancel();
                    log(&format!("color picker dismiss pane={}", c.pane.0));
                    c.control.select(None);
                    c.control.submit();
                } else {
                    keep = Some(Overlay::Color(c));
                }
            }
            Overlay::Dialog(mut d) => {
                let kind = match d.dialog.kind {
                    widgets::DialogKind::Alert => "Alert",
                    widgets::DialogKind::Confirm => "Confirm",
                    widgets::DialogKind::Prompt => "Prompt",
                };
                match &key {
                    Key::Named(NamedKey::Enter) => {
                        let value = d.dialog.input.clone();
                        let _ = d.dialog.accept();
                        if let ServoSimpleDialog::Prompt(prompt) = &mut d.control {
                            prompt.set_current_value(&value);
                        }
                        log(&format!(
                            "dialog confirm pane={} kind={kind} value={:?}",
                            d.pane.0, value
                        ));
                        d.control.confirm();
                    }
                    Key::Named(NamedKey::Escape) => {
                        let _ = d.dialog.dismiss();
                        log(&format!("dialog dismiss pane={} kind={kind}", d.pane.0));
                        d.control.dismiss();
                    }
                    Key::Character(ch)
                        if matches!(d.dialog.kind, widgets::DialogKind::Prompt)
                            && !self.modifiers.control_key()
                            && !self.modifiers.alt_key() =>
                    {
                        for x in ch.as_str().chars() {
                            d.dialog.type_char(x);
                        }
                        keep = Some(Overlay::Dialog(d));
                    }
                    Key::Named(NamedKey::Backspace)
                        if matches!(d.dialog.kind, widgets::DialogKind::Prompt) =>
                    {
                        d.dialog.backspace();
                        keep = Some(Overlay::Dialog(d));
                    }
                    _ => {
                        keep = Some(Overlay::Dialog(d));
                    }
                }
            }
            Overlay::File(mut f) => match &key {
                Key::Named(NamedKey::Escape) => {
                    let _ = f.picker.cancel();
                    log(&format!("file picker dismiss pane={}", f.pane.0));
                    f.control.dismiss();
                }
                Key::Named(NamedKey::Enter) => {
                    let raw = f.input.trim().to_string();
                    let paths: Vec<PathBuf> = raw
                        .split(';')
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                        .map(PathBuf::from)
                        .collect();
                    if paths.is_empty() {
                        keep = Some(Overlay::File(f));
                    } else {
                        let mut names: Vec<String> = Vec::new();
                        for p in &paths {
                            let s = p.to_string_lossy().to_string();
                            f.picker.select(&s);
                            names.push(s);
                        }
                        log(&format!(
                            "file picker submit pane={} multiple={} directory={} paths={:?}",
                            f.pane.0, f.multiple, f.directory, names
                        ));
                        f.control.select(&paths);
                        f.control.submit();
                    }
                }
                Key::Named(NamedKey::Backspace) => {
                    f.input.pop();
                    keep = Some(Overlay::File(f));
                }
                Key::Character(ch)
                    if !self.modifiers.control_key() && !self.modifiers.alt_key() =>
                {
                    f.input.push_str(ch.as_str());
                    keep = Some(Overlay::File(f));
                }
                _ => {
                    keep = Some(Overlay::File(f));
                }
            },
        }
        self.overlay = keep;
    }

    fn on_overlay_click(&mut self, button: WinitMouseButton) {
        let Some(pos) = self.cursor else {
            return;
        };
        let (cx, cy) = self.canvas_coords(pos.0, pos.1);
        let hit = |r: (i32, i32, i32, i32)| -> bool {
            cx >= r.0 as f64
                && cx < (r.0 + r.2) as f64
                && cy >= r.1 as f64
                && cy < (r.1 + r.3) as f64
        };
        let Some(overlay) = self.overlay.take() else {
            return;
        };
        self.ui_dirty = true;
        let mut keep: Option<Overlay> = None;
        match overlay {
            Overlay::Select(mut sel) => {
                if button == WinitMouseButton::Left {
                    let rows = self.select_row_rects(&sel);
                    let clicked = rows.iter().position(|&r| hit(r));
                    match clicked {
                        Some(i) => {
                            if sel
                                .popup
                                .options
                                .get(i)
                                .map(|o| !o.disabled)
                                .unwrap_or(false)
                            {
                                if sel.multi {
                                    if let Some(pos) =
                                        sel.multi_selected.iter().position(|v| *v == i)
                                    {
                                        sel.multi_selected.remove(pos);
                                    } else {
                                        sel.multi_selected.push(i);
                                        sel.multi_selected.sort_unstable();
                                    }
                                    keep = Some(Overlay::Select(sel));
                                } else {
                                    sel.popup.highlighted = i;
                                    let _ = sel.popup.confirm();
                                    if let Some(opt) = sel.popup.options.get(i) {
                                        let id = opt.value.parse::<usize>().unwrap_or(i);
                                        log(&format!(
                                            "select submit pane={} ids=[{}] index={i} label={:?}",
                                            sel.pane.0, id, opt.label
                                        ));
                                        sel.control.select(vec![id]);
                                        sel.control.submit();
                                    }
                                }
                            } else {
                                keep = Some(Overlay::Select(sel));
                            }
                        }
                        None => {
                            sel.popup.cancel();
                            log(&format!("select dismiss pane={}", sel.pane.0));
                        }
                    }
                } else {
                    sel.popup.cancel();
                    log(&format!("select dismiss pane={}", sel.pane.0));
                }
            }
            Overlay::Color(mut c) => {
                if button == WinitMouseButton::Left {
                    let swatches = self.color_swatch_rects(&c);
                    if let Some(i) = swatches.iter().position(|&r| hit(r)) {
                        let _ = c.picker.set_value(COLOR_PALETTE[i].0);
                        c.typing = false;
                        keep = Some(Overlay::Color(c));
                    } else {
                        let buttons = self.color_button_rects(&c);
                        let clicked = buttons.iter().find(|(_, r)| hit(*r)).map(|(name, _)| *name);
                        match clicked {
                            Some("Select") => {
                                if let Some(rgb) = rgb_from_hex(&c.picker.value) {
                                    let hex = hex_from_rgb(rgb);
                                    let _ = c.picker.set_value(&hex);
                                    let _ = c.picker.confirm();
                                    log(&format!(
                                        "color picker submit pane={} value={} rgb=({},{},{})",
                                        c.pane.0, hex, rgb.red, rgb.green, rgb.blue
                                    ));
                                    c.control.select(Some(rgb));
                                    c.control.submit();
                                } else {
                                    keep = Some(Overlay::Color(c));
                                }
                            }
                            Some("Dismiss") => {
                                c.picker.cancel();
                                log(&format!("color picker dismiss pane={}", c.pane.0));
                                c.control.select(None);
                                c.control.submit();
                            }
                            _ => keep = Some(Overlay::Color(c)),
                        }
                    }
                } else {
                    keep = Some(Overlay::Color(c));
                }
            }
            Overlay::Dialog(mut d) => {
                if button == WinitMouseButton::Left {
                    let buttons = self.dialog_button_rects(&d);
                    let clicked = buttons.iter().find(|(_, r)| hit(*r)).map(|(name, _)| *name);
                    let kind = match d.dialog.kind {
                        widgets::DialogKind::Alert => "Alert",
                        widgets::DialogKind::Confirm => "Confirm",
                        widgets::DialogKind::Prompt => "Prompt",
                    };
                    match clicked {
                        Some("OK") => {
                            let value = d.dialog.input.clone();
                            let _ = d.dialog.accept();
                            if let ServoSimpleDialog::Prompt(prompt) = &mut d.control {
                                prompt.set_current_value(&value);
                            }
                            log(&format!(
                                "dialog confirm pane={} kind={kind} value={:?}",
                                d.pane.0, value
                            ));
                            d.control.confirm();
                        }
                        Some("Cancel") => {
                            let _ = d.dialog.dismiss();
                            log(&format!("dialog dismiss pane={} kind={kind}", d.pane.0));
                            d.control.dismiss();
                        }
                        _ => keep = Some(Overlay::Dialog(d)),
                    }
                } else {
                    keep = Some(Overlay::Dialog(d));
                }
            }
            Overlay::File(f) => {
                keep = Some(Overlay::File(f));
            }
        }
        self.overlay = keep;
    }

    fn sync_controls(&mut self, focused: PaneId) {
        let mut found = None;
        for view in &self.views {
            if let Some(menu) = view.delegate.controls.borrow_mut().menu.take() {
                found = Some((view.pane, menu));
                break;
            }
        }
        if let Some((pane, menu)) = found {
            if self.context_menu.is_some() {
                self.resolve_context_menu(None);
            }
            let items: Vec<MenuEntry> = menu
                .items()
                .iter()
                .filter_map(|item| match item {
                    ContextMenuItem::Item {
                        label,
                        action,
                        enabled,
                    } => Some(MenuEntry {
                        label: label.clone(),
                        action: *action,
                        enabled: *enabled,
                    }),
                    ContextMenuItem::Separator => None,
                })
                .collect();
            let labels: Vec<&str> = items.iter().map(|e| e.label.as_str()).collect();
            let pane_rect = self
                .session
                .layout()
                .into_iter()
                .find(|(p, _)| *p == pane)
                .map(|(_, r)| r);
            let pos = menu.position();
            let (mut x, mut y) = (0, 0);
            if let Some(rect) = pane_rect {
                x = rect.x.round() as i32 + pos.min.x;
                y = rect.y.round() as i32 + pos.min.y;
            }
            let selected = items.iter().position(|e| e.enabled).unwrap_or(0);
            log(&format!(
                "context menu open pane={} items={} labels={:?} x={x} y={y}",
                pane.0,
                items.len(),
                labels
            ));
            self.context_menu = Some(ContextMenuState {
                pane,
                x,
                y,
                items,
                selected,
                menu: Some(menu),
            });
            self.ui_dirty = true;
        }
        self.poll_controls(focused);
        let s = self.ui_scale as f32;
        let desired = match &self.mode {
            InputMode::Normal => {
                let area = self
                    .views
                    .iter()
                    .find(|v| v.pane == focused)
                    .and_then(|v| v.delegate.controls.borrow().ime_area);
                area.map(|(ax, ay, aw, ah)| {
                    let rect = self
                        .session
                        .layout()
                        .into_iter()
                        .find(|(p, _)| *p == focused)
                        .map(|(_, r)| r);
                    let (ox, oy) = rect
                        .map(|r| (r.x.round() as i32, r.y.round() as i32))
                        .unwrap_or((0, 0));
                    (ox + ax, oy + ay, aw, ah)
                })
            }
            _ => Some((
                (8.0 * s) as i32,
                (6.0 * s) as i32,
                (400.0 * s) as i32,
                (20.0 * s) as i32,
            )),
        };
        if desired != self.ime_area_last {
            if let Some(w) = &self.window {
                match desired {
                    Some((x, y, wd, ht)) => {
                        w.set_ime_cursor_area(
                            PhysicalPosition::new(x, y),
                            PhysicalSize::new(wd.max(1) as u32, ht.max(1) as u32),
                        );
                        log(&format!(
                            "ime cursor area x={x} y={y} w={} h={}",
                            wd.max(1),
                            ht.max(1)
                        ));
                    }
                    None => log("ime cursor area cleared"),
                }
            }
            self.ime_area_last = desired;
            self.ui_dirty = true;
        }
    }

    fn on_text_key(&mut self, key: Key, _repeat: bool) {
        let mode = std::mem::replace(&mut self.mode, InputMode::Normal);
        match mode {
            InputMode::Address(mut q) => {
                let suggestions = address_suggestions(&self.history, &self.bookmarks, &q);
                match &key {
                    Key::Named(NamedKey::Escape) => {
                        self.mode = InputMode::Normal;
                        log("address cancel");
                        self.refresh_title();
                        return;
                    }
                    Key::Named(NamedKey::Enter) => {
                        let picked = suggestions.get(self.panel_selected).cloned();
                        self.refresh_title();
                        match picked {
                            Some(sug) => {
                                log(&format!(
                                    "address select url={} source={} index={}",
                                    sug.url, sug.source, self.panel_selected
                                ));
                                self.navigate(&sug.url);
                            }
                            None => {
                                log(&format!("address submit raw={q:?}"));
                                if !q.trim().is_empty() {
                                    self.navigate(&q);
                                }
                            }
                        }
                        return;
                    }
                    Key::Named(NamedKey::ArrowDown) => {
                        if !suggestions.is_empty() {
                            self.panel_selected = if self.panel_selected == usize::MAX {
                                0
                            } else {
                                (self.panel_selected + 1) % suggestions.len()
                            };
                        }
                    }
                    Key::Named(NamedKey::ArrowUp) => {
                        if !suggestions.is_empty() {
                            self.panel_selected = if self.panel_selected == usize::MAX {
                                suggestions.len() - 1
                            } else {
                                (self.panel_selected + suggestions.len() - 1) % suggestions.len()
                            };
                        }
                    }
                    Key::Named(NamedKey::Backspace) => {
                        q.pop();
                        self.panel_selected = usize::MAX;
                    }
                    Key::Character(c)
                        if !self.modifiers.control_key() && !self.modifiers.alt_key() =>
                    {
                        q.push_str(c.as_str());
                        self.panel_selected = usize::MAX;
                    }
                    _ => {}
                }
                self.mode = InputMode::Address(q);
                self.refresh_title();
            }
            InputMode::Find(mut q) => {
                match &key {
                    Key::Named(NamedKey::Escape) => {
                        self.session.find_open = false;
                        log("find cancel");
                        self.refresh_title();
                        return;
                    }
                    Key::Named(NamedKey::Enter) => {
                        let query = q.clone();
                        self.mode = InputMode::Find(q);
                        self.refresh_title();
                        if !query.is_empty() {
                            let same = self
                                .find_last
                                .as_ref()
                                .map(|(last, _)| last == &query)
                                .unwrap_or(false);
                            let dir = if !same {
                                0
                            } else if self.modifiers.shift_key() {
                                -1
                            } else {
                                1
                            };
                            self.run_find(&query, dir);
                        }
                        return;
                    }
                    Key::Named(NamedKey::Backspace) => {
                        q.pop();
                    }
                    Key::Character(c)
                        if !self.modifiers.control_key() && !self.modifiers.alt_key() =>
                    {
                        q.push_str(c.as_str());
                    }
                    _ => {}
                }
                self.mode = InputMode::Find(q);
                self.refresh_title();
            }
            InputMode::Palette => {
                match &key {
                    Key::Named(NamedKey::Escape) => {
                        self.session.palette_open = false;
                        self.mode = InputMode::Normal;
                        log("palette cancel");
                        self.refresh_title();
                        return;
                    }
                    Key::Named(NamedKey::Enter) => {
                        let sel = self
                            .session
                            .palette
                            .selected()
                            .map(|e| e.session_id.clone());
                        self.session.palette_open = false;
                        self.mode = InputMode::Normal;
                        self.refresh_title();
                        if let Some(id) = sel {
                            log(&format!("palette exec {id}"));
                            self.execute_command(&id);
                        }
                        return;
                    }
                    Key::Named(NamedKey::ArrowDown) => {
                        self.session.palette.next();
                    }
                    Key::Named(NamedKey::ArrowUp) => {
                        self.session.palette.prev();
                    }
                    Key::Named(NamedKey::Backspace) => {
                        let mut q = self.session.palette.query().to_string();
                        q.pop();
                        self.session.palette.set_query(&q);
                    }
                    Key::Character(c)
                        if !self.modifiers.control_key() && !self.modifiers.alt_key() =>
                    {
                        let mut q = self.session.palette.query().to_string();
                        q.push_str(c.as_str());
                        self.session.palette.set_query(&q);
                    }
                    _ => {}
                }
                self.mode = InputMode::Palette;
                self.refresh_title();
            }
            InputMode::History(mut q) => {
                let matches = filter_history(&self.history, &q);
                match &key {
                    Key::Named(NamedKey::Escape) => {
                        self.mode = InputMode::Normal;
                        log("history cancel");
                        self.refresh_title();
                        return;
                    }
                    Key::Named(NamedKey::Enter) => {
                        let target = matches
                            .get(self.panel_selected)
                            .and_then(|i| self.history.get(*i))
                            .map(|e| e.url.clone());
                        self.mode = InputMode::Normal;
                        self.refresh_title();
                        match target {
                            Some(url) => {
                                log(&format!("history select url={url}"));
                                self.next_edge_type = Some("REOPEN_FROM_GRAPH".to_string());
                                self.navigate(&url);
                            }
                            None => log("history select none"),
                        }
                        return;
                    }
                    Key::Named(NamedKey::Delete) => {
                        if let Some(idx) = matches.get(self.panel_selected).copied() {
                            if idx < self.history.len() {
                                let e = self.history.remove(idx);
                                log(&format!(
                                    "history remove url={} count={}",
                                    e.url,
                                    self.history.len()
                                ));
                                self.save_history();
                                self.panel_selected = 0;
                            }
                        }
                    }
                    Key::Named(NamedKey::ArrowDown) => {
                        if !matches.is_empty() {
                            self.panel_selected = (self.panel_selected + 1) % matches.len();
                        }
                    }
                    Key::Named(NamedKey::ArrowUp) => {
                        if !matches.is_empty() {
                            self.panel_selected =
                                (self.panel_selected + matches.len() - 1) % matches.len();
                        }
                    }
                    Key::Named(NamedKey::Backspace) => {
                        q.pop();
                        self.panel_selected = 0;
                    }
                    Key::Character(c)
                        if !self.modifiers.control_key() && !self.modifiers.alt_key() =>
                    {
                        q.push_str(c.as_str());
                        self.panel_selected = 0;
                    }
                    _ => {}
                }
                self.mode = InputMode::History(q);
                self.refresh_title();
            }
            InputMode::Bookmarks(mut q) => {
                if let Some((idx, mut buf)) = self.bookmark_edit.take() {
                    match &key {
                        Key::Named(NamedKey::Escape) => {
                            log("bookmark rename cancel");
                        }
                        Key::Named(NamedKey::Enter) => {
                            if let Some(b) = self.bookmarks.get_mut(idx) {
                                b.title = buf.clone();
                                let url = b.url.clone();
                                log(&format!("bookmark rename url={url} title={buf:?}"));
                                self.save_bookmarks();
                            }
                        }
                        Key::Named(NamedKey::Backspace) => {
                            buf.pop();
                            self.bookmark_edit = Some((idx, buf));
                        }
                        Key::Character(c)
                            if !self.modifiers.control_key() && !self.modifiers.alt_key() =>
                        {
                            buf.push_str(c.as_str());
                            self.bookmark_edit = Some((idx, buf));
                        }
                        _ => {
                            self.bookmark_edit = Some((idx, buf));
                        }
                    }
                    self.mode = InputMode::Bookmarks(q);
                    self.refresh_title();
                    return;
                }
                let matches = filter_bookmarks(&self.bookmarks, &q);
                match &key {
                    Key::Named(NamedKey::Escape) => {
                        self.mode = InputMode::Normal;
                        log("bookmarks cancel");
                        self.refresh_title();
                        return;
                    }
                    Key::Named(NamedKey::Enter) => {
                        let target = matches
                            .get(self.panel_selected)
                            .and_then(|i| self.bookmarks.get(*i))
                            .map(|e| e.url.clone());
                        self.mode = InputMode::Normal;
                        self.refresh_title();
                        match target {
                            Some(url) => {
                                log(&format!("bookmark select url={url}"));
                                self.next_edge_type = Some("REOPEN_FROM_GRAPH".to_string());
                                self.navigate(&url);
                            }
                            None => log("bookmark select none"),
                        }
                        return;
                    }
                    Key::Named(NamedKey::Delete) => {
                        if let Some(idx) = matches.get(self.panel_selected).copied() {
                            if idx < self.bookmarks.len() {
                                let b = self.bookmarks.remove(idx);
                                log(&format!(
                                    "bookmark remove url={} count={}",
                                    b.url,
                                    self.bookmarks.len()
                                ));
                                self.save_bookmarks();
                                self.panel_selected = 0;
                            }
                        }
                    }
                    Key::Named(NamedKey::F2) => {
                        if let Some(idx) = matches.get(self.panel_selected).copied() {
                            if let Some(b) = self.bookmarks.get(idx) {
                                let title = b.title.clone();
                                log(&format!(
                                    "bookmark rename open url={} title={title:?}",
                                    b.url
                                ));
                                self.bookmark_edit = Some((idx, title));
                            }
                        }
                    }
                    Key::Named(NamedKey::ArrowDown) => {
                        if !matches.is_empty() {
                            self.panel_selected = (self.panel_selected + 1) % matches.len();
                        }
                    }
                    Key::Named(NamedKey::ArrowUp) => {
                        if !matches.is_empty() {
                            self.panel_selected =
                                (self.panel_selected + matches.len() - 1) % matches.len();
                        }
                    }
                    Key::Named(NamedKey::Backspace) => {
                        q.pop();
                        self.panel_selected = 0;
                    }
                    Key::Character(c)
                        if !self.modifiers.control_key() && !self.modifiers.alt_key() =>
                    {
                        q.push_str(c.as_str());
                        self.panel_selected = 0;
                    }
                    _ => {}
                }
                self.mode = InputMode::Bookmarks(q);
                self.refresh_title();
            }
            InputMode::Graph(mut q) => {
                match &key {
                    Key::Named(NamedKey::Escape) => {
                        self.mode = InputMode::Normal;
                        log("graph cancel");
                        self.refresh_title();
                        return;
                    }
                    Key::Named(NamedKey::Enter) => {
                        let fresh = self.graph_query_last.as_deref() != Some(q.as_str());
                        if fresh || self.graph_hits.is_empty() {
                            self.mode = InputMode::Graph(q);
                            self.refresh_title();
                            let query = self.mode_query_graph();
                            self.run_graph_search(&query);
                            return;
                        }
                        let target = self
                            .graph_hits
                            .get(self.graph_selected)
                            .map(|h| h.url.clone());
                        self.mode = InputMode::Normal;
                        self.refresh_title();
                        match target {
                            Some(url) => {
                                log(&format!("graph select url={url}"));
                                self.next_edge_type = Some("REOPEN_FROM_GRAPH".to_string());
                                self.navigate(&url);
                            }
                            None => log("graph select none"),
                        }
                        return;
                    }
                    Key::Named(NamedKey::ArrowDown) => {
                        if !self.graph_hits.is_empty() {
                            self.graph_selected = (self.graph_selected + 1) % self.graph_hits.len();
                        }
                    }
                    Key::Named(NamedKey::ArrowUp) => {
                        if !self.graph_hits.is_empty() {
                            self.graph_selected = (self.graph_selected + self.graph_hits.len() - 1)
                                % self.graph_hits.len();
                        }
                    }
                    Key::Named(NamedKey::Backspace) => {
                        q.pop();
                    }
                    Key::Character(c)
                        if !self.modifiers.control_key() && !self.modifiers.alt_key() =>
                    {
                        q.push_str(c.as_str());
                    }
                    _ => {}
                }
                self.mode = InputMode::Graph(q);
                self.refresh_title();
            }
            InputMode::Normal => {}
        }
    }

    fn readback_composite(&mut self) {
        let cw = self.canvas_w;
        let ch = self.canvas_h;
        let layout = self.session.layout();
        let mut ui_buf = vec![0u8; (cw * ch * 4) as usize];
        self.draw_ui_overlay(&mut ui_buf);
        let panes: Vec<(Rect, gl::GLuint, i32, i32)> = layout
            .iter()
            .filter_map(|(pane, rect)| {
                let view = self.views.iter().find(|v| v.pane == *pane)?;
                let size = view.context.size();
                Some((
                    *rect,
                    view.context.fbo.get(),
                    size.width as i32,
                    size.height as i32,
                ))
            })
            .collect();
        if let Some(presenter) = self.presenter.as_mut() {
            let (pr, pb, pbright, ptotal, non_blank) = presenter.present(&panes, &ui_buf);
            self.last_readback = Some((ptotal, non_blank, pr));
            self.last_blue = pb;
            self.readback_count += 1;
            let sig = (self.views.len(), panes.len(), pr > 0, pb > 0);
            if self.readback_count <= 3 || self.last_sig != Some(sig) {
                self.last_sig = Some(sig);
                log(&format!(
                    "composite views={} panes={} composited={} pixels={} non_blank={} red={} blue={}",
                    self.views.len(),
                    layout.len(),
                    panes.len(),
                    ptotal,
                    non_blank,
                    pr,
                    pb
                ));
            }
            self.present_frames = presenter.present_frames;
            let (ww, wh) = presenter.size();
            let (pcw, pch) = presenter.canvas_size();
            let sig = (ww, wh, pr > 0, pb > 0);
            if self.present_sig != Some(sig) || presenter.present_frames == 1 {
                self.present_sig = Some(sig);
                log(&format!(
                    "present frames={} size={}x{} canvas={}x{} red={} blue={} bright={} total={}",
                    presenter.present_frames, ww, wh, pcw, pch, pr, pb, pbright, ptotal
                ));
            }
        }
    }

    fn draw_ui_overlay(&self, buf: &mut [u8]) {
        let ui_w = self.canvas_w as usize;
        let ui_h = self.canvas_h as usize;
        let s = self.ui_scale as f32;
        let fonts = self.fonts.clone();
        if let Some((_, r)) = self.find_rect {
            let rx = r.x.round() as i32;
            let ry = r.y.round() as i32;
            let rw = r.w.round().max(6.0) as i32;
            let rh = r.h.round().max(10.0) as i32;
            fill_rect(
                buf,
                ui_w,
                ui_h,
                rx - 1,
                ry - 1,
                rw + 2,
                rh + 2,
                (255, 200, 0, 130),
            );
            fill_rect(buf, ui_w, ui_h, rx, ry, rw, rh, (255, 235, 59, 80));
        }
        let bar_h = (18.0 * s) as i32;
        let (mr, mg, mb) = match &self.mode {
            InputMode::Normal => (34, 38, 51),
            InputMode::Address(_) => (255, 140, 26),
            InputMode::Find(_) => (26, 179, 204),
            InputMode::Palette => (153, 77, 230),
            InputMode::History(_) => (46, 125, 50),
            InputMode::Bookmarks(_) => (180, 120, 40),
            InputMode::Graph(_) => (92, 92, 210),
        };
        fill_rect(
            buf,
            ui_w,
            ui_h,
            0,
            0,
            self.canvas_w as i32,
            bar_h,
            (mr, mg, mb, 240),
        );
        let pre = if self.ime_preedit.is_empty() {
            String::new()
        } else {
            format!(" [{}]", self.ime_preedit)
        };
        let bar_text = match &self.mode {
            InputMode::Normal => format!("NORMAL  {}", self.current_url),
            InputMode::Address(q) => {
                format!("ADDR: {q}{pre}_   (Enter open  Up/Down pick  Esc cancel)")
            }
            InputMode::Find(q) => format!(
                "FIND: {q}{pre}_  {}/{}  (Enter next  Esc close)",
                if self.find_ui.1 > 0 {
                    self.find_ui.0 + 1
                } else {
                    0
                },
                self.find_ui.1
            ),
            InputMode::Palette => format!(
                "PALETTE: {}{pre}  (Up/Down  Enter run  Esc cancel)",
                self.session.palette.query()
            ),
            InputMode::History(q) => {
                format!("HIST: {q}{pre}_  (Up/Down  Enter open  Esc close)")
            }
            InputMode::Bookmarks(q) => {
                format!("BOOK: {q}{pre}_  (Up/Down  Enter open  Del remove  Esc close)")
            }
            InputMode::Graph(q) => {
                format!("GRAPH: {q}{pre}_  (Enter search/open  Up/Down  Esc close)")
            }
        };
        fonts.draw_text(
            buf,
            ui_w,
            ui_h,
            6.0 * s,
            2.0 * s,
            &bar_text,
            13.0 * s,
            (255, 255, 255, 255),
        );
        let hud = format!(
            "panes={} views={} frames={} focused={} tab={}/{}",
            self.session.panes.len(),
            self.views.len(),
            self.frames,
            self.focused_pane().0,
            self.active_tab + 1,
            self.tabs.len().max(1)
        );
        let hud_w = hud.chars().count() as f32 * 6.2 * s;
        fonts.draw_text(
            buf,
            ui_w,
            ui_h,
            self.canvas_w as f32 - hud_w - 6.0 * s,
            3.0 * s,
            &hud,
            11.0 * s,
            (230, 235, 245, 255),
        );
        if let Some(status) = self
            .views
            .iter()
            .find(|v| v.pane == self.focused_pane())
            .and_then(|v| v.webview.status_text())
        {
            if !status.is_empty() {
                let sb_h = (16.0 * s) as i32;
                let sy = self.canvas_h as i32 - sb_h;
                fill_rect(
                    buf,
                    ui_w,
                    ui_h,
                    0,
                    sy,
                    self.canvas_w as i32,
                    sb_h,
                    (28, 30, 38, 235),
                );
                let mut short: String = status.chars().take(110).collect();
                if status.chars().count() > 110 {
                    short.push_str("...");
                }
                fonts.draw_text(
                    buf,
                    ui_w,
                    ui_h,
                    6.0 * s,
                    sy as f32 + 1.0 * s,
                    &short,
                    11.0 * s,
                    (200, 220, 255, 255),
                );
            }
        }
        if let InputMode::Palette = self.mode {
            let results = self.session.palette.results();
            let selected = self
                .session
                .palette
                .selected()
                .map(|e| e.session_id.clone());
            let row_h = (18.0 * s) as i32;
            let mut y = (20.0 * s) as i32;
            for e in results.iter().take(8) {
                let is_sel = selected.as_deref() == Some(e.session_id.as_str());
                fill_rect(
                    buf,
                    ui_w,
                    ui_h,
                    0,
                    y,
                    self.canvas_w as i32,
                    row_h,
                    if is_sel {
                        (60, 70, 110, 235)
                    } else {
                        (24, 26, 34, 225)
                    },
                );
                let line = format!("{}{}  {}", if is_sel { "> " } else { "  " }, e.title, e.url);
                fonts.draw_text(
                    buf,
                    ui_w,
                    ui_h,
                    6.0 * s,
                    y as f32 + 2.0 * s,
                    &line,
                    12.0 * s,
                    if is_sel {
                        (255, 230, 160, 255)
                    } else {
                        (220, 225, 235, 255)
                    },
                );
                y += row_h + 1;
            }
        }
        if let InputMode::Address(q) = &self.mode {
            let suggestions = address_suggestions(&self.history, &self.bookmarks, q);
            let row_h = (18.0 * s) as i32;
            let mut y = (20.0 * s) as i32;
            for (row, sug) in suggestions.iter().enumerate() {
                let is_sel = row == self.panel_selected;
                fill_rect(
                    buf,
                    ui_w,
                    ui_h,
                    0,
                    y,
                    self.canvas_w as i32,
                    row_h,
                    if is_sel {
                        (90, 60, 30, 240)
                    } else {
                        (24, 26, 34, 225)
                    },
                );
                let title = if sug.title.is_empty() {
                    "(untitled)"
                } else {
                    sug.title.as_str()
                };
                let line = format!(
                    "{}{} [{}]  {}",
                    if is_sel { "> " } else { "  " },
                    title,
                    sug.source,
                    sug.url
                );
                fonts.draw_text(
                    buf,
                    ui_w,
                    ui_h,
                    6.0 * s,
                    y as f32 + 2.0 * s,
                    &line,
                    12.0 * s,
                    if is_sel {
                        (255, 230, 160, 255)
                    } else {
                        (220, 225, 235, 255)
                    },
                );
                y += row_h + 1;
            }
        }
        if let InputMode::History(q) = &self.mode {
            let matches = filter_history(&self.history, q);
            let row_h = (18.0 * s) as i32;
            let mut y = (20.0 * s) as i32;
            for (row, idx) in matches.iter().enumerate() {
                let Some(e) = self.history.get(*idx) else {
                    continue;
                };
                let is_sel = row == self.panel_selected;
                fill_rect(
                    buf,
                    ui_w,
                    ui_h,
                    0,
                    y,
                    self.canvas_w as i32,
                    row_h,
                    if is_sel {
                        (60, 70, 110, 235)
                    } else {
                        (24, 26, 34, 225)
                    },
                );
                let title = if e.title.is_empty() {
                    "(untitled)"
                } else {
                    e.title.as_str()
                };
                let line = format!("{}{}  {}", if is_sel { "> " } else { "  " }, title, e.url);
                fonts.draw_text(
                    buf,
                    ui_w,
                    ui_h,
                    6.0 * s,
                    y as f32 + 2.0 * s,
                    &line,
                    12.0 * s,
                    if is_sel {
                        (255, 230, 160, 255)
                    } else {
                        (220, 225, 235, 255)
                    },
                );
                y += row_h + 1;
            }
        }
        if let InputMode::Bookmarks(q) = &self.mode {
            let matches = filter_bookmarks(&self.bookmarks, q);
            let row_h = (18.0 * s) as i32;
            let mut y = (20.0 * s) as i32;
            for (row, idx) in matches.iter().enumerate() {
                let Some(e) = self.bookmarks.get(*idx) else {
                    continue;
                };
                let is_sel = row == self.panel_selected;
                fill_rect(
                    buf,
                    ui_w,
                    ui_h,
                    0,
                    y,
                    self.canvas_w as i32,
                    row_h,
                    if is_sel {
                        (60, 70, 110, 235)
                    } else {
                        (24, 26, 34, 225)
                    },
                );
                let title = if e.title.is_empty() {
                    "(untitled)"
                } else {
                    e.title.as_str()
                };
                let line = format!("{}{}  {}", if is_sel { "> " } else { "  " }, title, e.url);
                fonts.draw_text(
                    buf,
                    ui_w,
                    ui_h,
                    6.0 * s,
                    y as f32 + 2.0 * s,
                    &line,
                    12.0 * s,
                    if is_sel {
                        (255, 230, 160, 255)
                    } else {
                        (220, 225, 235, 255)
                    },
                );
                y += row_h + 1;
            }
        }
        if let InputMode::Graph(_) = &self.mode {
            let row_h = (18.0 * s) as i32;
            let mut y = (20.0 * s) as i32;
            for (row, hit) in self.graph_hits.iter().enumerate() {
                let is_sel = row == self.graph_selected;
                fill_rect(
                    buf,
                    ui_w,
                    ui_h,
                    0,
                    y,
                    self.canvas_w as i32,
                    row_h,
                    if is_sel {
                        (60, 70, 110, 235)
                    } else {
                        (24, 26, 34, 225)
                    },
                );
                let title = if hit.title.is_empty() {
                    "(untitled)"
                } else {
                    hit.title.as_str()
                };
                let line = format!(
                    "{}{}  {}  {}",
                    if is_sel { "> " } else { "  " },
                    hit.node_id,
                    title,
                    hit.url
                );
                fonts.draw_text(
                    buf,
                    ui_w,
                    ui_h,
                    6.0 * s,
                    y as f32 + 2.0 * s,
                    &line,
                    12.0 * s,
                    if is_sel {
                        (255, 230, 160, 255)
                    } else {
                        (220, 225, 235, 255)
                    },
                );
                y += row_h + 1;
            }
        }
        let menu_rects = self.context_menu_rects();
        if let Some(menu) = &self.context_menu {
            if let Some(&(x, y, w, h)) = menu_rects.first() {
                let total_h = h * menu_rects.len() as i32;
                fill_rect(
                    buf,
                    ui_w,
                    ui_h,
                    x - 1,
                    y - 1,
                    w + 2,
                    total_h + 2,
                    (80, 90, 120, 240),
                );
            }
            for (i, entry) in menu.items.iter().enumerate() {
                let Some(&(x, y, w, h)) = menu_rects.get(i) else {
                    continue;
                };
                let selected = i == menu.selected;
                fill_rect(
                    buf,
                    ui_w,
                    ui_h,
                    x,
                    y,
                    w,
                    h,
                    if selected {
                        (60, 70, 110, 245)
                    } else {
                        (24, 26, 34, 235)
                    },
                );
                let line = format!("{}{}", if selected { "> " } else { "  " }, entry.label);
                let color = if !entry.enabled {
                    (120, 125, 135, 255)
                } else if selected {
                    (255, 230, 160, 255)
                } else {
                    (230, 235, 245, 255)
                };
                fonts.draw_text(
                    buf,
                    ui_w,
                    ui_h,
                    x as f32 + 4.0 * s,
                    y as f32 + 3.0 * s,
                    &line,
                    12.0 * s,
                    color,
                );
            }
        }
        if let Some(overlay) = &self.overlay {
            match overlay {
                Overlay::Select(sel) => {
                    let rows = self.select_row_rects(sel);
                    if let Some(&(x, y, w, h)) = rows.first() {
                        let total_h = h * rows.len() as i32;
                        fill_rect(
                            buf,
                            ui_w,
                            ui_h,
                            x - 1,
                            y - 1,
                            w + 2,
                            total_h + 2,
                            (80, 90, 120, 240),
                        );
                    }
                    for (i, opt) in sel.popup.options.iter().enumerate() {
                        let Some(&(x, y, w, h)) = rows.get(i) else {
                            continue;
                        };
                        let highlighted = i == sel.popup.highlighted;
                        let checked = if sel.multi {
                            sel.multi_selected.contains(&i)
                        } else {
                            i == sel.popup.selected
                        };
                        fill_rect(
                            buf,
                            ui_w,
                            ui_h,
                            x,
                            y,
                            w,
                            h,
                            if highlighted {
                                (60, 70, 110, 245)
                            } else {
                                (24, 26, 34, 235)
                            },
                        );
                        let line = format!(
                            "{} {} {}",
                            if checked { "[x]" } else { "   " },
                            if highlighted { ">" } else { " " },
                            opt.label
                        );
                        let color = if opt.disabled {
                            (120, 125, 135, 255)
                        } else if highlighted {
                            (255, 230, 160, 255)
                        } else {
                            (230, 235, 245, 255)
                        };
                        fonts.draw_text(
                            buf,
                            ui_w,
                            ui_h,
                            x as f32 + 4.0 * s,
                            y as f32 + 2.0 * s,
                            &line,
                            12.0 * s,
                            color,
                        );
                    }
                }
                Overlay::Color(c) => {
                    let (px, py, pw, ph) = self.color_panel_rect(c);
                    fill_rect(
                        buf,
                        ui_w,
                        ui_h,
                        px - 1,
                        py - 1,
                        pw + 2,
                        ph + 2,
                        (80, 90, 120, 240),
                    );
                    fill_rect(buf, ui_w, ui_h, px, py, pw, ph, (24, 26, 34, 240));
                    fonts.draw_text(
                        buf,
                        ui_w,
                        ui_h,
                        px as f32 + 6.0 * s,
                        py as f32 + 4.0 * s,
                        &format!("COLOR {}", c.picker.value),
                        12.0 * s,
                        (230, 235, 245, 255),
                    );
                    let swatches = self.color_swatch_rects(c);
                    for (i, (hex, rgb)) in COLOR_PALETTE.iter().enumerate() {
                        let Some(&(sx, sy, sw, sh)) = swatches.get(i) else {
                            continue;
                        };
                        fill_rect(buf, ui_w, ui_h, sx, sy, sw, sh, (rgb.0, rgb.1, rgb.2, 255));
                        if c.picker.value.eq_ignore_ascii_case(hex) {
                            fill_rect(
                                buf,
                                ui_w,
                                ui_h,
                                sx - 1,
                                sy - 1,
                                sw + 2,
                                2,
                                (255, 230, 160, 255),
                            );
                            fill_rect(
                                buf,
                                ui_w,
                                ui_h,
                                sx - 1,
                                sy + sh - 1,
                                sw + 2,
                                2,
                                (255, 230, 160, 255),
                            );
                            fill_rect(
                                buf,
                                ui_w,
                                ui_h,
                                sx - 1,
                                sy - 1,
                                2,
                                sh + 2,
                                (255, 230, 160, 255),
                            );
                            fill_rect(
                                buf,
                                ui_w,
                                ui_h,
                                sx + sw - 1,
                                sy - 1,
                                2,
                                sh + 2,
                                (255, 230, 160, 255),
                            );
                        }
                    }
                    for (name, (bx, by, bw, bh)) in self.color_button_rects(c) {
                        fill_rect(buf, ui_w, ui_h, bx, by, bw, bh, (60, 70, 110, 245));
                        fonts.draw_text(
                            buf,
                            ui_w,
                            ui_h,
                            bx as f32 + 6.0 * s,
                            by as f32 + 3.0 * s,
                            name,
                            12.0 * s,
                            (230, 235, 245, 255),
                        );
                    }
                }
                Overlay::Dialog(d) => {
                    let (x, y, w, h) = self.dialog_rect(d);
                    fill_rect(
                        buf,
                        ui_w,
                        ui_h,
                        0,
                        0,
                        self.canvas_w as i32,
                        self.canvas_h as i32,
                        (0, 0, 0, 90),
                    );
                    fill_rect(
                        buf,
                        ui_w,
                        ui_h,
                        x - 1,
                        y - 1,
                        w + 2,
                        h + 2,
                        (80, 90, 120, 240),
                    );
                    fill_rect(buf, ui_w, ui_h, x, y, w, h, (24, 26, 34, 250));
                    let kind = match d.dialog.kind {
                        widgets::DialogKind::Alert => "ALERT",
                        widgets::DialogKind::Confirm => "CONFIRM",
                        widgets::DialogKind::Prompt => "PROMPT",
                    };
                    fonts.draw_text(
                        buf,
                        ui_w,
                        ui_h,
                        x as f32 + 10.0 * s,
                        y as f32 + 8.0 * s,
                        &format!("[{kind}]"),
                        13.0 * s,
                        (255, 230, 160, 255),
                    );
                    let msg: String = d.dialog.message.chars().take(60).collect();
                    fonts.draw_text(
                        buf,
                        ui_w,
                        ui_h,
                        x as f32 + 10.0 * s,
                        y as f32 + 28.0 * s,
                        &msg,
                        12.0 * s,
                        (230, 235, 245, 255),
                    );
                    if matches!(d.dialog.kind, widgets::DialogKind::Prompt) {
                        fill_rect(
                            buf,
                            ui_w,
                            ui_h,
                            x + (10.0 * s) as i32,
                            y + (48.0 * s) as i32,
                            w - (20.0 * s) as i32,
                            (22.0 * s) as i32,
                            (44, 48, 62, 255),
                        );
                        fonts.draw_text(
                            buf,
                            ui_w,
                            ui_h,
                            x as f32 + 14.0 * s,
                            y as f32 + 52.0 * s,
                            &format!("{}_", d.dialog.input),
                            12.0 * s,
                            (255, 255, 255, 255),
                        );
                    }
                    for (name, (bx, by, bw, bh)) in self.dialog_button_rects(d) {
                        fill_rect(buf, ui_w, ui_h, bx, by, bw, bh, (60, 70, 110, 245));
                        fonts.draw_text(
                            buf,
                            ui_w,
                            ui_h,
                            bx as f32 + 8.0 * s,
                            by as f32 + 4.0 * s,
                            name,
                            12.0 * s,
                            (230, 235, 245, 255),
                        );
                    }
                }
                Overlay::File(f) => {
                    let (x, y, w, h) = self.file_rect();
                    fill_rect(
                        buf,
                        ui_w,
                        ui_h,
                        0,
                        0,
                        self.canvas_w as i32,
                        self.canvas_h as i32,
                        (0, 0, 0, 90),
                    );
                    fill_rect(
                        buf,
                        ui_w,
                        ui_h,
                        x - 1,
                        y - 1,
                        w + 2,
                        h + 2,
                        (80, 90, 120, 240),
                    );
                    fill_rect(buf, ui_w, ui_h, x, y, w, h, (24, 26, 34, 250));
                    let title = format!("[FILE] multiple={} directory={}", f.multiple, f.directory);
                    fonts.draw_text(
                        buf,
                        ui_w,
                        ui_h,
                        x as f32 + 10.0 * s,
                        y as f32 + 8.0 * s,
                        &title,
                        13.0 * s,
                        (255, 230, 160, 255),
                    );
                    fill_rect(
                        buf,
                        ui_w,
                        ui_h,
                        x + (10.0 * s) as i32,
                        y + (32.0 * s) as i32,
                        w - (20.0 * s) as i32,
                        (24.0 * s) as i32,
                        (44, 48, 62, 255),
                    );
                    fonts.draw_text(
                        buf,
                        ui_w,
                        ui_h,
                        x as f32 + 14.0 * s,
                        y as f32 + 36.0 * s,
                        &format!("{}_", f.input),
                        12.0 * s,
                        (255, 255, 255, 255),
                    );
                    fonts.draw_text(
                        buf,
                        ui_w,
                        ui_h,
                        x as f32 + 10.0 * s,
                        y as f32 + 64.0 * s,
                        "(Enter choose  Esc cancel  ; separates paths)",
                        11.0 * s,
                        (200, 205, 215, 255),
                    );
                }
            }
        }
        if let Some(tt) = &self.tooltip {
            if tt.tooltip.visible && !tt.tooltip.text.is_empty() {
                let text: String = tt.tooltip.text.chars().take(80).collect();
                let tw = (text.chars().count() as f32 * 7.0 * s + 12.0 * s) as i32;
                let th = (20.0 * s) as i32;
                let mut tx = tt.tooltip.anchor.x.round() as i32;
                let mut ty = tt.tooltip.anchor.y.round() as i32;
                if tx + tw > self.canvas_w as i32 {
                    tx = (self.canvas_w as i32 - tw).max(0);
                }
                if ty + th > self.canvas_h as i32 {
                    ty = (self.canvas_h as i32 - th).max(0);
                }
                fill_rect(
                    buf,
                    ui_w,
                    ui_h,
                    tx - 1,
                    ty - 1,
                    tw + 2,
                    th + 2,
                    (80, 90, 120, 240),
                );
                fill_rect(buf, ui_w, ui_h, tx, ty, tw, th, (250, 250, 210, 245));
                fonts.draw_text(
                    buf,
                    ui_w,
                    ui_h,
                    tx as f32 + 6.0 * s,
                    ty as f32 + 2.0 * s,
                    &text,
                    12.0 * s,
                    (30, 30, 40, 255),
                );
            }
        }
        if !self.ime_preedit.is_empty() {
            if let Some((ax, ay, _aw, ah)) = self.ime_area_last {
                let text = format!("[{}]", self.ime_preedit);
                let tw = (text.chars().count() as f32 * 7.2 * s + 12.0 * s) as i32;
                let th = (20.0 * s) as i32;
                let mut px = ax;
                let mut py = ay + ah + 2;
                if px + tw > self.canvas_w as i32 {
                    px = (self.canvas_w as i32 - tw).max(0);
                }
                if py + th > self.canvas_h as i32 {
                    py = (ay - th - 2).max(0);
                }
                fill_rect(
                    buf,
                    ui_w,
                    ui_h,
                    px - 1,
                    py - 1,
                    tw + 2,
                    th + 2,
                    (80, 90, 120, 240),
                );
                fill_rect(buf, ui_w, ui_h, px, py, tw, th, (24, 26, 34, 240));
                fonts.draw_text(
                    buf,
                    ui_w,
                    ui_h,
                    px as f32 + 6.0 * s,
                    py as f32 + 2.0 * s,
                    &text,
                    13.0 * s,
                    (255, 235, 160, 255),
                );
            }
        }
    }

    fn drain_events(&mut self, event_loop: &ActiveEventLoop) {
        let events: Vec<ShellEvent> = match &self.events_rx {
            Some(rx) => rx.try_iter().collect(),
            None => return,
        };
        for event in events {
            self.ui_dirty = true;
            match event {
                ShellEvent::AgentSuspended {
                    session_id,
                    reason,
                    url,
                } => {
                    self.session
                        .on_handoff_suspended(&session_id, &reason, &url);
                    for e in self.session.dock.entries() {
                        log(&format!(
                            "dock entry session={} pane={:?} highlighted={} reason={}",
                            e.session_id, e.pane, e.highlighted, e.reason
                        ));
                    }
                    let attrs = Window::default_attributes()
                        .with_title("Handoff Dock")
                        .with_inner_size(LogicalSize::new(360.0, 120.0))
                        .with_position(LogicalPosition::new(420.0, 20.0));
                    match event_loop.create_window(attrs) {
                        Ok(w) => {
                            log(&format!(
                                "dock window created id={:?} session={session_id}",
                                w.id()
                            ));
                            match WindowPresenter::new(&w, 360, 120) {
                                Ok(p) => {
                                    log(&format!(
                                        "dock presenter ready size={}x{} canvas=360x120",
                                        p.size().0,
                                        p.size().1
                                    ));
                                    self.dock_presenter = Some(p);
                                    self.dock_canvas = (360, 120);
                                    self.dock_dirty = true;
                                    self.dock_present_logged = false;
                                }
                                Err(e) => eprintln!("[shell-launch] dock presenter failed: {e}"),
                            }
                            self.dock_window = Some(w);
                        }
                        Err(e) => eprintln!("[shell-launch] dock window failed: {e}"),
                    }
                    self.dock_session = Some(session_id);
                    self.dock_release_at =
                        Some(Instant::now() + Duration::from_millis(self.cli.auto_release_ms));
                }
                ShellEvent::ReleaseDone { summary } => {
                    log(&format!("mcp handoff summary: {summary}"));
                }
            }
        }
    }

    fn tick_dock_release(&mut self) {
        let Some(deadline) = self.dock_release_at else {
            return;
        };
        if Instant::now() < deadline {
            return;
        }
        self.dock_release_at = None;
        if let Some(session_id) = self.dock_session.take() {
            let action = self.session.release_handoff(&session_id);
            log(&format!(
                "dock release action={:?} entries={}",
                action,
                self.session.dock.entries().len()
            ));
            if let Some(tx) = &self.release_tx {
                let _ = tx.send(());
            }
        }
        if let Some(w) = self.dock_window.take() {
            drop(w);
            self.dock_presenter = None;
            self.dock_dirty = false;
            log("dock window closed");
        }
    }

    fn present_dock(&mut self) -> bool {
        if !self.dock_dirty {
            return false;
        }
        let (cw, ch) = self.dock_canvas;
        if cw == 0 || ch == 0 {
            return false;
        }
        let Some(presenter) = self.dock_presenter.as_mut() else {
            return false;
        };
        let session = self.dock_session.clone().unwrap_or_default();
        let reason = self
            .session
            .dock
            .entries()
            .first()
            .map(|e| e.reason.clone())
            .unwrap_or_else(|| "handoff-suspended".to_string());
        let mut buf = vec![0u8; cw * ch * 4];
        draw_dock_canvas(
            &mut buf,
            cw,
            ch,
            &self.fonts,
            &session,
            &reason,
            self.cli.auto_release_ms,
        );
        let mut highlight = 0usize;
        for px in buf.chunks_exact(4) {
            if px[0] > 200 && px[1] > 140 && px[2] < 110 {
                highlight += 1;
            }
        }
        let (red, blue, bright, total) = presenter.present(&buf);
        if !self.dock_present_logged {
            self.dock_present_logged = true;
            log(&format!(
                "dock present size={}x{} canvas={}x{} highlight_pixels={} total_pixels={} bright={} red={} blue={}",
                presenter.size().0,
                presenter.size().1,
                cw,
                ch,
                highlight,
                total,
                bright,
                red,
                blue
            ));
        }
        self.dock_dirty = false;
        true
    }

    fn step(&mut self) -> bool {
        let Some(servo) = self.servo.take() else {
            return false;
        };
        if !self.auto_exit() {
            self.frames += 1;
        }
        let focused = self.focused_pane();
        let mut any_dirty = false;
        servo.spin_event_loop();
        for view in self.views.iter_mut() {
            if view.delegate.dirty.replace(false) {
                view.webview.paint();
                view.context.present();
                any_dirty = true;
            }
        }
        for view in self.views.iter() {
            if let Some(fence) = self.session.present(view.pane) {
                let gl = view.context.gleam_gl_api();
                let sync = gl.fence_sync(gl::SYNC_GPU_COMMANDS_COMPLETE, 0);
                gl.flush();
                let status = gl.client_wait_sync(sync, 0, gl::TIMEOUT_IGNORED);
                gl.delete_sync(sync);
                if status == gl::ALREADY_SIGNALED || status == gl::CONDITION_SATISFIED {
                    self.gl_fences_ok += 1;
                }
                if self.session.wait_fence(fence) {
                    self.fences_ok += 1;
                }
            }
        }
        self.sync_controls(focused);
        self.sync_ime_allowed();
        let focused_url = self
            .views
            .iter()
            .find(|v| v.pane == focused)
            .and_then(|v| v.webview.url())
            .map(|u| u.to_string())
            .unwrap_or_default();
        if let Some((pane, target, until)) = self.pending_nav.clone() {
            if pane != focused || focused_url == target || Instant::now() >= until {
                self.pending_nav = None;
            }
        }
        if self.pending_nav.is_none() {
            if !focused_url.is_empty() {
                if focused_url != self.current_url {
                    self.current_url = focused_url.clone();
                    if let Some(ps) = self.session.panes.iter_mut().find(|p| p.pane == focused) {
                        ps.url = focused_url.clone();
                    }
                    log(&format!("page url={focused_url}"));
                }
                self.record_visit(&focused_url);
            }
            if matches!(self.mode, InputMode::Normal) {
                let page_title = self
                    .views
                    .iter()
                    .find(|v| v.pane == focused)
                    .and_then(|v| v.webview.page_title());
                if let Some(page_title) = page_title {
                    if !page_title.is_empty() {
                        if page_title != self.last_page_title {
                            self.last_page_title = page_title.clone();
                            log(&format!("page title={page_title:?}"));
                        }
                        self.update_titles(&page_title);
                        let expected = format!("{page_title} — shell-launch");
                        if let Some(w) = &self.window {
                            if w.title() != expected {
                                w.set_title(&expected);
                            }
                        }
                    }
                }
            }
        }
        let status = self
            .views
            .iter()
            .find(|v| v.pane == focused)
            .and_then(|v| v.webview.status_text())
            .unwrap_or_default();
        if status != self.last_status {
            self.last_status = status;
            self.ui_dirty = true;
        }
        let ui_dirty = std::mem::take(&mut self.ui_dirty);
        let composited = any_dirty
            || ui_dirty
            || (self.auto_exit() && self.frames % 10 == 0)
            || self.should_finish();
        if composited {
            self.readback_composite();
        }
        self.flush_spool_visit(&servo, focused);
        self.servo = Some(servo);
        composited
    }

    fn finish(&mut self, event_loop: &ActiveEventLoop) {
        if self.exiting {
            return;
        }
        self.exiting = true;
        if let Some(handle) = self.mcp.take() {
            let summary = handle.join().unwrap_or_else(|_| "thread panicked".into());
            self.mcp_summary = Some(summary);
        }
        self.save_workspace();
        self.save_history();
        self.save_bookmarks();
        self.save_tabs();
        self.run_graph_ingest();
        let (pixels, non_blank, red) = self.last_readback.unwrap_or((0, 0, 0));
        let title = self
            .focused_view()
            .and_then(|v| v.webview.page_title())
            .unwrap_or_default();
        let load_status = self
            .focused_view()
            .map(|v| format!("{:?}", v.webview.load_status()))
            .unwrap_or_default();
        let complete = self.load_complete();
        if self.auto_exit() && self.exit_code == 0 && (non_blank == 0 || !complete) {
            self.exit_code = 1;
        }
        let find = self
            .find_last
            .as_ref()
            .map(|(q, c)| format!("{q}={c}"))
            .unwrap_or_default();
        log(&format!(
            "frames={} fences_ok={} gl_fences_ok={} panes={} views={} focused={} active_surfaces={} pixels={} non_blank={} red={} blue={} complete={} title={:?} load_status={:?} url={} find={} handoff={} present={} exit={}",
            self.frames,
            self.fences_ok,
            self.gl_fences_ok,
            self.session.panes.len(),
            self.views.len(),
            self.session.delegate.tiling().focused.0,
            self.session.compositor.active_count(),
            pixels,
            non_blank,
            red,
            self.last_blue,
            complete,
            title,
            load_status,
            self.current_url,
            find,
            self.mcp_summary.as_deref().unwrap_or("none"),
            self.present_frames,
            self.exit_code
        ));
        event_loop.exit();
    }
}

impl ApplicationHandler<ShellUserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            let title = self
                .cli
                .title
                .clone()
                .unwrap_or_else(|| "shell-launch".to_string());
            let attrs = Window::default_attributes()
                .with_title(format!("{title} — shell-launch"))
                .with_inner_size(PhysicalSize::new(WIDTH, HEIGHT));
            match event_loop.create_window(attrs) {
                Ok(w) => {
                    log(&format!("window created id={:?}", w.id()));
                    let _ = w.set_ime_allowed(true);
                    self.ui_scale = (w.scale_factor() as f64).clamp(1.0, 3.0);
                    log(&format!(
                        "ui scale={} initial={}x{}",
                        self.ui_scale,
                        w.inner_size().width,
                        w.inner_size().height
                    ));
                    match GpuPresenter::new(&w, WIDTH, HEIGHT) {
                        Ok(p) => {
                            log(&format!(
                                "presenter ready size={}x{} canvas={WIDTH}x{HEIGHT}",
                                p.size().0,
                                p.size().1
                            ));
                            self.presenter = Some(p);
                        }
                        Err(e) => eprintln!("[shell-launch] presenter failed: {e}"),
                    }
                    self.window = Some(w);
                }
                Err(e) => {
                    eprintln!("[shell-launch] create_window failed: {e}");
                    self.exit_code = 2;
                    event_loop.exit();
                    return;
                }
            }
            self.init_servo();
            if self.exiting {
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if Some(id) == self.dock_window.as_ref().map(|w| w.id()) {
            match event {
                WindowEvent::CloseRequested => {
                    self.dock_release_at = Some(Instant::now());
                }
                WindowEvent::KeyboardInput {
                    event:
                        KeyEvent {
                            logical_key,
                            state: ElementState::Pressed,
                            ..
                        },
                    ..
                } => match logical_key {
                    Key::Named(NamedKey::Enter) => {
                        log("dock key Enter -> release");
                        self.dock_release_at = Some(Instant::now());
                    }
                    Key::Named(NamedKey::Escape) => {
                        if let Some(s) = self.dock_session.clone() {
                            let _ = self.session.escape_to_external(&s);
                        }
                        log("dock key Escape -> external escape + release");
                        self.dock_release_at = Some(Instant::now());
                    }
                    _ => {}
                },
                WindowEvent::RedrawRequested => {
                    self.dock_dirty = true;
                }
                _ => {}
            }
            return;
        }
        if Some(id) != self.window.as_ref().map(|w| w.id()) {
            return;
        }
        match event {
            WindowEvent::CloseRequested => self.finish(event_loop),
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        logical_key,
                        state: ElementState::Pressed,
                        repeat,
                        ..
                    },
                ..
            } => self.on_key(logical_key, repeat),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = Some((position.x, position.y));
                self.handle_cursor_moved(position.x, position.y);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.handle_mouse_button(state, button);
            }
            WindowEvent::MouseWheel { delta, .. } => self.handle_mouse_wheel(delta),
            WindowEvent::Ime(ime) => self.handle_ime(ime),
            WindowEvent::Resized(size) => {
                if size.width > 0 && size.height > 0 {
                    self.canvas_w = size.width;
                    self.canvas_h = size.height;
                    self.session.window =
                        Rect::new(0.0, 0.0, size.width as f64, size.height as f64);
                    if let Some(p) = self.presenter.as_mut() {
                        p.resize(size.width, size.height);
                    }
                    self.sync_views();
                }
            }
            WindowEvent::RedrawRequested => {
                self.frames += 1;
                if !self.auto_exit() {
                    self.ui_dirty = true;
                }
                if self.should_finish() {
                    self.finish(event_loop);
                }
            }
            _ => {}
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, _event: ShellUserEvent) {}

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.drain_events(event_loop);
        self.tick_dock_release();
        let composited = self.step();
        let dock_presented = self.present_dock();
        if self.auto_exit() {
            event_loop.set_control_flow(ControlFlow::Poll);
            if let Some(w) = &self.window {
                w.request_redraw();
            }
            if let Some(w) = &self.dock_window {
                w.request_redraw();
            }
        } else {
            if !composited && !dock_presented {
                std::thread::sleep(Duration::from_millis(4));
            }
            if let Some(deadline) = self.dock_release_at {
                event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
            } else {
                event_loop.set_control_flow(ControlFlow::Wait);
            }
        }
        if self.pending_quit || self.should_finish() {
            self.finish(event_loop);
        }
    }
}

fn main() -> std::process::ExitCode {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let cli = match parse_cli() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("[shell-launch] {e}");
            return std::process::ExitCode::from(2);
        }
    };
    let event_loop = EventLoop::<ShellUserEvent>::with_user_event()
        .build()
        .expect("event loop");
    let proxy = event_loop.create_proxy();
    let mut app = App::new(cli, proxy);
    event_loop.run_app(&mut app).expect("run_app");
    if app.exit_code == 0 {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::from(app.exit_code as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ime_composition_state_machine() {
        assert_eq!(ime_composition("", ""), None);
        assert_eq!(
            ime_composition("", "ni"),
            Some((CompositionState::Start, "ni".to_string()))
        );
        assert_eq!(
            ime_composition("ni", "nih"),
            Some((CompositionState::Update, "nih".to_string()))
        );
        assert_eq!(
            ime_composition("nih", ""),
            Some((CompositionState::End, String::new()))
        );
    }

    #[test]
    fn select_options_flatten_and_color_hex() {
        let options = vec![
            SelectElementOptionOrOptgroup::Option(servo::SelectElementOption {
                id: 0,
                label: "Alpha".into(),
                is_disabled: false,
            }),
            SelectElementOptionOrOptgroup::Optgroup {
                label: "Group".into(),
                options: vec![
                    servo::SelectElementOption {
                        id: 1,
                        label: "Beta".into(),
                        is_disabled: false,
                    },
                    servo::SelectElementOption {
                        id: 2,
                        label: "Gamma".into(),
                        is_disabled: true,
                    },
                ],
            },
        ];
        let flat = flatten_select_options(&options);
        assert_eq!(flat.len(), 3);
        assert_eq!(flat[0].value, "0");
        assert_eq!(flat[1].label, "Beta");
        assert_eq!(flat[2].value, "2");
        assert!(flat[2].disabled);
        let rgb = rgb_from_hex("#12ab34").unwrap();
        assert_eq!((rgb.red, rgb.green, rgb.blue), (0x12, 0xab, 0x34));
        assert_eq!(hex_from_rgb(rgb), "#12ab34");
        assert!(rgb_from_hex("#xyz").is_none());
        assert!(rgb_from_hex("12ab3").is_none());
        assert_eq!(palette_index("#ff0000"), Some(2));
        assert_eq!(palette_index("#FFFFFF"), Some(1));
        assert_eq!(palette_index("#123456"), None);
    }

    #[test]
    fn spool_writer_envelope_and_crc() {
        let dir =
            std::env::temp_dir().join(format!("shell-launch-spool-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dir_str = dir.to_string_lossy().to_string();
        let mut w = SpoolWriter::open(&dir_str, "test-stream").unwrap();
        let body = json!({
            "node_id": w.next_node_id(),
            "url": "https://example.com/",
            "title": "Example",
            "text": "hello",
            "actor": "human",
            "lease_epoch": 1,
        });
        let (epoch, seq) = w.write_visit(body).unwrap();
        assert_eq!((epoch, seq), (1, 1));
        drop(w);
        let seg = dir.join("test-stream").join("0000000001.jsonl");
        let text = std::fs::read_to_string(&seg).unwrap();
        let env: Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(env["stream_id"], "test-stream");
        assert_eq!(env["kind"], "visit");
        assert_eq!(env["producer_epoch"], 1);
        assert_eq!(env["event_seq"], 1);
        let body = &env["body"];
        let want = format!("{:08x}", crc32fast::hash(&canonical_json(body)));
        assert_eq!(env["crc32"], want);
        assert_eq!(
            canonical_json(&json!({ "b": 1, "a": { "z": 1, "y": 2 } })),
            b"{\"a\":{\"y\":2,\"z\":1},\"b\":1}".to_vec()
        );
        assert_eq!(body["node_id"], "n-0001-000001");
        let mut w2 = SpoolWriter::open(&dir_str, "test-stream").unwrap();
        assert_eq!(w2.epoch, 2);
        let (epoch2, seq2) = w2
            .write_visit(json!({ "url": "https://example.com/2" }))
            .unwrap();
        assert_eq!((epoch2, seq2), (2, 2));
        assert!(dir.join("test-stream").join("0000000002.jsonl").exists());
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn history_and_bookmark_filtering() {
        let history = vec![
            HistoryEntry {
                url: "https://a.example/one".into(),
                title: "Alpha".into(),
            },
            HistoryEntry {
                url: "https://b.example/two".into(),
                title: "Beta".into(),
            },
            HistoryEntry {
                url: "http://127.0.0.1:8796/red.html".into(),
                title: "Red Pane".into(),
            },
        ];
        assert_eq!(filter_history(&history, ""), vec![2, 1, 0]);
        assert_eq!(filter_history(&history, "beta"), vec![1]);
        assert_eq!(filter_history(&history, "RED.HTML"), vec![2]);
        assert!(filter_history(&history, "zzz").is_empty());
        let bookmarks = vec![
            Bookmark {
                url: "https://a.example/one".into(),
                title: "Alpha".into(),
            },
            Bookmark {
                url: "https://b.example/two".into(),
                title: "Beta".into(),
            },
        ];
        assert_eq!(filter_bookmarks(&bookmarks, ""), vec![0, 1]);
        assert_eq!(filter_bookmarks(&bookmarks, "two"), vec![1]);
        assert!(filter_bookmarks(&bookmarks, "nope").is_empty());
    }

    #[test]
    fn address_suggestions_priority_and_dedupe() {
        let history = vec![
            HistoryEntry {
                url: "https://a.example/one".into(),
                title: "Alpha".into(),
            },
            HistoryEntry {
                url: "https://b.example/two".into(),
                title: "Beta".into(),
            },
            HistoryEntry {
                url: "https://a.example/one".into(),
                title: "Alpha again".into(),
            },
        ];
        let bookmarks = vec![Bookmark {
            url: "https://b.example/two".into(),
            title: "Beta Bookmark".into(),
        }];
        assert!(address_suggestions(&history, &bookmarks, "   ").is_empty());
        let hits = address_suggestions(&history, &bookmarks, "example");
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].url, "https://b.example/two");
        assert_eq!(hits[0].source, "bookmark");
        assert_eq!(hits[1].url, "https://a.example/one");
        assert_eq!(hits[1].source, "history");
        let one = address_suggestions(&history, &bookmarks, "alpha");
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].title, "Alpha again");
        assert!(address_suggestions(&history, &bookmarks, "zzz").is_empty());
    }

    #[test]
    fn address_suggestions_typed_schemes() {
        let history = vec![HistoryEntry {
            url: "https://a.example/one".into(),
            title: "Alpha".into(),
        }];
        let bookmarks: Vec<Bookmark> = Vec::new();
        let about = address_suggestions(&history, &bookmarks, "about:blank");
        assert_eq!(about.len(), 1);
        assert_eq!(about[0].source, "typed");
        assert_eq!(about[0].url, "about:blank");
        let file = address_suggestions(&history, &bookmarks, " file:///C:/tmp/a.html ");
        assert_eq!(file.len(), 1);
        assert_eq!(file[0].source, "typed");
        assert_eq!(file[0].url, "file:///C:/tmp/a.html");
        assert!(address_suggestions(&history, &bookmarks, "red").is_empty());
    }

    #[test]
    fn normalize_url_rules() {
        assert_eq!(
            normalize_url("example.com").unwrap().as_str(),
            "https://example.com/"
        );
        assert_eq!(
            normalize_url("127.0.0.1:8080/x").unwrap().as_str(),
            "http://127.0.0.1:8080/x"
        );
        assert_eq!(
            normalize_url("https://example.com/a").unwrap().as_str(),
            "https://example.com/a"
        );
        assert_eq!(
            normalize_url("about:blank").unwrap().as_str(),
            "about:blank"
        );
        assert_eq!(
            normalize_url("file:///C:/tmp/a.html").unwrap().as_str(),
            "file:///C:/tmp/a.html"
        );
        assert_eq!(
            normalize_url("file:/C:/tmp/a.html").unwrap().as_str(),
            "file:///C:/tmp/a.html"
        );
        assert!(normalize_url("   ").is_none());
    }

    #[test]
    fn download_helpers_parse_and_names() {
        assert_eq!(base64_decode("ZG93bmxvYWQ="), Some(b"download".to_vec()));
        assert_eq!(base64_decode("QQ=="), Some(vec![b'A']));
        assert_eq!(base64_decode("!!!"), None);
        let msg = format!(
            "{DOWNLOAD_SENTINEL}{{\"name\":\"a.txt\",\"mime\":\"text/plain\",\"url\":\"http://x/y\",\"b64\":\"QQ==\"}}"
        );
        let req = DownloadRequest::parse(&msg).expect("parse");
        assert_eq!(req.name, "a.txt");
        assert_eq!(req.mime, "text/plain");
        assert_eq!(req.url, "http://x/y");
        assert_eq!(req.b64, "QQ==");
        assert!(req.error.is_empty());
        assert!(DownloadRequest::parse("plain alert").is_none());
        assert_eq!(sanitize_file_name("a/b:c*d?.txt"), "a_b_c_d_.txt");
        assert_eq!(
            download_file_name("report.txt", "http://x/other.bin"),
            "report.txt"
        );
        assert_eq!(
            download_file_name("", "http://x/dir/data.csv?x=1"),
            "data.csv"
        );
        assert_eq!(download_file_name("", "http://x/"), "download.bin");
    }
}
