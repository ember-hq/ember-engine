//! The loop: a game run in a page's canvas, a frame each time the
//! browser asks for one.
//!
//! Nothing here may wait: the browser's thread is the page's. The
//! renderer and the game's files come through futures, then
//! `requestAnimationFrame` calls `FrameDriver::frame`.
//!
//! A hidden page is asked for no frames. So one is run as it hides or
//! is left: the game hears it, and saves before the browser freezes it
//! (ADR-123).

use std::cell::RefCell;
use std::rc::Rc;

use ember_core::math::Rect;
use ember_core::{Color, CursorIcon, MainLoop, PlatformRequest};
use ember_input::{Input, InputSink};
use ember_render_wgpu::{WgpuRenderer, WindowLink};
use ember_servers::host::{FetchStep, Fetched, FrameDriver, HostWindow};
use ember_servers::{RenderingServer, WindowConfig};
use glam::Vec2;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{Event, HtmlCanvasElement, VisibilityState};

use crate::input::{Events, asked, surface};
use crate::page;

/// The canvas, as the frame driver asks about it.
struct PageWindow {
    window: web_sys::Window,
    canvas: HtmlCanvasElement,
    link: WindowLink,
    events: Rc<RefCell<Events>>,
    dense: bool,
    /// The surface the renderer was last told of.
    surface: (u32, u32, f32),
    last: f64,
    cursor: CursorIcon,
}

/// The surface `canvas` should have now.
fn surface_of(
    window: &web_sys::Window,
    canvas: &HtmlCanvasElement,
    dense: bool,
) -> (u32, u32, f32) {
    surface(
        canvas.client_width() as f32,
        canvas.client_height() as f32,
        window.device_pixel_ratio() as f32,
        dense,
    )
}

fn now() -> f64 {
    ember_core::perf::now().unwrap_or(0.0)
}

impl PageWindow {
    /// Tell the renderer of a new size. Asked at each frame rather than
    /// heard of: a page dragged to another screen changes its pixels and
    /// not its size, and no event says so.
    fn follow_size(&mut self) {
        let surface = surface_of(&self.window, &self.canvas, self.dense);
        if surface != self.surface {
            self.surface = surface;
            self.link.resize(surface.0, surface.1, surface.2);
        }
    }
}

impl HostWindow for PageWindow {
    fn size(&self) -> (f32, f32) {
        let units = |pixels: i32| pixels.max(1) as f32;
        (
            units(self.canvas.client_width()),
            units(self.canvas.client_height()),
        )
    }

    fn frame_time(&mut self) -> f32 {
        let now = now();
        let dt = (now - self.last).max(0.0) as f32;
        self.last = now;
        dt
    }

    fn input(&mut self) -> Input {
        let document = self.window.document();
        let visible = document
            .as_ref()
            .is_none_or(|d| d.visibility_state() != VisibilityState::Hidden);
        let focus = document.is_none_or(|d| d.has_focus().unwrap_or(true));
        self.events.borrow_mut().take(visible, focus)
    }

    /// A page is left, not closed: the game hears that it is hidden.
    fn close_asked(&self) -> bool {
        false
    }

    fn apply(&mut self, requests: Vec<PlatformRequest>) {
        for request in requests {
            // The rest needs the page's help (step 7 of the plan in
            // docs/design/web-on-wgpu.md).
            if let PlatformRequest::Cursor(icon) = request
                && icon != self.cursor
            {
                self.cursor = icon;
                let style = self.canvas.style();
                let _ = style.set_property("cursor", page::cursor(icon));
            }
        }
    }
}

/// What the canvas shows.
enum Stage<L> {
    Game {
        game: L,
        driver: FrameDriver,
    },
    /// A message instead of a game.
    Message {
        renderer: Box<WgpuRenderer>,
        text: String,
    },
}

struct Running<L> {
    host: PageWindow,
    stage: Stage<L>,
}

impl<L: MainLoop + InputSink> Running<L> {
    /// One frame. `false` when the game is over: the canvas keeps its
    /// last picture.
    fn frame(&mut self) -> bool {
        self.host.follow_size();
        match &mut self.stage {
            Stage::Game { game, driver } => {
                let going = driver.frame(&mut self.host, game);
                if !going {
                    game.finalize();
                }
                going
            }
            Stage::Message { renderer, text } => {
                let (w, h) = self.host.size();
                renderer.begin_frame(Rect::new(0.0, 0.0, w, h));
                renderer.set_clear_color(Color::BLACK);
                for (i, line) in text.lines().enumerate() {
                    let at = Vec2::new(24.0, 48.0 + 32.0 * i as f32);
                    renderer.draw_text(line, at, 28.0, Color::WHITE);
                }
                renderer.end_frame();
                true
            }
        }
    }
}

/// Find the canvas and start; the rest happens once this has returned.
pub fn run<L, F>(config: WindowConfig, step: F) -> Result<(), String>
where
    L: MainLoop + InputSink + 'static,
    F: FnMut(&Fetched) -> FetchStep<L, WgpuRenderer> + 'static,
{
    page::install_hooks();
    let window = page::window()?;
    let canvas: HtmlCanvasElement = window
        .document()
        .and_then(|d| d.get_element_by_id(crate::CANVAS))
        .and_then(|e| e.dyn_into().ok())
        .ok_or_else(|| format!("the page has no canvas with the id {}", crate::CANVAS))?;
    // A canvas takes the keyboard only with a tab index.
    if !canvas.has_attribute("tabindex") {
        canvas.set_tab_index(0);
    }
    wasm_bindgen_futures::spawn_local(async move {
        match open(&config, step, &window, &canvas).await {
            Ok(Some(running)) => play(&window, running),
            // The game chose not to start.
            Ok(None) => {}
            Err(why) => page::failed(&canvas, &why),
        }
    });
    Ok(())
}

/// Open the canvas and build what it shows.
async fn open<L, F>(
    config: &WindowConfig,
    mut step: F,
    window: &web_sys::Window,
    canvas: &HtmlCanvasElement,
) -> Result<Option<Running<L>>, String>
where
    L: MainLoop + InputSink + 'static,
    F: FnMut(&Fetched) -> FetchStep<L, WgpuRenderer> + 'static,
{
    // `?ember_gpu=webgl` keeps a browser that has WebGPU off it, to see
    // what the others draw.
    let query = window.location().search().unwrap_or_default();
    let webgpu = asked(&query, "ember_gpu") != Some("webgl");
    let surface = surface_of(window, canvas, config.high_dpi);
    let (renderer, link) =
        WgpuRenderer::on_canvas(canvas.clone(), surface.0, surface.1, surface.2, webgpu).await?;
    let mut fetched = Fetched::new();
    let stage = loop {
        match step(&fetched) {
            FetchStep::Files(paths) => fetched.extend(page::fetch(paths).await),
            FetchStep::Run(make) => {
                let mut game = make(renderer);
                if !game.init() {
                    return Ok(None);
                }
                break Stage::Game {
                    game,
                    driver: FrameDriver::new(config.confirm_close),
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
    let events = Rc::new(RefCell::new(Events::new()));
    page::hear(window, canvas, &events);
    page::focus(canvas);
    Ok(Some(Running {
        host: PageWindow {
            window: window.clone(),
            canvas: canvas.clone(),
            link,
            events,
            dense: config.high_dpi,
            surface,
            last: now(),
            cursor: CursorIcon::Default,
        },
        stage,
    }))
}

/// What the browser calls for a frame, once it is made.
type Again = Rc<RefCell<Option<Closure<dyn FnMut(f64)>>>>;

/// Run `running` at the browser's frames until its game ends.
fn play<L: MainLoop + InputSink + 'static>(window: &web_sys::Window, running: Running<L>) {
    let events = Rc::clone(&running.host.events);
    let running = Rc::new(RefCell::new(Some(running)));
    // `false` when there is no next frame. Never one inside another.
    let frame = move || {
        let Ok(mut now) = running.try_borrow_mut() else {
            return true;
        };
        let going = now.as_mut().is_some_and(Running::frame);
        if !going {
            *now = None;
        }
        going
    };

    // The callback asks for its own next call, so it holds itself.
    let again = Again::default();
    let (page_, next, run) = (window.clone(), Rc::clone(&again), frame.clone());
    *again.borrow_mut() = Some(Closure::new(move |_| {
        if run() {
            ask(&page_, &next);
        }
    }));
    ask(window, &again);

    if let Some(document) = window.document() {
        let (page_, run) = (document.clone(), frame.clone());
        page::listen(&document, "visibilitychange", move |_: Event| {
            if page_.visibility_state() == VisibilityState::Hidden {
                run();
            }
        });
    }
    let left = Rc::clone(&events);
    page::listen(window, "pagehide", move |_: Event| {
        left.borrow_mut().left = true;
        frame();
    });
    page::listen(window, "pageshow", move |_: Event| {
        events.borrow_mut().left = false;
    });
}

fn ask(window: &web_sys::Window, next: &Again) {
    if let Some(next) = next.borrow().as_ref() {
        let _ = window.request_animation_frame(next.as_ref().unchecked_ref());
    }
}
