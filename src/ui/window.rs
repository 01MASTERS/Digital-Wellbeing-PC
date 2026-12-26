//! Hosts the interface in a window and draws it on the CPU, so no graphics driver is loaded.

use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use egui::epaint::Primitive;
use egui::{ClippedPrimitive, Context, TexturesDelta, ViewportBuilder, ViewportId, ViewportInfo};
use egui_winit::accesskit_winit::{self, WindowEvent as AccessEvent};
use egui_winit::winit::application::ApplicationHandler;
use egui_winit::winit::event::WindowEvent;
use egui_winit::winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy, OwnedDisplayHandle};
use egui_winit::winit::window::{Window, WindowId};
use egui_software_backend::{BufferMutRef, ColorFieldOrder, EguiSoftwareRender};

use super::{App, theme};
use crate::win;

type Error = Box<dyn std::error::Error>;

/// Mouse movement can ask for hundreds of frames a second; screens rarely show more than this.
const FRAME: Duration = Duration::from_micros(16_600);

enum Event {
    Repaint(Instant),
    Access(accesskit_winit::Event),
}

impl From<accesskit_winit::Event> for Event {
    fn from(event: accesskit_winit::Event) -> Self {
        Self::Access(event)
    }
}

struct Host<F> {
    settings: ViewportBuilder,
    create: Option<F>,
    proxy: EventLoopProxy<Event>,
    open: Option<Open>,
    error: Option<Error>,
}

struct Open {
    app: App,
    ctx: Context,
    window: Rc<Window>,
    surface: softbuffer::Surface<OwnedDisplayHandle, Rc<Window>>,
    renderer: EguiSoftwareRender,
    /// Image changes the renderer has not seen yet.
    textures: TexturesDelta,
    input: egui_winit::State,
    info: ViewportInfo,
    painted: Instant,
    repaint_at: Option<Instant>,
    /// What is on screen, and whether Windows still needs it drawn again.
    drawn: Vec<ClippedPrimitive>,
    stale: bool,
}

pub fn run(settings: ViewportBuilder, create: impl FnOnce(&Context) -> Result<App, Error>) -> Result<(), Error> {
    let events = EventLoop::with_user_event().build()?;
    let mut host = Host { settings, create: Some(create), proxy: events.create_proxy(), open: None, error: None };
    events.run_app(&mut host)?;
    host.error.map_or(Ok(()), Err)
}

/// Draws one frame into `pixels`, one `[u8; 4]` per pixel.
pub fn draw(
    renderer: &mut EguiSoftwareRender,
    pixels: &mut [[u8; 4]],
    [width, height]: [usize; 2],
    shapes: &[ClippedPrimitive],
    textures: &TexturesDelta,
    pixels_per_point: f32,
) {
    // The page paints its own background over all of this; it only has to be opaque.
    pixels.fill(theme::WINDOW.to_array());
    renderer.render(&mut BufferMutRef::new(pixels, width, height), shapes, textures, pixels_per_point);
}

impl Open {
    fn new(
        events: &ActiveEventLoop,
        settings: &ViewportBuilder,
        proxy: &EventLoopProxy<Event>,
        create: impl FnOnce(&Context) -> Result<App, Error>,
    ) -> Result<Self, Error> {
        let ctx = Context::default();
        // Names of apps and searches can be in any script; load a font for them only when one turns up.
        ctx.add_font_provider(Arc::new(egui_system_font_provider::SystemFontProvider::new()));
        let repaint = proxy.clone();
        ctx.set_request_repaint_callback(move |request| {
            // Fails only once the window is closing.
            let _ = repaint.send_event(Event::Repaint(Instant::now() + request.delay));
        });
        let app = create(&ctx)?;

        // Hidden until the first frame is ready, so it does not flash white.
        let window = Rc::new(egui_winit::create_window(&ctx, events, &settings.clone().with_visible(false))?);
        if let Some(window) = win::dashboard_window() {
            win::round_corners(window);
        }
        let surface = softbuffer::Surface::new(&softbuffer::Context::new(events.owned_display_handle())?, window.clone())?;
        let scale = Some(window.scale_factor() as f32);
        let mut input = egui_winit::State::new(ctx.clone(), ViewportId::ROOT, &window, scale, None, None);
        input.init_accesskit(events, &window, proxy.clone());
        let mut info = ViewportInfo::default();
        egui_winit::update_viewport_info(&mut info, &ctx, &window, true);
        let mut open = Self {
            app,
            ctx,
            window,
            surface,
            renderer: EguiSoftwareRender::new(ColorFieldOrder::Bgra),
            textures: TexturesDelta::default(),
            input,
            info,
            painted: Instant::now(),
            repaint_at: None,
            drawn: Vec::new(),
            stale: true,
        };
        open.paint()?;
        open.window.set_visible(true);
        open.window.focus_window();
        Ok(open)
    }

    fn paint(&mut self) -> Result<(), Error> {
        self.painted = Instant::now();
        egui_winit::update_viewport_info(&mut self.info, &self.ctx, &self.window, false);
        let mut input = self.input.take_egui_input(&self.window);
        input.viewports.insert(ViewportId::ROOT, self.info.clone());
        self.info.events.clear();
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(input, |ui| app.show(ui, Utc::now()));
        self.input.handle_platform_output(&self.window, output.platform_output);
        if let Some(viewport) = output.viewport_output.remove(&ViewportId::ROOT) {
            let mut unused = Vec::new(); // screenshots and synthetic clipboard events, which the app never asks for
            egui_winit::process_viewport_commands(&self.ctx, &mut self.info, viewport.commands, &self.window, &mut unused);
        }

        self.textures.append(output.textures_delta);
        let shapes = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        let stale = std::mem::replace(&mut self.stale, true);
        if !stale && self.textures.is_empty() && is_same(&shapes, &self.drawn) {
            return Ok(()); // most pointer movement changes nothing
        }
        let size = self.window.inner_size();
        let (Some(width), Some(height)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return Ok(()); // minimized
        };
        self.surface.resize(width, height)?;
        let mut buffer = self.surface.buffer_mut()?;
        let pixels = bytemuck::cast_slice_mut(&mut buffer);
        let size = [size.width as usize, size.height as usize];
        draw(&mut self.renderer, pixels, size, &shapes, &self.textures, output.pixels_per_point);
        self.textures.clear();
        self.drawn = shapes;
        self.window.pre_present_notify();
        Ok(buffer.present()?)
    }

    fn paint_by(&mut self, when: Instant) {
        self.repaint_at = Some(self.repaint_at.map_or(when, |at| at.min(when)));
    }
}

fn is_same(a: &[ClippedPrimitive], b: &[ClippedPrimitive]) -> bool {
    let mut pairs = a.iter().zip(b);
    a.len() == b.len()
        && pairs.all(|(a, b)| match (&a.primitive, &b.primitive) {
            (Primitive::Mesh(m), Primitive::Mesh(n)) => a.clip_rect == b.clip_rect && m == n,
            _ => false,
        })
}

impl<F: FnOnce(&Context) -> Result<App, Error>> ApplicationHandler<Event> for Host<F> {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        let Some(create) = self.create.take() else { return };
        match Open::new(events, &self.settings, &self.proxy, create) {
            Ok(open) => self.open = Some(open),
            Err(error) => {
                self.error = Some(error);
                events.exit();
            }
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, event: Event) {
        let Some(open) = &mut self.open else { return };
        match event {
            Event::Repaint(when) => return open.paint_by(when),
            Event::Access(event) => match event.window_event {
                AccessEvent::InitialTreeRequested => open.ctx.enable_accesskit(),
                AccessEvent::ActionRequested(request) => open.input.on_accesskit_action_request(request),
                AccessEvent::AccessibilityDeactivated => open.ctx.disable_accesskit(),
            },
        }
        open.paint_by(Instant::now());
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(open) = &mut self.open else { return };
        match event {
            WindowEvent::CloseRequested => events.exit(),
            WindowEvent::RedrawRequested => {
                if let Err(error) = open.paint() {
                    self.error = Some(error);
                    events.exit();
                } else if open.info.close_requested() {
                    events.exit();
                }
            }
            event => {
                if open.input.on_window_event(&open.window, &event).repaint {
                    open.paint_by(Instant::now());
                }
                if let WindowEvent::Resized(_) = event {
                    // While an edge is being dragged Windows runs its own loop, which skips `about_to_wait`.
                    open.stale = true;
                    open.window.request_redraw();
                }
            }
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let Some(open) = &mut self.open else { return };
        let Some(due) = open.repaint_at.map(|at| at.max(open.painted + FRAME)) else {
            return events.set_control_flow(ControlFlow::Wait);
        };
        if due <= Instant::now() {
            open.repaint_at = None;
            open.stale = false;
            open.window.request_redraw();
            events.set_control_flow(ControlFlow::Wait);
        } else {
            events.set_control_flow(ControlFlow::WaitUntil(due));
        }
    }
}
