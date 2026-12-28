//! human-shell · Gate 2 S9：winit 事件循环 + `shell-compositor` 合成面/GPU Fence + 真实 Servo
//! `RenderingContext` 直接接线（壳层进程内创建 `WebView`，渲染真实像素并回读校验）。
//!
//! 在 WSL2 Xvfb 下运行：`xvfb-run -a cargo run`（或 `Xvfb :97 & DISPLAY=:97 cargo run`）。

use std::cell::{Cell, RefCell};
use std::io::{Read, Write};
use std::net::TcpListener;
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
            Err(e) => eprintln!("[shell-servo-smoke] resize_bound_surface({size:?}) failed: {e:?}"),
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

struct SmokeDelegate {
    frames: Cell<u32>,
    dirty: Cell<bool>,
    complete: Cell<bool>,
}

impl WebViewDelegate for SmokeDelegate {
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

fn serve_page(listener: TcpListener) {
    let body = "<!doctype html><html><head><title>Shell Servo S9</title></head>\
<body style=\"margin:0;background:#ff0000\">\
<h1 style=\"color:#ffffff;margin:0;padding:24px\">Shell Servo S9</h1>\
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

struct CompositeTarget {
    fbo: gl::GLuint,
    width: i32,
    height: i32,
}

impl CompositeTarget {
    fn new(gl: &Rc<dyn gl::Gl>, width: i32, height: i32) -> Self {
        let texture = gl.gen_textures(1)[0];
        gl.bind_texture(gl::TEXTURE_2D, texture);
        gl.tex_image_2d(
            gl::TEXTURE_2D,
            0,
            gl::RGBA8 as i32,
            width,
            height,
            0,
            gl::RGBA,
            gl::UNSIGNED_BYTE,
            None,
        );
        gl.tex_parameter_i(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::NEAREST as i32);
        gl.tex_parameter_i(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::NEAREST as i32);
        let fbo = gl.gen_framebuffers(1)[0];
        gl.bind_framebuffer(gl::FRAMEBUFFER, fbo);
        gl.framebuffer_texture_2d(
            gl::FRAMEBUFFER,
            gl::COLOR_ATTACHMENT0,
            gl::TEXTURE_2D,
            texture,
            0,
        );
        gl.bind_framebuffer(gl::FRAMEBUFFER, 0);
        Self {
            fbo,
            width,
            height,
        }
    }

    fn composite(&self, gl: &Rc<dyn gl::Gl>, src_fbo: gl::GLuint) -> (usize, usize, usize, usize, usize) {
        let half_w = self.width / 2;
        let half_h = self.height / 2;
        gl.bind_framebuffer(gl::READ_FRAMEBUFFER, src_fbo);
        gl.bind_framebuffer(gl::DRAW_FRAMEBUFFER, self.fbo);
        gl.blit_framebuffer(
            0,
            0,
            self.width,
            self.height,
            0,
            0,
            half_w,
            half_h,
            gl::COLOR_BUFFER_BIT,
            gl::NEAREST,
        );
        gl.bind_framebuffer(gl::FRAMEBUFFER, self.fbo);
        gl.enable(gl::SCISSOR_TEST);
        gl.scissor(half_w, 0, half_w, half_h);
        gl.clear_color(0.1, 0.8, 0.2, 1.0);
        gl.clear(gl::COLOR_BUFFER_BIT);
        gl.scissor(0, half_h, half_w, half_h);
        gl.clear_color(0.1, 0.3, 0.9, 1.0);
        gl.clear(gl::COLOR_BUFFER_BIT);
        gl.scissor(half_w, half_h, half_w, half_h);
        gl.clear_color(0.95, 0.85, 0.1, 1.0);
        gl.clear(gl::COLOR_BUFFER_BIT);
        gl.disable(gl::SCISSOR_TEST);
        let raw = gl.read_pixels(
            0,
            0,
            self.width,
            self.height,
            gl::RGBA,
            gl::UNSIGNED_BYTE,
        );
        let mut red = 0usize;
        let mut green = 0usize;
        let mut blue = 0usize;
        let mut yellow = 0usize;
        for px in raw.chunks_exact(4) {
            let (r, g, b) = (px[0], px[1], px[2]);
            if r > 180 && g < 80 && b < 80 {
                red += 1;
            } else if g > 180 && r < 80 && b < 80 {
                green += 1;
            } else if b > 180 && r < 80 && g < 80 {
                blue += 1;
            } else if r > 200 && g > 180 && b < 80 {
                yellow += 1;
            }
        }
        gl.bind_framebuffer(gl::FRAMEBUFFER, src_fbo);
        (raw.len() / 4, red, green, blue, yellow)
    }
}

impl Drop for CompositeTarget {
    fn drop(&mut self) {
        // GL objects are released with the surfman context on process exit.
    }
}

struct App {
    session: ShellSession,
    pane: Option<shell_tiling::PaneId>,
    window: Option<Window>,
    webview: Option<WebView>,
    servo: Option<servo::Servo>,
    context: Option<Rc<HeadlessTileContext>>,
    delegate: Option<Rc<SmokeDelegate>>,
    composite: Option<CompositeTarget>,
    frames: u32,
    fences_ok: u32,
    gl_fences_ok: u32,
    started: Instant,
    exiting: bool,
    last_readback: Option<(usize, usize, usize)>,
    composite_stats: Option<(usize, usize, usize, usize, usize)>,
    readback_count: u32,
}

impl App {
    fn new() -> Self {
        Self {
            session: ShellSession::new(Rect::new(0.0, 0.0, 800.0, 600.0)),
            pane: None,
            window: None,
            webview: None,
            servo: None,
            context: None,
            delegate: None,
            composite: None,
            frames: 0,
            fences_ok: 0,
            gl_fences_ok: 0,
            started: Instant::now(),
            exiting: false,
            last_readback: None,
            composite_stats: None,
            readback_count: 0,
        }
    }

    fn init_servo(&mut self) {
        let listener = match TcpListener::bind(("127.0.0.1", 0)) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("[shell-servo-smoke] bind failed: {e}");
                return;
            }
        };
        let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
        std::thread::spawn(move || serve_page(listener));
        let url = format!("http://127.0.0.1:{port}/page.html");

        let pane = self
            .session
            .open_pane("human-s1", &url, "Shell Servo S9", "human");
        self.pane = Some(pane);
        for i in 1..=3 {
            self.session.open_pane(
                &format!("agent-a{i}-s1"),
                &url,
                &format!("Agent Pane {i}"),
                &format!("agent:a{i}"),
            );
        }

        let context = match HeadlessTileContext::new(800, 600) {
            Ok(c) => Rc::new(c),
            Err(e) => {
                eprintln!("[shell-servo-smoke] HeadlessTileContext failed: {e}");
                return;
            }
        };
        let gl = context.gleam_gl_api();
        self.composite = Some(CompositeTarget::new(&gl, 800, 600));
        let mut opts = servo::Opts::default();
        opts.multiprocess = false;
        opts.hard_fail = false;
        let servo = ServoBuilder::default()
            .opts(opts)
            .preferences(servo::Preferences::default())
            .event_loop_waker(Box::new(NoopWaker))
            .build();
        let delegate = Rc::new(SmokeDelegate {
            frames: Cell::new(0),
            dirty: Cell::new(false),
            complete: Cell::new(false),
        });
        let rc: Rc<dyn RenderingContext> = context.clone();
        let parsed = Url::parse(&url).expect("url");
        let webview = WebViewBuilder::new(&servo, rc)
            .url(parsed)
            .hidpi_scale_factor(Scale::new(1.0))
            .delegate(delegate.clone())
            .build();
        self.context = Some(context);
        self.delegate = Some(delegate);
        self.webview = Some(webview);
        self.servo = Some(servo);
        self.started = Instant::now();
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
        if self.frames % 20 == 0 {
            let _ = context.make_current();
            let gl = context.gleam_gl_api();
            if let Some(composite) = &self.composite {
                let src_fbo = context.current_framebuffer().unwrap_or(0);
                self.composite_stats = Some(composite.composite(&gl, src_fbo));
            }
            let rect = DeviceIntRect::new(DeviceIntPoint::zero(), DeviceIntPoint::new(800, 600));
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
                        "[shell-servo-smoke] readback pixels={} non_blank={} red={}",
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
        let (comp_pixels, comp_red, comp_green, comp_blue, comp_yellow) =
            self.composite_stats.unwrap_or((0, 0, 0, 0, 0));
        println!(
            "[shell-servo-smoke] frames={} fences_ok={} gl_fences_ok={} panes={} active_surfaces={} pixels={} non_blank={} red={} composite_pixels={} composite_red={} composite_green={} composite_blue={} composite_yellow={} title={:?} load_status={:?}",
            self.frames,
            self.fences_ok,
            self.gl_fences_ok,
            self.session.panes.len(),
            self.session.compositor.active_count(),
            pixels,
            non_blank,
            red,
            comp_pixels,
            comp_red,
            comp_green,
            comp_blue,
            comp_yellow,
            title,
            load_status
        );
        event_loop.exit();
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            let attrs = Window::default_attributes()
                .with_title("shell-servo-smoke")
                .with_inner_size(LogicalSize::new(800.0, 600.0));
            match event_loop.create_window(attrs) {
                Ok(w) => {
                    println!("[shell-servo-smoke] window created id={:?}", w.id());
                    self.window = Some(w);
                }
                Err(e) => {
                    eprintln!("[shell-servo-smoke] create_window failed: {e}");
                    event_loop.exit();
                    return;
                }
            }
            self.init_servo();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::RedrawRequested => {
                self.frames += 1;
                if self.started.elapsed() >= Duration::from_secs(5) && self.frames >= 5 {
                    self.finish(event_loop);
                }
            }
            _ => {},
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.step();
        if let Some(w) = &self.window {
            w.request_redraw();
        }
        if self.started.elapsed() >= Duration::from_secs(5) && self.frames >= 5 {
            self.finish(event_loop);
        }
    }
}

fn main() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let event_loop = EventLoop::new().expect("event loop");
    let mut app = App::new();
    event_loop.run_app(&mut app).expect("run_app");
}
