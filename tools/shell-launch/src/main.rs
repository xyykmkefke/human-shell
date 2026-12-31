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
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use dpi::PhysicalSize;
use euclid::Scale;
use gleam::gl;
use serde_json::{json, Value};
use servo::{RenderingContext, ServoBuilder, WebView, WebViewBuilder, WebViewDelegate};
use shell_app::{Action, Keymap, ShellSession};
use shell_compositor::SurfaceSpec;
use shell_hud::PaletteState;
use shell_tiling::{PaneId, Rect};
use surfman::{
    Connection, ContextAttributeFlags, ContextAttributes, GLApi, GLVersion, SurfaceAccess,
    SurfaceType,
};
use url::Url;
use webrender_api::units::{DeviceIntPoint, DeviceIntRect};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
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
            "-h" | "--help" => {
                println!(
                    "usage: shell-launch [url] [--frames N] [--seconds S] [--title TEXT]\n  \
                     [--workspace PATH] [--mcp PATH --bridge PATH --spool DIR] [--auto-release-ms N]\n  \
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
    let candidate = if t.contains("://") || t.starts_with("about:") || t.starts_with("data:") {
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

struct HeadlessTileContext {
    gleam_gl: Rc<dyn gl::Gl>,
    glow_gl: Arc<glow::Context>,
    device: RefCell<surfman::Device>,
    context: RefCell<surfman::Context>,
    size: Cell<PhysicalSize<u32>>,
}

fn s<T, E: std::fmt::Debug>(r: Result<T, E>) -> Result<T, String> {
    r.map_err(|e| format!("{e:?}"))
}

impl HeadlessTileContext {
    fn new(width: u32, height: u32) -> Result<Self, String> {
        let connection = s(Connection::new())?;
        let adapter = s(connection.create_low_power_adapter())?;
        let device = s(connection.create_device(&adapter))?;
        let gl_api = connection.gl_api();

        let flags = ContextAttributeFlags::ALPHA
            | ContextAttributeFlags::DEPTH
            | ContextAttributeFlags::STENCIL;
        let version = match gl_api {
            GLApi::GLES => GLVersion { major: 3, minor: 0 },
            GLApi::GL => GLVersion { major: 3, minor: 2 },
        };
        let descriptor =
            s(device.create_context_descriptor(&ContextAttributes { flags, version }))?;
        let mut context = s(device.create_context(&descriptor, None))?;

        let surface = s(device.create_surface(
            &context,
            SurfaceAccess::GPUOnly,
            SurfaceType::Generic {
                size: euclid::default::Size2D::new(width as i32, height as i32),
            },
        ))?;
        s(device
            .bind_surface_to_context(&mut context, surface)
            .map_err(|(e, _)| e))?;
        s(device.make_context_current(&context))?;

        let gleam_gl: Rc<dyn gl::Gl> = match gl_api {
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

        Ok(Self {
            gleam_gl,
            glow_gl: Arc::new(glow_gl),
            device: RefCell::new(device),
            context: RefCell::new(context),
            size: Cell::new(PhysicalSize::new(width, height)),
        })
    }

    fn current_framebuffer(&self) -> Option<u32> {
        let device = self.device.borrow();
        let context = self.context.borrow();
        device
            .context_surface_info(&context)
            .ok()
            .flatten()
            .and_then(|info| info.framebuffer_object)
            .map(|f| f.0.get())
    }
}

impl Drop for HeadlessTileContext {
    fn drop(&mut self) {
        let device = self.device.borrow();
        let mut context = self.context.borrow_mut();
        if let Ok(Some(mut surface)) = device.unbind_surface_from_context(&mut context) {
            let _ = device.destroy_surface(&mut context, &mut surface);
        }
        let _ = device.destroy_context(&mut context);
    }
}

impl RenderingContext for HeadlessTileContext {
    fn prepare_for_rendering(&self) {
        let fb = self.current_framebuffer().unwrap_or(0);
        self.gleam_gl.bind_framebuffer(gl::FRAMEBUFFER, fb);
    }

    fn read_to_image(&self, source_rectangle: DeviceIntRect) -> Option<servo::RgbaImage> {
        let fb = self.current_framebuffer().unwrap_or(0);
        let gl = &self.gleam_gl;
        gl.bind_framebuffer(gl::FRAMEBUFFER, fb);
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
        let mut context = self.context.borrow_mut();
        let result = self.device.borrow().resize_bound_surface(
            &mut context,
            euclid::default::Size2D::new(size.width as i32, size.height as i32),
        );
        match result {
            Ok(()) => self.size.set(size),
            Err(e) => eprintln!("[shell-launch] resize_bound_surface({size:?}) failed: {e:?}"),
        }
    }

    fn present(&self) {}

    fn make_current(&self) -> Result<(), surfman::Error> {
        let device = self.device.borrow();
        let context = self.context.borrow();
        device.make_context_current(&context)
    }

    fn gleam_gl_api(&self) -> Rc<dyn gl::Gl> {
        self.gleam_gl.clone()
    }

    fn glow_gl_api(&self) -> Arc<glow::Context> {
        self.glow_gl.clone()
    }

    fn connection(&self) -> Option<Connection> {
        Some(self.device.borrow().connection())
    }

    fn adapter(&self) -> Option<surfman::Adapter> {
        Some(self.device.borrow().adapter())
    }
}

struct NoopWaker;

impl servo::EventLoopWaker for NoopWaker {
    fn clone_box(&self) -> Box<dyn servo::EventLoopWaker> {
        Box::new(NoopWaker)
    }
    fn wake(&self) {}
}

struct LaunchDelegate {
    frames: Cell<u32>,
    dirty: Cell<bool>,
    complete: Cell<bool>,
    saw_progress: Cell<bool>,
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
    context: Rc<HeadlessTileContext>,
    delegate: Rc<LaunchDelegate>,
    webview: WebView,
}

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

fn draw_top_bar(context: &HeadlessTileContext, color: (f32, f32, f32, f32)) {
    let _ = context.make_current();
    let gl = context.gleam_gl_api();
    let fb = context.current_framebuffer().unwrap_or(0);
    let size = context.size();
    gl.bind_framebuffer(gl::FRAMEBUFFER, fb);
    gl.enable(gl::SCISSOR_TEST);
    gl.scissor(0, size.height as i32 - 4, size.width as i32, 4);
    gl.clear_color(color.0, color.1, color.2, color.3);
    gl.clear(gl::COLOR_BUFFER_BIT);
    gl.disable(gl::SCISSOR_TEST);
}

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------

enum InputMode {
    Normal,
    Address(String),
    Find(String),
    Palette,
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
}

impl App {
    fn new(cli: Cli) -> Self {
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
            ("cmd:find", "Find in Page"),
            ("cmd:split-h", "Split Horizontal"),
            ("cmd:split-v", "Split Vertical"),
            ("cmd:close", "Close Pane"),
            ("cmd:reload", "Reload Page"),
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
                let handle = std::thread::spawn(move || {
                    run_mcp_handoff(&mcp_c, &bridge_c, &spool, events_tx, release_rx)
                });
                (Some(handle), Some(events_rx), Some(release_tx))
            }
            _ => (None, None, None),
        };
        let current_url = cli.url.clone();
        Self {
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
        }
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
        let context = match HeadlessTileContext::new(width, height) {
            Ok(c) => Rc::new(c),
            Err(e) => {
                eprintln!(
                    "[shell-launch] HeadlessTileContext failed for pane {}: {e}",
                    pane.0
                );
                return;
            }
        };
        let delegate = Rc::new(LaunchDelegate {
            frames: Cell::new(0),
            dirty: Cell::new(false),
            complete: Cell::new(false),
            saw_progress: Cell::new(false),
        });
        let rc: Rc<dyn RenderingContext> = context.clone();
        let webview = WebViewBuilder::new(servo, rc)
            .url(url.clone())
            .hidpi_scale_factor(Scale::new(1.0))
            .delegate(delegate.clone())
            .build();
        log(&format!(
            "view created pane={} url={} size={}x{}",
            pane.0, url, width, height
        ));
        self.views.push(PaneView {
            pane,
            context,
            delegate,
            webview,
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
                    view.context.resize(PhysicalSize::new(w, h));
                    view.webview.resize(PhysicalSize::new(w, h));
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
            .event_loop_waker(Box::new(NoopWaker))
            .build();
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

    fn open_address(&mut self) {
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
            "cmd:find" => {
                let _ = self.session.apply_action(Action::OpenFind);
                self.mode = InputMode::Find(String::new());
                self.refresh_title();
                log("palette -> find open");
            }
            "cmd:split-h" => self.apply_action(Action::SplitHorizontal, "palette:split-h"),
            "cmd:split-v" => self.apply_action(Action::SplitVertical, "palette:split-v"),
            "cmd:close" => self.apply_action(Action::ClosePane, "palette:close"),
            "cmd:reload" => {
                let u = self.current_url.clone();
                self.navigate(&u);
            }
            "cmd:save" => self.save_workspace(),
            "cmd:quit" => {
                log("palette -> quit");
                self.pending_quit = true;
            }
            other => log(&format!("palette select session={other}")),
        }
    }

    fn run_find(&mut self, query: &str, advance: bool) {
        const FIND_JS: &str = r#"(() => {
  const q = __Q__;
  const adv = __ADV__;
  const w = window;
  if (!w.__shellFind || w.__shellFind.q !== q) { w.__shellFind = { q: q, idx: 0, count: 0 }; }
  const st = w.__shellFind;
  if (!q) return JSON.stringify({ count: 0, index: 0 });
  if (adv && st.count > 0) { st.idx = (st.idx + 1) % st.count; } else { st.idx = 0; }
  const root = document.body || document.documentElement;
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, null);
  const nodes = [];
  let node;
  while ((node = walker.nextNode())) nodes.push(node);
  let count = 0;
  let target = null;
  let off = 0;
  for (const n of nodes) {
    const t = n.nodeValue || '';
    let i = 0;
    while ((i = t.indexOf(q, i)) >= 0) {
      if (count === st.idx) { target = n; off = i; }
      count++;
      i += q.length;
    }
  }
  st.count = count;
  if (count > 0 && st.idx >= count) st.idx = 0;
  if (target) {
    try {
      const range = document.createRange();
      range.setStart(target, off);
      range.setEnd(target, Math.min(target.nodeValue.length, off + q.length));
      const sel = window.getSelection();
      if (sel) { sel.removeAllRanges(); sel.addRange(range); }
      const el = target.parentElement;
      if (el && el.scrollIntoView) el.scrollIntoView({ block: 'center' });
    } catch (e) {}
  }
  return JSON.stringify({ count: count, index: st.idx });
})()"#;
        let q_json = serde_json::to_string(query).unwrap_or_else(|_| "\"\"".into());
        let adv = if advance { "true" } else { "false" };
        let script = FIND_JS.replace("__Q__", &q_json).replace("__ADV__", adv);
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
            let scroll_y = eval_js(
                &view.webview,
                servo,
                "String(Math.round(window.scrollY))",
                800,
            )
            .and_then(|s| s.trim().parse::<i64>().ok())
            .unwrap_or(0);
            (count, index, scroll_y)
        };
        let (count, index, scroll_y) = result;
        self.session.find_open = true;
        self.find_last = Some((query.to_string(), count));
        log(&format!(
            "find query={query:?} count={count} index={index} scrollY={scroll_y}"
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
            _ => return None,
        };
        parts.push(k);
        Some(parts.join("+"))
    }

    fn on_key(&mut self, key: Key, repeat: bool) {
        if !matches!(self.mode, InputMode::Normal) {
            if self.modifiers.control_key() || self.modifiers.alt_key() {
                if let Some(chord) = self.chord(&key) {
                    if chord == "Ctrl+L" {
                        self.session.find_open = false;
                        self.session.palette_open = false;
                        self.mode = InputMode::Normal;
                        self.open_address();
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
        if repeat {
            return;
        }
        let Some(chord) = self.chord(&key) else {
            return;
        };
        if chord == "Ctrl+L" {
            self.open_address();
            return;
        }
        if let Some(action) = self.keymap.resolve(&chord) {
            self.apply_action(action, &chord);
        }
    }

    fn on_text_key(&mut self, key: Key, _repeat: bool) {
        let mode = std::mem::replace(&mut self.mode, InputMode::Normal);
        match mode {
            InputMode::Address(mut q) => {
                match &key {
                    Key::Named(NamedKey::Escape) => {
                        self.mode = InputMode::Normal;
                        log("address cancel");
                        self.refresh_title();
                        return;
                    }
                    Key::Named(NamedKey::Enter) => {
                        log(&format!("address submit raw={q:?}"));
                        self.refresh_title();
                        if !q.trim().is_empty() {
                            self.navigate(&q);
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
                            let advance = self
                                .find_last
                                .as_ref()
                                .map(|(last, _)| last == &query)
                                .unwrap_or(false);
                            self.run_find(&query, advance);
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
            InputMode::Normal => {}
        }
    }

    fn mode_color(&self) -> (f32, f32, f32, f32) {
        match self.mode {
            InputMode::Normal => (0.13, 0.15, 0.20, 1.0),
            InputMode::Address(_) => (1.0, 0.55, 0.10, 1.0),
            InputMode::Find(_) => (0.10, 0.70, 0.80, 1.0),
            InputMode::Palette => (0.60, 0.30, 0.90, 1.0),
        }
    }

    fn readback_composite(&mut self) {
        let layout = self.session.layout();
        let mut buf = vec![0u8; (WIDTH * HEIGHT * 4) as usize];
        for px in buf.chunks_exact_mut(4) {
            px[3] = 255;
        }
        let mut composited = 0usize;
        for (pane, rect) in &layout {
            let Some(view) = self.views.iter().find(|v| v.pane == *pane) else {
                continue;
            };
            let w = rect.w.round().max(1.0) as i32;
            let h = rect.h.round().max(1.0) as i32;
            let x0 = rect.x.round() as i32;
            let y0 = rect.y.round() as i32;
            let _ = view.context.make_current();
            let Some(img) = view.context.read_to_image(DeviceIntRect::new(
                DeviceIntPoint::zero(),
                DeviceIntPoint::new(w, h),
            )) else {
                continue;
            };
            composited += 1;
            let raw = img.as_raw();
            let sw = w as usize;
            let sh = h as usize;

            for row in 0..sh {
                let dy = y0 + row as i32;
                if dy < 0 || dy >= HEIGHT as i32 {
                    continue;
                }
                let src_start = row * sw * 4;
                if src_start + sw * 4 > raw.len() {
                    break;
                }
                let dx0 = x0.max(0);
                let dx1 = (x0 + sw as i32).min(WIDTH as i32);
                let copy_len = ((dx1 - dx0) * 4) as usize;
                if copy_len == 0 {
                    continue;
                }
                let src_off = ((dx0 - x0) * 4) as usize;
                let dst_off = ((dy as usize) * WIDTH as usize + dx0 as usize) * 4;
                buf[dst_off..dst_off + copy_len]
                    .copy_from_slice(&raw[src_start + src_off..src_start + src_off + copy_len]);
            }
        }
        let mut non_blank = 0usize;
        let mut red = 0usize;
        let mut blue = 0usize;
        for px in buf.chunks_exact(4) {
            let (r, g, b, a) = (px[0], px[1], px[2], px[3]);
            if a > 0 && (r > 0 || g > 0 || b > 0) {
                non_blank += 1;
            }
            if r > 180 && g < 80 && b < 80 {
                red += 1;
            }
            if b > 180 && r < 80 && g < 80 {
                blue += 1;
            }
        }
        self.last_readback = Some((buf.len() / 4, non_blank, red));
        self.last_blue = blue;
        self.readback_count += 1;
        let sig = (self.views.len(), composited, red > 0, blue > 0);
        if self.readback_count <= 3 || self.last_sig != Some(sig) {
            self.last_sig = Some(sig);
            log(&format!(
                "composite views={} panes={} composited={} pixels={} non_blank={} red={} blue={}",
                self.views.len(),
                layout.len(),
                composited,
                buf.len() / 4,
                non_blank,
                red,
                blue
            ));
        }
    }

    fn drain_events(&mut self, event_loop: &ActiveEventLoop) {
        let events: Vec<ShellEvent> = match &self.events_rx {
            Some(rx) => rx.try_iter().collect(),
            None => return,
        };
        for event in events {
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
            log("dock window closed");
        }
    }

    fn step(&mut self) {
        let Some(servo) = self.servo.take() else {
            return;
        };
        let focused = self.focused_pane();
        let bar_color = self.mode_color();
        servo.spin_event_loop();
        for view in self.views.iter_mut() {
            if view.delegate.dirty.replace(false) {
                view.webview.paint();
                view.context.present();
                if view.pane == focused {
                    draw_top_bar(&view.context, bar_color);
                }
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
        if matches!(self.mode, InputMode::Normal) {
            if let Some(view) = self.views.iter().find(|v| v.pane == focused) {
                if let Some(page_title) = view.webview.page_title() {
                    if !page_title.is_empty() {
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
        if self.frames % 10 == 0 || self.should_finish() {
            self.readback_composite();
        }
        self.servo = Some(servo);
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
            "frames={} fences_ok={} gl_fences_ok={} panes={} views={} focused={} active_surfaces={} pixels={} non_blank={} red={} blue={} complete={} title={:?} load_status={:?} url={} find={} handoff={} exit={}",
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
            self.exit_code
        ));
        event_loop.exit();
    }
}

impl ApplicationHandler for App {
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
            WindowEvent::Resized(size) => {
                if (size.width, size.height) != (WIDTH, HEIGHT) && self.readback_count == 0 {
                    log(&format!(
                        "window resized physical={}x{} (offscreen canvas stays {WIDTH}x{HEIGHT})",
                        size.width, size.height
                    ));
                }
            }
            WindowEvent::RedrawRequested => {
                self.frames += 1;
                if self.should_finish() {
                    self.finish(event_loop);
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.drain_events(event_loop);
        self.tick_dock_release();
        self.step();
        if let Some(w) = &self.window {
            w.request_redraw();
        }
        if let Some(w) = &self.dock_window {
            w.request_redraw();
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
    let event_loop = EventLoop::new().expect("event loop");
    let mut app = App::new(cli);
    event_loop.run_app(&mut app).expect("run_app");
    if app.exit_code == 0 {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::from(app.exit_code as u8)
    }
}
