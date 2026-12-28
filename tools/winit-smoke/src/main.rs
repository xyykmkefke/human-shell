//! human-shell · S9/D4 部分：winit 0.30 真实窗口事件循环 + ShellSession 键位/平铺/合成面 smoke。
//!
//! 在 Xvfb（WSL2）下运行：`xvfb-run -a cargo run`；可用 `xdotool key ctrl+shift+h` 注入真实 X11 键事件。
//! 设置 `WINIT_SMOKE_MCP=<browserd-mcp 路径>` 与 `WINIT_SMOKE_BRIDGE=<servo-bridge 路径>` 时，
//! 额外经 `browserd-mcp` 控制面驱动真实 Servo `WebView`，并验证
//! `Handoff-Suspended` → `Handoff Dock` 浮窗 → 人类释放 → `handoff.release` 控制面闭环（D4 部分）。

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use shell_app::{Keymap, ShellSession};
use shell_tiling::Rect;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::raw_window_handle::HasWindowHandle;
use winit::window::{Window, WindowId};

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
            .env("BROWSERD_STREAM", "winit-smoke")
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

fn serve_page(listener: TcpListener) {
    let body = "<!doctype html><html><head><title>Winit Shell E2E</title></head>\
<body><h1>真实 Servo 在壳层窗格中</h1>\
<p id=\"p\">Servo 渲染管线与沙箱隔离 password=hunter2</p>\
<button id=\"btn\" onclick=\"document.body.insertAdjacentHTML('beforeend','<p id=after>clicked-by-winit</p>')\">Go</button>\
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

fn run_mcp_smoke(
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
    std::thread::spawn(move || serve_page(listener));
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
            "request_id": "winit-c1",
        }),
    );
    match created {
        Ok(v) => println!("[winit-smoke] mcp session.create ok owner={}", v["owner"]),
        Err(e) => return format!("session.create failed: {e}"),
    }
    let url = format!("http://127.0.0.1:{port}/page.html");
    let nav = client.call(
        "navigate",
        json!({
            "_capability_token": human,
            "session_id": "human-s1",
            "url": url,
            "lease_epoch": 1,
            "request_id": "winit-n1",
        }),
    );
    let nav = match nav {
        Ok(v) => v,
        Err(e) => return format!("navigate failed: {e}"),
    };
    println!(
        "[winit-smoke] mcp navigate title={} load_status={}",
        nav["title"], nav["load_status"]
    );
    let tree = client.call(
        "semantic.get_tree",
        json!({ "_capability_token": human, "session_id": "human-s1" }),
    );
    let tree = match tree {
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
    let has_heading = names.iter().any(|n| n.contains("真实 Servo 在壳层窗格中"));
    println!(
        "[winit-smoke] mcp semantic.get_tree nodes={} redacted={} leaked={} heading={}",
        nodes.len(),
        redacted,
        leaked,
        has_heading
    );

    // Agent 会话：域白名单只允许 docs.rs，导航到本地页面 → 出口 PEP 挂起为 Handoff-Suspended
    let agent_created = client.call(
        "session.create",
        json!({
            "_capability_token": agent,
            "session_id": "agent-a7-s1",
            "agent_id": "a7",
            "domains": ["docs.rs"],
            "lease_epoch": 1,
            "request_id": "winit-a1",
        }),
    );
    match agent_created {
        Ok(v) => println!(
            "[winit-smoke] mcp agent session.create owner={} whitelist={}",
            v["owner"], v["policy"]["domain_whitelist"]
        ),
        Err(e) => return format!("agent session.create failed: {e}"),
    }
    let blocked = client.call(
        "navigate",
        json!({
            "_capability_token": agent,
            "session_id": "agent-a7-s1",
            "url": url,
            "lease_epoch": 1,
            "request_id": "winit-a2",
        }),
    );
    let reason = match blocked {
        Ok(v) => return format!("agent navigate unexpectedly allowed: {v}"),
        Err(e) => {
            println!("[winit-smoke] mcp agent navigate blocked: {e}");
            e
        }
    };
    let _ = events.send(ShellEvent::AgentSuspended {
        session_id: "agent-a7-s1".to_string(),
        reason,
        url: url.clone(),
    });
    if release_rx.recv_timeout(Duration::from_secs(8)).is_err() {
        return "timed out waiting for shell handoff.release".to_string();
    }
    let released = client.call(
        "handoff.release",
        json!({ "_capability_token": human, "session_id": "agent-a7-s1" }),
    );
    let released = match released {
        Ok(v) => v,
        Err(e) => return format!("handoff.release failed: {e}"),
    };
    println!(
        "[winit-smoke] mcp handoff.release released={} was_suspended={} owner={}",
        released["released"], released["was_suspended"], released["owner"]
    );
    let list = client.call("session.list", json!({ "_capability_token": human }));
    let list = match list {
        Ok(v) => v,
        Err(e) => return format!("session.list failed: {e}"),
    };
    let agent_state = list["sessions"]
        .as_array()
        .and_then(|a| a.iter().find(|s| s["session_id"] == "agent-a7-s1"))
        .cloned()
        .unwrap_or(Value::Null);
    let restored = agent_state["owner"] == "human" && agent_state["handoff_suspended"].is_null();
    println!(
        "[winit-smoke] mcp session.list agent-a7-s1 owner={} handoff_suspended={} restored={}",
        agent_state["owner"], agent_state["handoff_suspended"], restored
    );
    let summary = format!(
        "title={} nodes={} redacted={} leaked={} heading={} released={} was_suspended={} restored={}",
        nav["title"],
        nodes.len(),
        redacted,
        leaked,
        has_heading,
        released["released"],
        released["was_suspended"],
        restored
    );
    let _ = events.send(ShellEvent::ReleaseDone {
        summary: summary.clone(),
    });
    summary
}

#[cfg(target_os = "linux")]
type DockConnection = surfman::x11::connection::Connection;
#[cfg(target_os = "linux")]
type DockDevice = surfman::x11::device::Device;
#[cfg(target_os = "linux")]
type DockContext = surfman::x11::context::Context;
#[cfg(not(target_os = "linux"))]
type DockConnection = surfman::Connection;
#[cfg(not(target_os = "linux"))]
type DockDevice = surfman::Device;
#[cfg(not(target_os = "linux"))]
type DockContext = surfman::Context;

struct DockRenderer {
    device: DockDevice,
    context: DockContext,
    gl: Rc<dyn gleam::gl::Gl>,
    width: i32,
    height: i32,
    frames: u32,
    highlight_pixels: usize,
    total_pixels: usize,
}

impl DockRenderer {
    fn new(window: &Window) -> Result<Self, String> {
        let connection = DockConnection::new().map_err(|e| format!("{e:?}"))?;
        let adapter = connection
            .create_low_power_adapter()
            .map_err(|e| format!("{e:?}"))?;
        let device = connection
            .create_device(&adapter)
            .map_err(|e| format!("{e:?}"))?;
        let gl_api = connection.gl_api();
        let version = match gl_api {
            surfman::GLApi::GLES => surfman::GLVersion { major: 3, minor: 0 },
            surfman::GLApi::GL => surfman::GLVersion { major: 3, minor: 2 },
        };
        let descriptor = device
            .create_context_descriptor(&surfman::ContextAttributes {
                flags: surfman::ContextAttributeFlags::ALPHA,
                version,
            })
            .map_err(|e| format!("{e:?}"))?;
        let mut context = device
            .create_context(&descriptor, None)
            .map_err(|e| format!("{e:?}"))?;
        let size = window.inner_size();
        let (width, height) = (size.width.max(1) as i32, size.height.max(1) as i32);
        let handle = match window.window_handle() {
            Ok(h) => h,
            Err(e) => {
                let _ = device.destroy_context(&mut context);
                return Err(format!("window_handle: {e:?}"));
            }
        };
        let native_widget = match connection.create_native_widget_from_window_handle(
            handle,
            euclid::default::Size2D::new(width, height),
        ) {
            Ok(w) => w,
            Err(e) => {
                let _ = device.destroy_context(&mut context);
                return Err(format!("native_widget: {e:?}"));
            }
        };
        let surface = match device.create_surface(
            &context,
            surfman::SurfaceAccess::GPUOnly,
            surfman::SurfaceType::Widget { native_widget },
        ) {
            Ok(s) => s,
            Err(e) => {
                let _ = device.destroy_context(&mut context);
                return Err(format!("create_surface: {e:?}"));
            }
        };
        if let Err((e, mut surface)) = device.bind_surface_to_context(&mut context, surface) {
            let _ = device.destroy_surface(&mut context, &mut surface);
            let _ = device.destroy_context(&mut context);
            return Err(format!("bind_surface_to_context: {e:?}"));
        }
        if let Err(e) = device.make_context_current(&context) {
            if let Ok(Some(mut surface)) = device.unbind_surface_from_context(&mut context) {
                let _ = device.destroy_surface(&mut context, &mut surface);
            }
            let _ = device.destroy_context(&mut context);
            return Err(format!("make_context_current: {e:?}"));
        }
        let gl: Rc<dyn gleam::gl::Gl> = match gl_api {
            surfman::GLApi::GL => unsafe {
                gleam::gl::GlFns::load_with(|name| device.get_proc_address(&context, name))
            },
            surfman::GLApi::GLES => unsafe {
                gleam::gl::GlesFns::load_with(|name| device.get_proc_address(&context, name))
            },
        };
        Ok(Self {
            device,
            context,
            gl,
            width,
            height,
            frames: 0,
            highlight_pixels: 0,
            total_pixels: 0,
        })
    }

    fn draw(&mut self) {
        if self.frames > 0 {
            return;
        }
        let gl = &self.gl;
        gl.viewport(0, 0, self.width, self.height);
        gl.clear_color(0.07, 0.08, 0.11, 1.0);
        gl.clear(gleam::gl::COLOR_BUFFER_BIT);
        gl.enable(gleam::gl::SCISSOR_TEST);
        gl.scissor(0, self.height - 10, self.width, 10);
        gl.clear_color(1.0, 0.72, 0.16, 1.0);
        gl.clear(gleam::gl::COLOR_BUFFER_BIT);
        gl.scissor(0, 0, 12, self.height);
        gl.clear(gleam::gl::COLOR_BUFFER_BIT);
        gl.disable(gleam::gl::SCISSOR_TEST);
        self.readback();
        self.frames += 1;
        let _ = self.device.present_bound_surface(&mut self.context);
    }

    fn readback(&mut self) {
        let raw = self.gl.read_pixels(
            0,
            0,
            self.width,
            self.height,
            gleam::gl::RGBA,
            gleam::gl::UNSIGNED_BYTE,
        );
        let mut highlight = 0usize;
        for px in raw.chunks_exact(4) {
            if px[0] > 200 && px[1] > 150 && px[2] < 100 {
                highlight += 1;
            }
        }
        self.highlight_pixels = highlight;
        self.total_pixels = raw.len() / 4;
    }
}

impl Drop for DockRenderer {
    fn drop(&mut self) {
        let _ = self.device.make_context_current(&self.context);
        if let Ok(Some(mut surface)) = self.device.unbind_surface_from_context(&mut self.context) {
            let _ = self.device.destroy_surface(&mut self.context, &mut surface);
        }
        let _ = self.device.destroy_context(&mut self.context);
    }
}

struct App {
    session: ShellSession,
    keymap: Keymap,
    window: Option<Window>,
    main_window_id: Option<WindowId>,
    dock_window: Option<Window>,
    dock_renderer: Option<DockRenderer>,
    dock_session: Option<String>,
    dock_release_at: Option<Instant>,
    modifiers: ModifiersState,
    frames: u32,
    fences_ok: u32,
    actions: Vec<String>,
    started: Instant,
    exit_after: Duration,
    exiting: bool,
    events_rx: Option<Receiver<ShellEvent>>,
    release_tx: Option<Sender<()>>,
    mcp: Option<JoinHandle<String>>,
    mcp_summary: Option<String>,
    ime_mode: bool,
    ime_preedit: u32,
    ime_commit: u32,
    ime_last_preedit: String,
    ime_last_commit: String,
}

impl App {
    fn new() -> Self {
        let mut session = ShellSession::new(Rect::new(0.0, 0.0, 800.0, 600.0));
        session.open_pane("human-s1", "https://docs.rs/servo", "Servo 文档", "human");
        session.delegate_to_agent("a7", "选中文本");
        let (mcp, events_rx, release_tx) = match (
            std::env::var("WINIT_SMOKE_MCP"),
            std::env::var("WINIT_SMOKE_BRIDGE"),
        ) {
            (Ok(mcp), Ok(bridge)) if !mcp.is_empty() && !bridge.is_empty() => {
                let spool = std::env::var("WINIT_SMOKE_SPOOL")
                    .unwrap_or_else(|_| "/tmp/winit-smoke-spool".to_string());
                let _ = std::fs::create_dir_all(&spool);
                let (events_tx, events_rx) = mpsc::channel();
                let (release_tx, release_rx) = mpsc::channel();
                let handle = std::thread::spawn(move || {
                    run_mcp_smoke(&mcp, &bridge, &spool, events_tx, release_rx)
                });
                (Some(handle), Some(events_rx), Some(release_tx))
            }
            _ => (None, None, None),
        };
        let ime_mode = std::env::var("WINIT_SMOKE_IME").is_ok();
        let exit_after = if ime_mode {
            Duration::from_secs(10)
        } else if mcp.is_some() {
            Duration::from_secs(15)
        } else {
            Duration::from_secs(4)
        };
        Self {
            session,
            keymap: Keymap::default_map(),
            window: None,
            main_window_id: None,
            dock_window: None,
            dock_renderer: None,
            dock_session: None,
            dock_release_at: None,
            modifiers: ModifiersState::empty(),
            frames: 0,
            fences_ok: 0,
            actions: Vec::new(),
            started: Instant::now(),
            exit_after,
            exiting: false,
            events_rx,
            release_tx,
            mcp,
            mcp_summary: None,
            ime_mode,
            ime_preedit: 0,
            ime_commit: 0,
            ime_last_preedit: String::new(),
            ime_last_commit: String::new(),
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

    fn drain_events(&mut self, event_loop: &ActiveEventLoop) {
        let Some(rx) = &self.events_rx else { return };
        let events: Vec<ShellEvent> = rx.try_iter().collect();
        for event in events {
            match event {
                ShellEvent::AgentSuspended {
                    session_id,
                    reason,
                    url,
                } => {
                    self.session.on_handoff_suspended(&session_id, &reason, &url);
                    for e in self.session.dock.entries() {
                        println!(
                            "[winit-smoke] dock entry session={} pane={:?} highlighted={} reason={}",
                            e.session_id, e.pane, e.highlighted, e.reason
                        );
                    }
                    let attrs = Window::default_attributes()
                        .with_title("Handoff Dock")
                        .with_inner_size(LogicalSize::new(360.0, 120.0))
                        .with_position(LogicalPosition::new(420.0, 20.0));
                    match event_loop.create_window(attrs) {
                        Ok(w) => {
                            println!("[winit-smoke] dock window created id={:?}", w.id());
                            match DockRenderer::new(&w) {
                                Ok(mut r) => {
                                    println!(
                                        "[winit-smoke] dock renderer ready size={}x{}",
                                        r.width, r.height
                                    );
                                    r.draw();
                                    self.dock_renderer = Some(r);
                                }
                                Err(e) => eprintln!("[winit-smoke] dock renderer failed: {e}"),
                            }
                            self.dock_window = Some(w);
                        }
                        Err(e) => eprintln!("[winit-smoke] dock window failed: {e}"),
                    }
                    self.dock_session = Some(session_id);
                    self.dock_release_at = Some(Instant::now() + Duration::from_millis(1500));
                }
                ShellEvent::ReleaseDone { summary } => {
                    println!("[winit-smoke] mcp handoff summary: {summary}");
                }
            }
        }
    }

    fn tick_dock_release(&mut self) {
        let Some(deadline) = self.dock_release_at else { return };
        if Instant::now() < deadline {
            return;
        }
        self.dock_release_at = None;
        if let Some(session_id) = self.dock_session.take() {
            let action = self.session.release_handoff(&session_id);
            println!(
                "[winit-smoke] dock release action={:?} entries={}",
                action,
                self.session.dock.entries().len()
            );
            if let Some(tx) = &self.release_tx {
                let _ = tx.send(());
            }
        }
        if let Some(r) = self.dock_renderer.take() {
            println!(
                "[winit-smoke] dock renderer frames={} highlight_pixels={} total_pixels={}",
                r.frames, r.highlight_pixels, r.total_pixels
            );
            drop(r);
        }
        if let Some(w) = self.dock_window.take() {
            drop(w);
            println!("[winit-smoke] dock window closed");
        }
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
        println!(
            "[winit-smoke] frames={} fences_ok={} panes={} active_surfaces={} actions={:?}",
            self.frames,
            self.fences_ok,
            self.session.panes.len(),
            self.session.compositor.active_count(),
            self.actions
        );
        if let Some(summary) = &self.mcp_summary {
            println!("[winit-smoke] mcp summary: {summary}");
        }
        if self.ime_mode {
            println!(
                "[winit-smoke] ime summary preedit_count={} commit_count={} last_preedit={:?} last_commit={:?}",
                self.ime_preedit, self.ime_commit, self.ime_last_preedit, self.ime_last_commit
            );
        }
        event_loop.exit();
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            let attrs = Window::default_attributes()
                .with_title("human-shell winit smoke")
                .with_inner_size(LogicalSize::new(800.0, 600.0));
            match event_loop.create_window(attrs) {
                Ok(w) => {
                    println!("[winit-smoke] window created id={:?}", w.id());
                    if self.ime_mode {
                        w.set_ime_allowed(true);
                        w.set_ime_cursor_area(
                            LogicalPosition::new(100.0, 100.0),
                            LogicalSize::new(2.0, 20.0),
                        );
                        println!("[winit-smoke] ime enabled cursor_area=(100,100)");
                    }
                    self.main_window_id = Some(w.id());
                    self.window = Some(w);
                }
                Err(e) => {
                    eprintln!("[winit-smoke] create_window failed: {e}");
                    event_loop.exit();
                }
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if Some(id) == self.dock_window.as_ref().map(|w| w.id()) {
            if let WindowEvent::RedrawRequested = event {
                if let Some(r) = self.dock_renderer.as_mut() {
                    r.draw();
                }
            }
            return;
        }
        if Some(id) != self.main_window_id {
            return;
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::Ime(ime) => match ime {
                winit::event::Ime::Enabled => println!("[winit-smoke] ime event=Enabled"),
                winit::event::Ime::Disabled => println!("[winit-smoke] ime event=Disabled"),
                winit::event::Ime::Preedit(text, cursor) => {
                    self.ime_preedit += 1;
                    self.ime_last_preedit = text.clone();
                    println!("[winit-smoke] ime preedit={text:?} cursor={cursor:?}");
                }
                winit::event::Ime::Commit(text) => {
                    self.ime_commit += 1;
                    self.ime_last_commit = text.clone();
                    println!("[winit-smoke] ime commit={text:?}");
                }
            },
            WindowEvent::Resized(size) => {
                self.session.window =
                    Rect::new(0.0, 0.0, size.width as f64, size.height as f64);
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        logical_key,
                        state: ElementState::Pressed,
                        repeat: false,
                        ..
                    },
                ..
            } => {
                if let Some(chord) = self.chord(&logical_key) {
                    if let Some(action) = self.keymap.resolve(&chord) {
                        let ok = self.session.apply_action(action);
                        self.actions.push(format!("{chord}->{action:?}:{ok}"));
                        println!(
                            "[winit-smoke] key {chord} -> {action:?} ok={ok} panes={}",
                            self.session.panes.len()
                        );
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                self.frames += 1;
                if let Some(pane) = self
                    .session
                    .panes
                    .iter()
                    .rev()
                    .find(|p| self.session.compositor.surface(p.pane).is_some())
                    .map(|p| p.pane)
                {
                    if let Some(fence) = self.session.present(pane) {
                        if self.session.wait_fence(fence) {
                            self.fences_ok += 1;
                        }
                    }
                }
                if self.started.elapsed() >= self.exit_after && self.frames >= 5 {
                    self.finish(event_loop);
                }
            }
            _ => {},
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.drain_events(event_loop);
        self.tick_dock_release();
        if let Some(w) = &self.window {
            w.request_redraw();
        }
        if let Some(w) = &self.dock_window {
            w.request_redraw();
        }
        if self.started.elapsed() >= self.exit_after && self.frames >= 5 {
            self.finish(event_loop);
        }
    }
}

fn main() {
    let event_loop = EventLoop::new().expect("event loop");
    let mut app = App::new();
    event_loop.run_app(&mut app).expect("run_app");
}
