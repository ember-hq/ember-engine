//! The loop: a window opened with winit, a game run in it frame by
//! frame.
//!
//! winit calls back: the window can be made only once the application
//! has resumed, and a frame is drawn when the window is asked to redraw.
//! So the game is built on the first resume, and every redraw is one
//! `FrameDriver::frame`. Frames are paced by the display (the renderer
//! presents with vertical sync).

use std::sync::Arc;
use std::time::{Duration, Instant};

use ember_core::math::Rect;
use ember_core::{Color, CursorIcon, Image, MainLoop, PlatformRequest};
use ember_gamepads::Gamepads;
use ember_input::{Input, InputSink};
use ember_render_wgpu::{WgpuRenderer, WindowLink};
use ember_servers::host::{FetchStep, Fetched, FrameDriver, HostWindow, WindowIcon};
use ember_servers::{RenderingServer, WindowConfig};
use glam::Vec2;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Fullscreen, Window, WindowId};

use crate::input::Events;
use crate::system::System;

/// Dev aid, as under macroquad: with `EMBER_SCREENSHOT=out.png` set,
/// frame `EMBER_SCREENSHOT_FRAME` (default 30) is saved to that PNG and
/// the game stops, so a window's look can be checked from a script.
struct Screenshot {
    path: String,
    frame: u32,
}

impl Screenshot {
    fn from_env() -> Option<Self> {
        let path = std::env::var("EMBER_SCREENSHOT").ok()?;
        let frame = std::env::var("EMBER_SCREENSHOT_FRAME")
            .ok()
            .and_then(|f| f.parse().ok())
            .unwrap_or(30);
        Some(Self { path, frame })
    }
}

fn save_png(path: &str, image: &ember_core::Image) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut encoder =
        png::Encoder::new(std::io::BufWriter::new(file), image.width(), image.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer
        .write_image_data(image.as_bytes())
        .map_err(|e| e.to_string())
}

/// How long the loop waits between frames while the window is hidden
/// or minimised.
const UNSEEN_FRAME: Duration = Duration::from_millis(16);

/// The frames of a window nobody sees: one every [`UNSEEN_FRAME`].
///
/// The display paces a window that is seen. One that is hidden or
/// minimised is not paced: its frame is over at once, and the loop
/// would spin a whole core. So the loop waits, and asks for a redraw
/// only when a frame is due: asking wakes the loop there and then, and
/// a wait with a redraw asked each pass is no wait at all.
struct UnseenPace {
    due: Instant,
}

impl UnseenPace {
    /// With its first frame due at `now`.
    fn from(now: Instant) -> Self {
        Self { due: now }
    }

    /// Whether a frame is due at `now`, and until when the loop waits.
    fn step(&mut self, now: Instant) -> (bool, Instant) {
        let due = now >= self.due;
        if due {
            self.due = now + UNSEEN_FRAME;
        }
        (due, self.due)
    }
}

/// Whether the window's surface is as large as its pixels. With
/// `high_dpi` off a game draws one pixel to a unit, as under macroquad;
/// only macOS can stretch such a surface over a denser window, so
/// elsewhere the surface always has the window's own pixels.
fn dense(config: &WindowConfig) -> bool {
    config.high_dpi || !cfg!(target_os = "macos")
}

/// The open window, as the frame driver asks about it.
struct WinitWindow {
    window: Arc<Window>,
    link: WindowLink,
    events: Events,
    pads: Gamepads,
    system: System,
    last: Instant,
    close: bool,
    dense: bool,
    /// The least a frame lasts, when the game capped its rate.
    floor: Option<Duration>,
    /// The pointer's shape now: a request for the same one is not sent
    /// to the window again.
    cursor: CursorIcon,
}

impl WinitWindow {
    /// The surface's size in pixels and its pixels to a unit.
    fn surface(&self) -> (u32, u32, f32) {
        let size = self.window.inner_size();
        let factor = self.window.scale_factor() as f32;
        if self.dense {
            (size.width, size.height, factor)
        } else {
            let logical = size.to_logical::<f32>(f64::from(factor));
            (
                logical.width.round() as u32,
                logical.height.round() as u32,
                1.0,
            )
        }
    }

    /// Tell the renderer and the input of the window's size.
    fn follow_size(&mut self) {
        let (width, height, scale) = self.surface();
        self.link.resize(width, height, scale);
        // The pointer arrives in the window's pixels either way.
        self.events.scale = self.window.scale_factor() as f32;
    }
}

impl HostWindow for WinitWindow {
    fn size(&self) -> (f32, f32) {
        let factor = self.window.scale_factor();
        let size = self.window.inner_size().to_logical::<f32>(factor);
        (size.width, size.height)
    }

    fn frame_time(&mut self) -> f32 {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f32();
        self.last = now;
        dt
    }

    fn input(&mut self) -> Input {
        let mut input = self.events.take();
        self.pads.fill(&mut input);
        self.system.fill(&mut input);
        input.fullscreen = self.window.fullscreen().is_some();
        if self.window.is_minimized() == Some(true) {
            input.app.hidden = true;
        }
        input
    }

    fn close_asked(&self) -> bool {
        self.close
    }

    fn apply(&mut self, requests: Vec<PlatformRequest>) {
        for request in requests {
            match request {
                PlatformRequest::Fullscreen(on) => self
                    .window
                    .set_fullscreen(on.then_some(Fullscreen::Borderless(None))),
                PlatformRequest::CopyText(text) => self.system.copy(&text),
                PlatformRequest::SaveFile { name, text } => self.system.save(&name, &text),
                PlatformRequest::Cursor(icon) => {
                    if icon != self.cursor {
                        self.cursor = icon;
                        self.window.set_cursor(cursor(icon));
                    }
                }
                PlatformRequest::Maximize => self.window.set_maximized(true),
                PlatformRequest::Rumble { strength, ms } => self.pads.rumble(strength, ms),
                PlatformRequest::FrameCap(fps) => {
                    self.floor = fps
                        .filter(|f| *f > 0)
                        .map(|f| Duration::from_secs_f64(1.0 / f64::from(f)));
                }
                // A desktop has no file picker (files are dropped on the
                // window), nothing to shake and one way up.
                PlatformRequest::PickFile { .. }
                | PlatformRequest::Vibrate(_)
                | PlatformRequest::Orientation(_) => {}
            }
        }
    }
}

/// winit's pointer shape for `icon`: both follow CSS, so each has its
/// namesake.
fn cursor(icon: CursorIcon) -> winit::window::CursorIcon {
    use winit::window::CursorIcon as W;
    match icon {
        CursorIcon::Default => W::Default,
        CursorIcon::Pointer => W::Pointer,
        CursorIcon::Text => W::Text,
        CursorIcon::Crosshair => W::Crosshair,
        CursorIcon::Move => W::Move,
        CursorIcon::NotAllowed => W::NotAllowed,
        CursorIcon::ResizeEw => W::EwResize,
        CursorIcon::ResizeNs => W::NsResize,
        CursorIcon::ResizeNesw => W::NeswResize,
        CursorIcon::ResizeNwse => W::NwseResize,
        CursorIcon::Wait => W::Wait,
        CursorIcon::Help => W::Help,
    }
}

/// Which pictures of the icon winit is given: the window's, and the
/// taskbar's where winit has a second place.
///
/// winit takes one picture for each place, where miniquad handed over
/// all three sizes:
/// - **Windows:** the 16 px one in the title bar and the 64 px one in
///   the taskbar and the window switcher, as under macroquad.
/// - **X11:** one picture for every use, so the 64 px one, which the
///   window manager scales down.
/// - **macOS and Wayland:** a window has no icon of its own (the Dock
///   shows the application's, a Wayland desktop the one its launcher
///   names); winit ignores what it is given.
fn icon_pictures(icon: &WindowIcon) -> (&Image, Option<&Image>) {
    if cfg!(target_os = "windows") {
        (&icon.small, Some(&icon.big))
    } else {
        (&icon.big, None)
    }
}

fn winit_icon(image: &Image) -> Option<winit::window::Icon> {
    winit::window::Icon::from_rgba(image.as_bytes().to_vec(), image.width(), image.height()).ok()
}

/// What the window holds once it is open.
enum Stage<L> {
    /// A game, running.
    Game {
        game: L,
        driver: FrameDriver,
        shot: Option<Screenshot>,
        frames: u32,
    },
    /// A message instead of a game, until the window is closed.
    Message {
        renderer: Box<WgpuRenderer>,
        text: String,
    },
}

struct App<L, F> {
    config: WindowConfig,
    step: F,
    open: Option<(WinitWindow, Stage<L>)>,
    unseen: UnseenPace,
}

impl<L, F> App<L, F>
where
    L: MainLoop + InputSink + 'static,
    F: FnMut(&Fetched) -> FetchStep<L, WgpuRenderer> + 'static,
{
    /// Open the window and build what it shows. `Err` when not even a
    /// window or a renderer could be had.
    fn open(&mut self, event_loop: &ActiveEventLoop) -> Result<(WinitWindow, Stage<L>), String> {
        let c = &self.config;
        let mut attributes = Window::default_attributes()
            .with_title(c.title.clone())
            .with_inner_size(LogicalSize::new(c.width.max(1), c.height.max(1)))
            .with_resizable(c.resizable);
        if c.fullscreen {
            attributes = attributes.with_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        if let Some(icon) = &c.icon {
            let (window, taskbar) = icon_pictures(icon);
            attributes = attributes.with_window_icon(winit_icon(window));
            #[cfg(target_os = "windows")]
            {
                use winit::platform::windows::WindowAttributesExtWindows;
                attributes = attributes.with_taskbar_icon(taskbar.and_then(winit_icon));
            }
            #[cfg(not(target_os = "windows"))]
            let _ = taskbar;
        }
        let window = event_loop
            .create_window(attributes)
            .map(Arc::new)
            .map_err(|e| format!("no window could be opened: {e}"))?;
        let mut host = WinitWindow {
            events: Events::new(window.scale_factor() as f32),
            link: WindowLink::default(),
            pads: Gamepads::new(),
            system: System::new(),
            last: Instant::now(),
            close: false,
            dense: dense(c),
            floor: None,
            cursor: CursorIcon::Default,
            window,
        };
        let (width, height, scale) = host.surface();
        let (renderer, link) = WgpuRenderer::in_window(host.window.clone(), width, height, scale)?;
        host.link = link;

        // A desktop game's files are on the disk: fetch them at once.
        let mut fetched = Fetched::new();
        let stage = loop {
            match (self.step)(&fetched) {
                FetchStep::Files(paths) => {
                    for path in paths {
                        let got = std::fs::read(&path).map_err(|e| {
                            ember_core::log_warn!("read {path}: {e}");
                            e.to_string()
                        });
                        fetched.insert(path, got);
                    }
                }
                FetchStep::Run(make) => {
                    let mut game = make(renderer);
                    if !game.init() {
                        return Err(String::new());
                    }
                    break Stage::Game {
                        game,
                        driver: FrameDriver::new(c.confirm_close),
                        shot: Screenshot::from_env(),
                        frames: 0,
                    };
                }
                FetchStep::Fail(text) => {
                    ember_core::log_error!("{text}");
                    break Stage::Message {
                        renderer: Box::new(renderer),
                        text,
                    };
                }
            }
        };
        host.last = Instant::now();
        Ok((host, stage))
    }

    /// One frame. `false` when the window should close.
    fn frame(&mut self) -> bool {
        let Some((host, stage)) = &mut self.open else {
            return false;
        };
        let started = Instant::now();
        let going = match stage {
            Stage::Game {
                game,
                driver,
                shot,
                frames,
            } => {
                *frames += 1;
                let wanted = shot.as_ref().filter(|s| *frames >= s.frame);
                if wanted.is_some() {
                    host.link.capture();
                }
                let mut going = driver.frame(host, game);
                if let Some(shot) = wanted {
                    match host.link.take_capture() {
                        Some(image) => match save_png(&shot.path, &image) {
                            Ok(()) => eprintln!("screenshot: {}", shot.path),
                            Err(e) => eprintln!("screenshot: {}: {e}", shot.path),
                        },
                        None => eprintln!("screenshot: this window cannot be read"),
                    }
                    going = false;
                }
                if !going {
                    game.finalize();
                }
                going
            }
            Stage::Message { renderer, text } => {
                let (w, h) = host.size();
                renderer.begin_frame(Rect::new(0.0, 0.0, w, h));
                renderer.set_clear_color(Color::BLACK);
                for (i, line) in text.lines().enumerate() {
                    let at = Vec2::new(24.0, 48.0 + 32.0 * i as f32);
                    renderer.draw_text(line, at, 28.0, Color::WHITE);
                }
                renderer.end_frame();
                !host.close
            }
        };
        // A capped frame rate: wait out the rest of the frame.
        if let Some(floor) = host.floor {
            let spent = started.elapsed();
            if spent < floor {
                std::thread::sleep(floor - spent);
            }
        }
        going
    }
}

impl<L, F> ApplicationHandler for App<L, F>
where
    L: MainLoop + InputSink + 'static,
    F: FnMut(&Fetched) -> FetchStep<L, WgpuRenderer> + 'static,
{
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.open.is_some() {
            return;
        }
        match self.open(event_loop) {
            Ok(open) => {
                open.0.window.request_redraw();
                self.open = Some(open);
            }
            Err(why) => {
                if !why.is_empty() {
                    ember_core::log_error!("{why}");
                }
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some((host, _)) = &mut self.open else {
            return;
        };
        host.events.note(&event);
        host.system.note(&event);
        match event {
            WindowEvent::CloseRequested => host.close = true,
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => host.follow_size(),
            _ => {}
        }
        if matches!(event, WindowEvent::RedrawRequested) && !self.frame() {
            self.open = None;
            event_loop.exit();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some((host, _)) = &self.open else {
            return;
        };
        // A window nobody sees is not paced by the display, and some
        // systems send it no redraw at all: the loop waits out each of
        // its frames.
        let unseen = host.events.hidden || host.window.is_minimized() == Some(true);
        if unseen {
            let (due, until) = self.unseen.step(Instant::now());
            if due {
                host.window.request_redraw();
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(until));
        } else {
            event_loop.set_control_flow(ControlFlow::Poll);
            host.window.request_redraw();
        }
    }
}

/// Open the window and run what `step` builds, until it ends.
pub fn run<L, F>(config: WindowConfig, step: F)
where
    L: MainLoop + InputSink + 'static,
    F: FnMut(&Fetched) -> FetchStep<L, WgpuRenderer> + 'static,
{
    let event_loop = match EventLoop::new() {
        Ok(event_loop) => event_loop,
        Err(e) => {
            ember_core::log_error!("no window system to open a window in: {e}");
            return;
        }
    };
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App {
        config,
        step,
        open: None,
        unseen: UnseenPace::from(Instant::now()),
    };
    if let Err(e) = event_loop.run_app(&mut app) {
        ember_core::log_error!("the window's loop ended badly: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pointer_shape_has_its_own_winit_shape() {
        use CursorIcon as C;
        use winit::window::CursorIcon as W;
        let all = [
            (C::Default, W::Default),
            (C::Pointer, W::Pointer),
            (C::Text, W::Text),
            (C::Crosshair, W::Crosshair),
            (C::Move, W::Move),
            (C::NotAllowed, W::NotAllowed),
            (C::ResizeEw, W::EwResize),
            (C::ResizeNs, W::NsResize),
            (C::ResizeNesw, W::NeswResize),
            (C::ResizeNwse, W::NwseResize),
            (C::Wait, W::Wait),
            (C::Help, W::Help),
        ];
        for (i, (ours, theirs)) in all.iter().enumerate() {
            assert_eq!(cursor(*ours), *theirs);
            for (other, _) in &all[i + 1..] {
                assert_ne!(cursor(*ours), cursor(*other), "{ours:?} and {other:?}");
            }
        }
        // A window starts with the arrow, as the host believes.
        assert_eq!(cursor(C::default()), W::default());
    }

    #[test]
    fn the_icon_is_the_size_each_system_shows() {
        let icon = WindowIcon {
            small: Image::new(16, 16),
            medium: Image::new(32, 32),
            big: Image::new(64, 64),
        };
        let (window, taskbar) = icon_pictures(&icon);
        if cfg!(target_os = "windows") {
            assert_eq!(window.width(), 16, "the title bar");
            assert_eq!(taskbar.map(Image::width), Some(64), "the taskbar");
        } else {
            assert_eq!(window.width(), 64, "one picture for every use");
            assert!(taskbar.is_none());
        }
        // Each size is a picture winit takes.
        for image in [&icon.small, &icon.medium, &icon.big] {
            assert!(winit_icon(image).is_some());
        }
    }

    #[test]
    fn an_unseen_window_draws_one_frame_each_wait() {
        let start = Instant::now();
        let mut pace = UnseenPace::from(start);
        // Hidden just now: a frame at once, then the wait.
        assert_eq!(pace.step(start), (true, start + UNSEEN_FRAME));
        // The loop woken early (an event, the redraw itself) draws
        // nothing and waits for the same moment.
        let early = start + UNSEEN_FRAME / 4;
        assert_eq!(pace.step(early), (false, start + UNSEEN_FRAME));
        assert_eq!(pace.step(early), (false, start + UNSEEN_FRAME));
        // The wait over: the next frame, and the next wait from now, so
        // a late loop does not catch up with a burst.
        let late = start + UNSEEN_FRAME * 3;
        assert_eq!(pace.step(late), (true, late + UNSEEN_FRAME));
        assert!(!pace.step(late).0);
        // A second of passes, one each millisecond, is a second of
        // frames at the unseen rate and no more.
        let mut pace = UnseenPace::from(start);
        let frames = (0..1000)
            .filter(|ms| pace.step(start + Duration::from_millis(*ms)).0)
            .count();
        assert_eq!(frames, 1000 / UNSEEN_FRAME.as_millis() as usize + 1);
    }

    #[test]
    fn a_plain_window_is_one_pixel_to_a_unit_where_the_system_can() {
        let mut config = WindowConfig::new("t", 320, 180);
        assert_eq!(dense(&config), !cfg!(target_os = "macos"));
        config.high_dpi = true;
        assert!(dense(&config));
    }
}
