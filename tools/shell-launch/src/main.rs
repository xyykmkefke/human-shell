//! human-shell · 日常入口 M1：`shell-launch [url]` 创建真实 winit 窗口，用 `ShellSession`
//! 单窗格 + 真实 Servo `RenderingContext`（进程内 `WebView`）渲染页面并合成回读。
//!
//! 用法：
//!   shell-launch [url] [--frames N] [--seconds S] [--title TEXT]
//!
//! 默认 `about:blank` 且交互运行直到关闭窗口；带 `--frames`/`--seconds` 时自动退出并输出
//! `[shell-launch] ... exit=0|1`（WSL2 Xvfb 下：`xvfb-run -a cargo run -- https://example.com/ --frames 40 --seconds 8`）。

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dpi::PhysicalSize;
use euclid::Scale;
use gleam::gl;
use servo::{RenderingContext, ServoBuilder, WebView, WebViewBuilder, WebViewDelegate};
use shell_app::ShellSession;
use shell_tiling::Rect;
use surfman::{
    Connection, ContextAttributeFlags, ContextAttributes, GLApi, GLVersion, SurfaceAccess,
    SurfaceType,
};
use url::Url;
use webrender_api::units::{DeviceIntPoint, DeviceIntRect};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowId};

const WIDTH: u32 = 800;
const HEIGHT: u32 = 600;

struct Cli {
    url: String,
    frames: Option<u32>,
    seconds: Option<u64>,
    title: Option<String>,
}

fn parse_cli() -> Result<Cli, String> {
    let mut cli = Cli {
        url: "about:blank".to_string(),
        frames: None,
        seconds: None,
        title: None,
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
            "-h" | "--help" => {
                println!(
                    "usage: shell-launch [url] [--frames N] [--seconds S] [--title TEXT]\n  url defaults to about:blank"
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
}

impl WebViewDelegate for LaunchDelegate {
    fn notify_new_frame_ready(&self, _: WebView) {
        self.frames.set(self.frames.get() + 1);
        self.dirty.set(true);
    }
    fn notify_load_status_changed(&self, _: WebView, status: servo::LoadStatus) {
        if format!("{status:?}") == "Complete" {
            self.complete.set(true);
        }
    }
}

struct App {
    cli: Cli,
    session: ShellSession,
    pane: Option<shell_tiling::PaneId>,
    window: Option<Window>,
    webview: Option<WebView>,
    servo: Option<servo::Servo>,
    context: Option<Rc<HeadlessTileContext>>,
    delegate: Option<Rc<LaunchDelegate>>,
    frames: u32,
    fences_ok: u32,
    gl_fences_ok: u32,
    started: Instant,
    exiting: bool,
    last_readback: Option<(usize, usize, usize)>,
    readback_count: u32,
    exit_code: i32,
    applied_title: Option<String>,
}

impl App {
    fn new(cli: Cli) -> Self {
        Self {
            cli,
            session: ShellSession::new(Rect::new(0.0, 0.0, WIDTH as f64, HEIGHT as f64)),
            pane: None,
            window: None,
            webview: None,
            servo: None,
            context: None,
            delegate: None,
            frames: 0,
            fences_ok: 0,
            gl_fences_ok: 0,
            started: Instant::now(),
            exiting: false,
            last_readback: None,
            readback_count: 0,
            exit_code: 0,
            applied_title: None,
        }
    }

    fn auto_exit(&self) -> bool {
        self.cli.frames.is_some() || self.cli.seconds.is_some()
    }

    fn load_complete(&self) -> bool {
        self.delegate
            .as_ref()
            .map(|d| d.complete.get())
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

    fn init_servo(&mut self) {
        let url = match Url::parse(&self.cli.url) {
            Ok(u) => u,
            Err(e) => {
                eprintln!("[shell-launch] invalid url {:?}: {e}", self.cli.url);
                self.exit_code = 2;
                self.exiting = true;
                return;
            }
        };
        let title = self.cli.title.clone().unwrap_or_else(|| url.to_string());
        let pane = self
            .session
            .open_pane("human-s1", url.as_str(), &title, "human");
        self.pane = Some(pane);

        let context = match HeadlessTileContext::new(WIDTH, HEIGHT) {
            Ok(c) => Rc::new(c),
            Err(e) => {
                eprintln!("[shell-launch] HeadlessTileContext failed: {e}");
                self.exit_code = 2;
                self.exiting = true;
                return;
            }
        };
        let mut opts = servo::Opts::default();
        opts.multiprocess = false;
        opts.hard_fail = false;
        let servo = ServoBuilder::default()
            .opts(opts)
            .preferences(servo::Preferences::default())
            .event_loop_waker(Box::new(NoopWaker))
            .build();
        let delegate = Rc::new(LaunchDelegate {
            frames: Cell::new(0),
            dirty: Cell::new(false),
            complete: Cell::new(false),
        });
        let rc: Rc<dyn RenderingContext> = context.clone();
        let webview = WebViewBuilder::new(&servo, rc)
            .url(url.clone())
            .hidpi_scale_factor(Scale::new(1.0))
            .delegate(delegate.clone())
            .build();
        self.context = Some(context);
        self.delegate = Some(delegate);
        self.webview = Some(webview);
        self.servo = Some(servo);
        self.started = Instant::now();
        println!(
            "[shell-launch] servo ready url={} title={:?} pane={}",
            url, title, pane.0
        );
    }

    fn step(&mut self) {
        let (Some(servo), Some(webview), Some(context), Some(delegate)) = (
            self.servo.as_ref(),
            self.webview.as_ref(),
            self.context.as_ref(),
            self.delegate.as_ref(),
        ) else {
            return;
        };
        servo.spin_event_loop();
        if delegate.dirty.replace(false) {
            webview.paint();
            context.present();
        }
        if let Some(pane) = self.pane {
            if let Some(fence) = self.session.present(pane) {
                let gl = context.gleam_gl_api();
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
        if let Some(page_title) = webview.page_title() {
            if !page_title.is_empty() && self.applied_title.as_deref() != Some(page_title.as_str())
            {
                if let Some(window) = &self.window {
                    window.set_title(&format!("{page_title} — shell-launch"));
                }
                self.applied_title = Some(page_title);
            }
        }
        if self.frames % 10 == 0 || self.should_finish() {
            let _ = context.make_current();
            let rect = DeviceIntRect::new(
                DeviceIntPoint::zero(),
                DeviceIntPoint::new(WIDTH as i32, HEIGHT as i32),
            );
            if let Some(img) = context.read_to_image(rect) {
                let raw = img.as_raw();
                let mut non_blank = 0usize;
                let mut red = 0usize;
                for px in raw.chunks_exact(4) {
                    let (r, g, b, a) = (px[0], px[1], px[2], px[3]);
                    if a > 0 && (r > 0 || g > 0 || b > 0) {
                        non_blank += 1;
                    }
                    if r > 180 && g < 80 && b < 80 {
                        red += 1;
                    }
                }
                self.last_readback = Some((raw.len() / 4, non_blank, red));
                self.readback_count += 1;
                if self.readback_count <= 3 {
                    println!(
                        "[shell-launch] readback pixels={} non_blank={} red={}",
                        raw.len() / 4,
                        non_blank,
                        red
                    );
                }
            }
        }
    }

    fn finish(&mut self, event_loop: &ActiveEventLoop) {
        if self.exiting {
            return;
        }
        self.exiting = true;
        let (pixels, non_blank, red) = self.last_readback.unwrap_or((0, 0, 0));
        let title = self
            .webview
            .as_ref()
            .and_then(|w| w.page_title())
            .unwrap_or_default();
        let load_status = self
            .webview
            .as_ref()
            .map(|w| format!("{:?}", w.load_status()))
            .unwrap_or_default();
        let complete = self.load_complete();
        if self.auto_exit() && self.exit_code == 0 && (non_blank == 0 || !complete) {
            self.exit_code = 1;
        }
        println!(
            "[shell-launch] frames={} fences_ok={} gl_fences_ok={} panes={} active_surfaces={} pixels={} non_blank={} red={} complete={} title={:?} load_status={:?} url={} exit={}",
            self.frames,
            self.fences_ok,
            self.gl_fences_ok,
            self.session.panes.len(),
            self.session.compositor.active_count(),
            pixels,
            non_blank,
            red,
            complete,
            title,
            load_status,
            self.cli.url,
            self.exit_code
        );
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
                .with_inner_size(LogicalSize::new(WIDTH as f64, HEIGHT as f64));
            match event_loop.create_window(attrs) {
                Ok(w) => {
                    println!("[shell-launch] window created id={:?}", w.id());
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

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => self.finish(event_loop),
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
        self.step();
        if let Some(w) = &self.window {
            w.request_redraw();
        }
        if self.should_finish() {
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
