//! human-shell · S9/D4 部分：winit 0.30 真实窗口事件循环 + ShellSession 键位/平铺/合成面 smoke。
//!
//! 在 Xvfb（WSL2）下运行：`xvfb-run -a cargo run`；可用 `xdotool key ctrl+shift+h` 注入真实 X11 键事件。
//! 设置 `WINIT_SMOKE_MCP=<browserd-mcp 路径>` 与 `WINIT_SMOKE_BRIDGE=<servo-bridge 路径>` 时，
//! 额外经 `browserd-mcp` 控制面驱动真实 Servo `WebView`（D4 部分）。

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use shell_app::{Keymap, ShellSession};
use shell_tiling::Rect;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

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
            .env("BROWSERD_WHITELIST", "human-s1")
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

fn run_mcp_smoke(mcp: &str, bridge: &str, spool: &str) -> String {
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
    format!(
        "title={} nodes={} redacted={} leaked={} heading={}",
        nav["title"], nodes.len(), redacted, leaked, has_heading
    )
}

struct App {
    session: ShellSession,
    keymap: Keymap,
    window: Option<Window>,
    modifiers: ModifiersState,
    frames: u32,
    fences_ok: u32,
    actions: Vec<String>,
    started: Instant,
    exit_after: Duration,
    exiting: bool,
    mcp: Option<JoinHandle<String>>,
    mcp_summary: Option<String>,
}

impl App {
    fn new() -> Self {
        let mut session = ShellSession::new(Rect::new(0.0, 0.0, 800.0, 600.0));
        session.open_pane("human-s1", "https://docs.rs/servo", "Servo 文档", "human");
        let mcp = match (
            std::env::var("WINIT_SMOKE_MCP"),
            std::env::var("WINIT_SMOKE_BRIDGE"),
        ) {
            (Ok(mcp), Ok(bridge)) if !mcp.is_empty() && !bridge.is_empty() => {
                let spool = std::env::var("WINIT_SMOKE_SPOOL")
                    .unwrap_or_else(|_| "/tmp/winit-smoke-spool".to_string());
                let _ = std::fs::create_dir_all(&spool);
                Some(std::thread::spawn(move || {
                    run_mcp_smoke(&mcp, &bridge, &spool)
                }))
            }
            _ => None,
        };
        let exit_after = if mcp.is_some() {
            Duration::from_secs(12)
        } else {
            Duration::from_secs(4)
        };
        Self {
            session,
            keymap: Keymap::default_map(),
            window: None,
            modifiers: ModifiersState::empty(),
            frames: 0,
            fences_ok: 0,
            actions: Vec::new(),
            started: Instant::now(),
            exit_after,
            exiting: false,
            mcp,
            mcp_summary: None,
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
                    self.window = Some(w);
                }
                Err(e) => {
                    eprintln!("[winit-smoke] create_window failed: {e}");
                    event_loop.exit();
                }
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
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
        if let Some(w) = &self.window {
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
