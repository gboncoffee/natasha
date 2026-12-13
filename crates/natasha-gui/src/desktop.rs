//! The program's windows on the desktop: each a window of winit, drawn by
//! wgpu (through egui-wgpu), its egui fed by egui-winit, a document of its
//! own shown in it (see `Window`). No window is above the others: one
//! closed (or quit, `Ctrl+Q`, back from its first document) goes alone, and
//! the program ends with the last one.
//!
//! Each window has its own egui context, renderer and fonts; they share the
//! device of the GPU. A window is drawn when something happens in it, and
//! when egui asks for it again (an animation, `request_repaint_after`: a
//! block of shell printing, a listing read again).

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{ViewportBuilder, ViewportId, ViewportInfo};
use egui_wgpu::wgpu;
use egui_wgpu::{Renderer, RendererOptions, ScreenDescriptor, WgpuConfiguration, WgpuSetup};
use natasha_doc::index::Index;
use natasha_editor::Editor;
use natasha_text::FontSystem;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::WindowId;

use crate::{Window, theme, window_title};

/// The size the first window opens at, and the others.
const FIRST_WINDOW: [f32; 2] = [900.0, 760.0];
const OTHER_WINDOW: [f32; 2] = [820.0, 600.0];

/// What the program draws with: the GPU, found for the first window.
struct Gpu {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
}

/// A window of the desktop and what it shows.
struct Shell {
    window: Arc<winit::window::Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
    ctx: egui::Context,
    input: egui_winit::State,
    info: ViewportInfo,
    app: Window,
    /// When egui asked to be drawn again.
    repaint_at: Option<Instant>,
}

/// The program: its windows, and the document the first one opens on.
struct Program {
    gpu: Option<Gpu>,
    shells: Vec<Shell>,
    first: Option<(Editor, Index)>,
    /// Why the first window could not open.
    failed: Option<String>,
}

/// Opens a window on the document of `editor` (its index of the documents
/// known as given), and runs the program until its last window is closed.
pub fn run(editor: Editor, index: Index) -> Result<(), String> {
    let event_loop = EventLoop::new().map_err(|e| format!("cannot open the window: {e}"))?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut program = Program { gpu: None, shells: vec![], first: Some((editor, index)), failed: None };
    event_loop.run_app(&mut program).map_err(|e| e.to_string())?;
    program.failed.map_or(Ok(()), Err)
}

impl Program {
    /// Opens a window on the document of an editor; the first one also
    /// finds the GPU.
    fn open(&mut self, event_loop: &ActiveEventLoop, editor: Editor, index: Option<Index>) -> Result<(), String> {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let size = if self.gpu.is_none() { FIRST_WINDOW } else { OTHER_WINDOW };
        // The app_id names the menu entry (data/natasha.desktop), so the desktop
        // shows its icon and groups the windows under it.
        let builder = ViewportBuilder::default().with_title(window_title(&editor)).with_inner_size(size).with_app_id("natasha");
        let window = Arc::new(egui_winit::create_window(&ctx, event_loop, &builder).map_err(|e| e.to_string())?);
        let gpu = match self.gpu.take() {
            Some(gpu) => gpu,
            None => Gpu::new(event_loop, &window)?,
        };
        let shell = Shell::new(&gpu, window, ctx, event_loop, editor, index);
        self.gpu = Some(gpu);
        let shell = shell?;
        shell.window.request_redraw();
        self.shells.push(shell);
        Ok(())
    }
}

impl Gpu {
    /// The GPU that draws in `window` (and in the others, then).
    fn new(event_loop: &ActiveEventLoop, window: &Arc<winit::window::Window>) -> Result<Gpu, String> {
        let mut config = WgpuConfiguration::default();
        if let WgpuSetup::CreateNew(create) = &mut config.wgpu_setup {
            create.display_handle = Some(Box::new(event_loop.owned_display_handle()));
        }
        let instance = pollster::block_on(config.wgpu_setup.new_instance());
        let surface = instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
        let state = pollster::block_on(egui_wgpu::RenderState::create(&config, &instance, Some(&surface), RendererOptions::default()))
            .map_err(|e| format!("no GPU to draw with: {e}"))?;
        Ok(Gpu { instance, adapter: state.adapter, device: state.device, queue: state.queue })
    }
}

impl Shell {
    fn new(gpu: &Gpu, window: Arc<winit::window::Window>, ctx: egui::Context, event_loop: &ActiveEventLoop, editor: Editor, index: Option<Index>) -> Result<Shell, String> {
        let surface = gpu.instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
        let format = egui_wgpu::preferred_framebuffer_format(&surface.get_capabilities(&gpu.adapter).formats).map_err(|e| e.to_string())?;
        let size = window.inner_size();
        let mut config = surface.get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1)).ok_or("the window cannot be drawn in")?;
        config.format = format;
        config.view_formats = vec![format];
        config.present_mode = wgpu::PresentMode::AutoVsync;
        surface.configure(&gpu.device, &config);
        let renderer = Renderer::new(&gpu.device, format, RendererOptions::default());
        let max_texture = gpu.device.limits().max_texture_dimension_2d as usize;
        let input = egui_winit::State::new(ctx.clone(), ViewportId::ROOT, event_loop, Some(window.scale_factor() as f32), None, Some(max_texture));
        let mut info = ViewportInfo::default();
        egui_winit::update_viewport_info(&mut info, &ctx, &window, true);
        let fonts = FontSystem::new(theme::SANS, theme::MONO).map_err(|e| e.to_string())?;
        // Read once its panel shows, but the first one's.
        let index = index.unwrap_or_else(|| Index::docs_unread(None));
        let app = Window::new(editor, fonts, index);
        Ok(Shell { window, surface, config, renderer, ctx, input, info, app, repaint_at: None })
    }

    /// The window was resized: its surface follows.
    fn resize(&mut self, gpu: &Gpu, width: u32, height: u32) {
        if width > 0 && height > 0 {
            (self.config.width, self.config.height) = (width, height);
            self.surface.configure(&gpu.device, &self.config);
        }
    }

    /// A frame of the window: its document shown (see `Window::frame`),
    /// then drawn. Returns the documents to open in windows of their own.
    fn paint(&mut self, gpu: &Gpu) -> Vec<Editor> {
        let mut raw = self.input.take_egui_input(&self.window);
        egui_winit::update_viewport_info(&mut self.info, &self.ctx, &self.window, false);
        raw.viewports = std::iter::once((ViewportId::ROOT, self.info.clone())).collect();
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(raw, |ui| app.frame(ui));
        self.input.handle_platform_output(&self.window, std::mem::take(&mut out.platform_output));
        self.repaint_at = None;
        if let Some(viewport) = out.viewport_output.remove(&ViewportId::ROOT) {
            let mut actions = vec![];
            egui_winit::process_viewport_commands(&self.ctx, &mut self.info, viewport.commands, &self.window, &mut actions);
            // Pasting (asked by a menu): what the clipboard has comes as typed.
            if actions.iter().any(|a| matches!(a, egui_winit::ActionRequested::Paste))
                && let Some(text) = self.input.clipboard_text().filter(|t| !t.is_empty())
            {
                self.input.egui_input_mut().events.push(egui::Event::Paste(text.replace("\r\n", "\n")));
                self.window.request_redraw();
            }
            if viewport.repaint_delay < Duration::MAX {
                self.repaint_at = Instant::now().checked_add(viewport.repaint_delay);
            }
        }
        let primitives = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        self.draw(gpu, &primitives, std::mem::take(&mut out.textures_delta), out.pixels_per_point);
        self.app.editor.windows.drain(..).collect()
    }

    /// Draws what egui laid out on the window's surface.
    /// The textures egui made are made here first, whether it is drawn or
    /// not, and those it freed are freed once it is.
    fn draw(&mut self, gpu: &Gpu, primitives: &[egui::ClippedPrimitive], mut textures: egui::TexturesDelta, pixels_per_point: f32) {
        for (id, deltas) in &textures.set {
            for delta in deltas {
                self.renderer.update_texture(&gpu.device, &gpu.queue, *id, delta);
            }
        }
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) => Some(frame),
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                self.surface.configure(&gpu.device, &self.config);
                Some(frame)
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&gpu.device, &self.config);
                self.window.request_redraw();
                None
            }
            // Hidden, or late: drawn next time.
            _ => None,
        };
        if let Some(frame) = frame {
            let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
            let screen = ScreenDescriptor { size_in_pixels: [self.config.width, self.config.height], pixels_per_point };
            let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("window") });
            let commands = self.renderer.update_buffers(&gpu.device, &gpu.queue, &mut encoder, primitives, &screen);
            let [r, g, b, a] = theme::palette::CHROME.to_normalized_gamma_f32();
            {
                let mut pass = encoder
                    .begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("window"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color { r: r as f64, g: g as f64, b: b as f64, a: a as f64 }),
                                store: wgpu::StoreOp::Store,
                            },
                            depth_slice: None,
                        })],
                        ..Default::default()
                    })
                    .forget_lifetime();
                self.renderer.render(&mut pass, primitives, &screen);
            }
            gpu.queue.submit(commands.into_iter().chain([encoder.finish()]));
            self.window.pre_present_notify();
            gpu.queue.present(frame);
        }
        for id in &textures.free {
            self.renderer.free_texture(id);
        }
        textures.clear();
    }
}

impl ApplicationHandler for Program {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if let Some((editor, index)) = self.first.take()
            && let Err(e) = self.open(event_loop, editor, Some(index))
        {
            self.failed = Some(e);
            event_loop.exit();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(i) = self.shells.iter().position(|s| s.window.id() == id) else { return };
        let Some(gpu) = self.gpu.as_ref() else { return };
        let shell = &mut self.shells[i];
        let response = shell.input.on_window_event(&shell.window, &event);
        let mut opened = vec![];
        match event {
            // Closed, its document goes (unsaved changes too, as back from
            // it), and a block of shell writing to it ends.
            WindowEvent::CloseRequested | WindowEvent::Destroyed => {
                self.shells.remove(i);
            }
            WindowEvent::Resized(size) => {
                shell.resize(gpu, size.width, size.height);
                shell.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                opened = shell.paint(gpu);
                if shell.app.editor.quit {
                    self.shells.remove(i);
                }
            }
            _ => {
                if response.repaint {
                    shell.window.request_redraw();
                }
            }
        }
        for editor in opened {
            if let Err(e) = self.open(event_loop, editor, None)
                && let Some(s) = self.shells.iter_mut().find(|s| s.window.id() == id)
            {
                s.app.editor.status = format!("cannot open a window: {e}");
            }
        }
        if self.shells.is_empty() {
            event_loop.exit();
        }
    }

    /// Draws again the windows whose time came, and waits for the next.
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let mut next = None::<Instant>;
        for s in &mut self.shells {
            match s.repaint_at {
                Some(at) if at <= now => {
                    s.repaint_at = None;
                    s.window.request_redraw();
                }
                Some(at) => next = Some(next.map_or(at, |n| n.min(at))),
                None => {}
            }
        }
        event_loop.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}
