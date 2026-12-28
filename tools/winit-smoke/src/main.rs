//! human-shell · S9/D4 部分：winit 0.30 真实窗口事件循环 + ShellSession 键位/平铺/合成面 smoke。
//!
//! 在 Xvfb（WSL2）下运行：`xvfb-run -a cargo run`；可用 `xdotool key ctrl+shift+h` 注入真实 X11 键事件。

use std::time::{Duration, Instant};

use shell_app::{Keymap, ShellSession};
use shell_tiling::Rect;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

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
}

impl App {
    fn new() -> Self {
        let mut session = ShellSession::new(Rect::new(0.0, 0.0, 800.0, 600.0));
        session.open_pane("human-s1", "https://docs.rs/servo", "Servo 文档", "human");
        Self {
            session,
            keymap: Keymap::default_map(),
            window: None,
            modifiers: ModifiersState::empty(),
            frames: 0,
            fences_ok: 0,
            actions: Vec::new(),
            started: Instant::now(),
            exit_after: Duration::from_secs(4),
            exiting: false,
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
        println!(
            "[winit-smoke] frames={} fences_ok={} panes={} active_surfaces={} actions={:?}",
            self.frames,
            self.fences_ok,
            self.session.panes.len(),
            self.session.compositor.active_count(),
            self.actions
        );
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
