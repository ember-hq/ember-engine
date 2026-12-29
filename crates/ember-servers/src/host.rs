//! A host, as the engine sees it (ADR-136): the window a player looks
//! at, what it heard since the last frame, and what a game asks of the
//! system around it.
//!
//! Three things, from the plainest to the widest:
//!
//! - [`WindowConfig`]: how the window opens. Plain data, no backend.
//! - [`HostWindow`] and [`FrameDriver`]: one frame. The host answers a
//!   few questions (its size, its input, was the close button pressed)
//!   and the driver does the rest: it tells the game of a new size or
//!   safe area, hands it the input, steps it, and gives the host back
//!   what the game asked for. The rules of a frame are then the same
//!   under every host, and they are tested here with no window.
//! - [`Host`]: opening the window and running a game in it. The game is
//!   built by a closure the host calls **once it can draw**, with the
//!   renderer to draw with: a host whose GPU exists only after the
//!   window's first events (wgpu, a web page) is the ordinary case, not
//!   a special one.
//!
//! The driver owns no loop. A host calls [`FrameDriver::frame`] when a
//! frame is due: from its own loop, or each time the system asks it for
//! one (a browser's animation frame, a window's redraw).

use crate::RenderingServer;
use ember_core::math::Insets;
use ember_core::{FrameStepper, Image, MainLoop, PlatformRequest};
use ember_input::{Input, InputSink};
use std::collections::HashMap;

/// The window's icon at the three sizes the platforms ask for: 16, 32
/// and 64 pixels square, RGBA.
#[derive(Debug, Clone)]
pub struct WindowIcon {
    pub small: Image,
    pub medium: Image,
    pub big: Image,
}

/// How a [`Host`] opens the window.
#[derive(Debug, Clone)]
pub struct WindowConfig {
    pub title: String,
    pub width: i32,
    pub height: i32,
    /// Defaults to `true`.
    pub resizable: bool,
    /// Draw at the screen's full pixel density (Retina). Sizes, the
    /// viewport and the mouse stay in logical pixels either way.
    pub high_dpi: bool,
    pub icon: Option<WindowIcon>,
    /// Keep the window open when its close button is pressed and report
    /// it as `Input::close_requested`; the game quits itself (ADR-045).
    pub confirm_close: bool,
    /// Open fullscreen (ADR-093). Desktop only: a web page goes
    /// fullscreen when the game asks, after a click.
    pub fullscreen: bool,
}

impl WindowConfig {
    pub fn new(title: &str, width: i32, height: i32) -> Self {
        Self {
            title: title.to_owned(),
            width,
            height,
            resizable: true,
            high_dpi: false,
            icon: None,
            confirm_close: false,
            fullscreen: false,
        }
    }

    pub fn fullscreen(mut self, on: bool) -> Self {
        self.fullscreen = on;
        self
    }

    pub fn confirm_close(mut self, on: bool) -> Self {
        self.confirm_close = on;
        self
    }

    pub fn high_dpi(mut self, on: bool) -> Self {
        self.high_dpi = on;
        self
    }

    pub fn resizable(mut self, on: bool) -> Self {
        self.resizable = on;
        self
    }

    pub fn with_icon(mut self, icon: WindowIcon) -> Self {
        self.icon = Some(icon);
        self
    }
}

/// What the engine asks of an open window, once a frame. A host
/// implements it over whatever it has: an event queue it drained, a
/// library's own state.
pub trait HostWindow {
    /// The window's size in logical pixels.
    fn size(&self) -> (f32, f32);

    /// The part of the window a notch or a rounded corner may cover.
    fn safe_insets(&self) -> Insets {
        Insets::default()
    }

    /// Seconds since the frame before.
    fn frame_time(&mut self) -> f32;

    /// What the player did since the frame before: keys, mouse, touches
    /// and gamepads, and what the system said (hidden, pasted text,
    /// opened files). The driver fills in `close_requested` and
    /// `app.quitting` itself, from [`close_asked`](Self::close_asked).
    fn input(&mut self) -> Input;

    /// The close button was pressed, or the system asks the game to end.
    fn close_asked(&self) -> bool;

    /// What the game asked for this frame: fullscreen, the clipboard, a
    /// cursor, a rumble. A host does what it can and leaves the rest.
    fn apply(&mut self, requests: Vec<PlatformRequest>);
}

/// One frame of a game in a window, the same under every host.
///
/// `init` and `finalize` are the host's to call, around its frames: a
/// host knows when its loop starts and ends, the driver does not.
#[derive(Debug, Clone)]
pub struct FrameDriver {
    stepper: FrameStepper,
    confirm_close: bool,
    window: Option<(f32, f32)>,
    insets: Option<Insets>,
    was_hidden: bool,
    /// The close button was already told of in the frame before.
    was_closing: bool,
}

impl FrameDriver {
    /// `confirm_close`: the close button asks the game
    /// ([`WindowConfig::confirm_close`]) instead of ending the loop.
    pub fn new(confirm_close: bool) -> Self {
        Self {
            stepper: FrameStepper::new(),
            confirm_close,
            window: None,
            insets: None,
            was_hidden: false,
            was_closing: false,
        }
    }

    /// Run one frame. `false`: the loop is over (the game quit, or the
    /// window was closed and the game had its last frame); the host
    /// calls `finalize` and stops.
    ///
    /// In order: a new window size and a new safe area are told to the
    /// game (the first frame always tells both); the input is handed
    /// over; the game is stepped and draws; what it asked for goes to
    /// the host.
    ///
    /// The close button: with `confirm_close` the game reads
    /// `Input::close_requested` and decides (ADR-045): one frame for one
    /// click, however long the host goes on saying it. Without, it gets
    /// this one frame with `app.quitting` set, to save, and the loop
    /// ends (v0.5 H3).
    pub fn frame<L>(&mut self, host: &mut impl HostWindow, game: &mut L) -> bool
    where
        L: MainLoop + InputSink + ?Sized,
    {
        let size = host.size();
        if self.window != Some(size) {
            self.window = Some(size);
            game.resize(size.0, size.1);
        }
        let insets = host.safe_insets();
        if self.insets != Some(insets) {
            self.insets = Some(insets);
            game.set_safe_insets(insets);
        }
        let dt = host.frame_time();
        let mut input = host.input();
        let close = host.close_asked();
        input.close_requested = self.confirm_close && close && !self.was_closing;
        self.was_closing = close;
        input.app.quitting = !self.confirm_close && close;
        // Back from hidden (a tab, a phone): the time away is not game
        // time (ADR-123).
        if self.was_hidden && !input.app.hidden {
            self.stepper.resume();
        }
        self.was_hidden = input.app.hidden;
        let quitting = input.app.quitting;
        game.set_input(input);
        let going = self.stepper.frame(game, dt);
        host.apply(game.take_requests());
        going && !quitting
    }
}

/// Files fetched for a game that is not on the disk (the web): each
/// path asked for, with its bytes or why it did not come.
pub type Fetched = HashMap<String, Result<Vec<u8>, String>>;

/// What [`Host::run_fetching`]'s closure answers.
pub enum FetchStep<L, R> {
    /// Fetch these paths (relative to the page), then ask again.
    Files(Vec<String>),
    /// Everything is here: build the game with the host's renderer.
    Run(Box<dyn FnOnce(R) -> L>),
    /// Show this message instead of a game.
    Fail(String),
}

/// Something that opens a window and runs a game in it.
pub trait Host: 'static {
    /// What draws in its window.
    type Renderer: RenderingServer + 'static;

    /// The name it is known by.
    const NAME: &'static str;

    /// Open the window, then ask `step` what to do, with the files
    /// fetched so far (none the first time): fetch more, run a game, or
    /// show a failure. For a game whose files come over the network,
    /// after the window (on the web the page gives the canvas its size
    /// first).
    ///
    /// Returns when the game has ended, where the system lets a program
    /// see that: on the web it returns at once and the page keeps the
    /// game going.
    ///
    /// `Err` says why there was no window to run it in (no display, no
    /// graphics adapter), so the program can end with a failure: a
    /// script that started it must not read that as a game that ran.
    fn run_fetching<L, F>(config: WindowConfig, step: F) -> Result<(), String>
    where
        L: MainLoop + InputSink + 'static,
        F: FnMut(&Fetched) -> FetchStep<L, Self::Renderer> + 'static;

    /// Open the window and run the game `make` builds, until it ends.
    /// `make` is called once, when the host can draw. `Err` as
    /// [`run_fetching`](Self::run_fetching) gives it.
    fn run<L>(
        config: WindowConfig,
        make: impl FnOnce(Self::Renderer) -> L + 'static,
    ) -> Result<(), String>
    where
        L: MainLoop + InputSink + 'static,
    {
        let mut make: Option<Box<dyn FnOnce(Self::Renderer) -> L>> = Some(Box::new(make));
        Self::run_fetching(config, move |_| match make.take() {
            Some(make) => FetchStep::Run(make),
            None => FetchStep::Fail("the game was already started".into()),
        })
    }
}

/// Dev aid: with `EMBER_FRAME_STATS` set, a desktop host prints every
/// two seconds how many frames it drew and how long the game's own work
/// took (input, `process`, `draw`; not the wait for the display), to
/// measure what a frame costs (v0.5).
#[cfg(not(target_arch = "wasm32"))]
pub struct FrameStats {
    since: std::time::Instant,
    frames: u32,
    work: std::time::Duration,
    worst: std::time::Duration,
}

#[cfg(not(target_arch = "wasm32"))]
impl FrameStats {
    /// `None` when the variable is not set.
    pub fn from_env() -> Option<Self> {
        std::env::var_os("EMBER_FRAME_STATS")?;
        Some(Self::new())
    }

    fn new() -> Self {
        Self {
            since: std::time::Instant::now(),
            frames: 0,
            work: std::time::Duration::ZERO,
            worst: std::time::Duration::ZERO,
        }
    }

    /// One more frame, `work` of it the game's.
    pub fn add(&mut self, work: std::time::Duration) {
        self.frames += 1;
        self.work += work;
        self.worst = self.worst.max(work);
        let span = self.since.elapsed();
        if span.as_secs_f32() >= 2.0 {
            eprintln!("{}", self.line(span));
            *self = Self::new();
        }
    }

    fn line(&self, span: std::time::Duration) -> String {
        format!(
            "frame stats: {:.1} fps, work {:.2} ms a frame (worst {:.2} ms)",
            self.frames as f32 / span.as_secs_f32(),
            self.work.as_secs_f64() * 1000.0 / f64::from(self.frames.max(1)),
            self.worst.as_secs_f64() * 1000.0,
        )
    }
}

#[cfg(test)]
mod tests {
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn frame_stats_say_the_rate_and_the_games_own_work() {
        use std::time::Duration;
        let mut stats = FrameStats::new();
        for ms in [2, 4, 6] {
            stats.add(Duration::from_millis(ms));
        }
        assert_eq!(
            stats.line(Duration::from_millis(50)),
            "frame stats: 60.0 fps, work 4.00 ms a frame (worst 6.00 ms)"
        );
    }

    use super::*;
    use ember_core::CursorIcon;

    /// A window made of plain fields, and what it was asked.
    #[derive(Default)]
    struct FakeWindow {
        size: (f32, f32),
        insets: Insets,
        dt: f32,
        hidden: bool,
        close: bool,
        applied: Vec<PlatformRequest>,
    }

    impl HostWindow for FakeWindow {
        fn size(&self) -> (f32, f32) {
            self.size
        }
        fn safe_insets(&self) -> Insets {
            self.insets
        }
        fn frame_time(&mut self) -> f32 {
            self.dt
        }
        fn input(&mut self) -> Input {
            let mut input = Input::default();
            input.app.hidden = self.hidden;
            // A host's own idea of these is not what the game is told.
            input.close_requested = true;
            input.app.quitting = true;
            input
        }
        fn close_asked(&self) -> bool {
            self.close
        }
        fn apply(&mut self, requests: Vec<PlatformRequest>) {
            self.applied.extend(requests);
        }
    }

    /// A game that writes down what it is told.
    #[derive(Default)]
    struct Game {
        log: Vec<String>,
        input: Input,
        quit_on: Option<usize>,
        frames: usize,
        ask: Vec<PlatformRequest>,
    }

    impl MainLoop for Game {
        fn process(&mut self, dt: f32) -> bool {
            self.frames += 1;
            self.log.push(format!(
                "process dt={dt:.3} close={} quitting={}",
                self.input.close_requested, self.input.app.quitting
            ));
            self.quit_on != Some(self.frames)
        }
        fn draw(&mut self) {
            self.log.push("draw".into());
        }
        fn resize(&mut self, width: f32, height: f32) {
            self.log.push(format!("resize {width}x{height}"));
        }
        fn set_safe_insets(&mut self, insets: Insets) {
            self.log.push(format!("insets top={}", insets.top));
        }
        fn take_requests(&mut self) -> Vec<PlatformRequest> {
            std::mem::take(&mut self.ask)
        }
    }

    impl InputSink for Game {
        fn set_input(&mut self, input: Input) {
            self.input = input;
        }
    }

    fn window() -> FakeWindow {
        FakeWindow {
            size: (320.0, 180.0),
            dt: 0.01,
            ..FakeWindow::default()
        }
    }

    #[test]
    fn the_first_frame_tells_size_and_safe_area_then_only_changes() {
        let (mut host, mut game) = (window(), Game::default());
        let mut driver = FrameDriver::new(false);
        assert!(driver.frame(&mut host, &mut game));
        assert_eq!(
            game.log,
            [
                "resize 320x180",
                "insets top=0",
                "process dt=0.010 close=false quitting=false",
                "draw",
            ]
        );
        game.log.clear();
        assert!(driver.frame(&mut host, &mut game));
        assert_eq!(game.log.len(), 2, "nothing changed: {:?}", game.log);
        host.size = (640.0, 360.0);
        host.insets.top = 44.0;
        game.log.clear();
        driver.frame(&mut host, &mut game);
        assert_eq!(&game.log[..2], ["resize 640x360", "insets top=44"]);
    }

    #[test]
    fn the_close_button_ends_the_loop_after_one_last_frame() {
        let (mut host, mut game) = (window(), Game::default());
        let mut driver = FrameDriver::new(false);
        assert!(driver.frame(&mut host, &mut game));
        host.close = true;
        assert!(!driver.frame(&mut host, &mut game), "the loop ends");
        assert_eq!(game.frames, 2, "the game had its last frame");
        assert!(game.input.app.quitting && !game.input.close_requested);
        assert_eq!(game.log.last().unwrap(), "draw");
    }

    #[test]
    fn with_confirm_close_the_game_decides() {
        let (mut host, mut game) = (window(), Game::default());
        let mut driver = FrameDriver::new(true);
        host.close = true;
        assert!(driver.frame(&mut host, &mut game), "the window stays");
        assert!(game.input.close_requested && !game.input.app.quitting);
        game.quit_on = Some(2);
        assert!(!driver.frame(&mut host, &mut game), "the game quit");
        assert_ne!(
            game.log.last().unwrap(),
            "draw",
            "a quitting frame draws nothing"
        );
    }

    /// An app that asks "Save the changes?" takes a second request as
    /// "yes, quit": one click must not be two.
    #[test]
    fn one_click_on_the_close_button_is_one_request() {
        let (mut host, mut game) = (window(), Game::default());
        let mut driver = FrameDriver::new(true);
        host.close = true;
        assert!(driver.frame(&mut host, &mut game));
        assert!(game.input.close_requested);
        for _ in 0..3 {
            assert!(driver.frame(&mut host, &mut game));
            assert!(!game.input.close_requested, "the same click");
        }
        host.close = false;
        driver.frame(&mut host, &mut game);
        host.close = true;
        driver.frame(&mut host, &mut game);
        assert!(game.input.close_requested, "a second click");
    }

    #[test]
    fn the_time_spent_hidden_is_not_game_time() {
        let (mut host, mut game) = (window(), Game::default());
        let mut driver = FrameDriver::new(false);
        driver.frame(&mut host, &mut game);
        host.hidden = true;
        driver.frame(&mut host, &mut game);
        // Back after ten seconds away.
        host.hidden = false;
        host.dt = 10.0;
        driver.frame(&mut host, &mut game);
        assert!(game.log.last_chunk::<2>().unwrap()[0].starts_with("process dt=0.000"));
        host.dt = 0.01;
        driver.frame(&mut host, &mut game);
        assert!(game.log.last_chunk::<2>().unwrap()[0].starts_with("process dt=0.010"));
    }

    #[test]
    fn what_the_game_asks_reaches_the_host_every_frame() {
        let (mut host, mut game) = (window(), Game::default());
        let mut driver = FrameDriver::new(false);
        game.ask = vec![
            PlatformRequest::Cursor(CursorIcon::Pointer),
            PlatformRequest::Rumble {
                strength: 0.5,
                ms: 80,
            },
        ];
        driver.frame(&mut host, &mut game);
        assert_eq!(host.applied.len(), 2, "rumble too: the pads are the host's");
        // The frame the game quits on, too: a save asked then is done.
        game.ask = vec![PlatformRequest::CopyText("bye".into())];
        game.quit_on = Some(2);
        assert!(!driver.frame(&mut host, &mut game));
        assert_eq!(host.applied.len(), 3);
    }

    /// A host that opens nothing: it calls the closure as a real one
    /// does once it can draw, and runs three frames.
    struct ThreeFrames;

    impl Host for ThreeFrames {
        type Renderer = crate::MockRenderer;
        const NAME: &'static str = "three-frames";

        fn run_fetching<L, F>(config: WindowConfig, mut step: F) -> Result<(), String>
        where
            L: MainLoop + InputSink + 'static,
            F: FnMut(&Fetched) -> FetchStep<L, Self::Renderer> + 'static,
        {
            let mut fetched = Fetched::new();
            let mut game = loop {
                match step(&fetched) {
                    FetchStep::Files(paths) => {
                        for path in paths {
                            fetched.insert(path, Ok(b"bytes".to_vec()));
                        }
                    }
                    FetchStep::Run(make) => break make(crate::MockRenderer::default()),
                    FetchStep::Fail(why) => panic!("{why}"),
                }
            };
            let mut host = window();
            let mut driver = FrameDriver::new(config.confirm_close);
            assert!(game.init());
            for _ in 0..3 {
                if !driver.frame(&mut host, &mut game) {
                    break;
                }
            }
            game.finalize();
            Ok(())
        }
    }

    #[test]
    fn run_builds_the_game_once_the_host_can_draw() {
        use std::cell::Cell;
        use std::rc::Rc;
        struct Counting(Rc<Cell<usize>>, Input);
        impl MainLoop for Counting {
            fn process(&mut self, _dt: f32) -> bool {
                self.0.set(self.0.get() + 1);
                true
            }
        }
        impl InputSink for Counting {
            fn set_input(&mut self, input: Input) {
                self.1 = input;
            }
        }
        let frames = Rc::new(Cell::new(0));
        let seen = frames.clone();
        ThreeFrames::run(WindowConfig::new("T", 320, 180), move |_renderer| {
            Counting(seen, Input::default())
        })
        .unwrap();
        assert_eq!(frames.get(), 3);

        // The fetching way: asked again until the files are there.
        let frames = Rc::new(Cell::new(0));
        let seen = frames.clone();
        let mut asked = 0;
        ThreeFrames::run_fetching(WindowConfig::new("T", 320, 180), move |fetched| {
            asked += 1;
            if !fetched.contains_key("game.eproject") {
                return FetchStep::Files(vec!["game.eproject".into()]);
            }
            assert_eq!(asked, 2);
            let seen = seen.clone();
            FetchStep::Run(Box::new(move |_renderer| Counting(seen, Input::default())))
        })
        .unwrap();
        assert_eq!(frames.get(), 3);
    }

    #[test]
    fn a_window_config_has_the_old_defaults() {
        let c = WindowConfig::new("T", 800, 600);
        assert_eq!((c.title.as_str(), c.width, c.height), ("T", 800, 600));
        assert!(c.resizable && !c.high_dpi && !c.fullscreen && !c.confirm_close);
        assert!(c.icon.is_none());
        let c = c
            .high_dpi(true)
            .resizable(false)
            .fullscreen(true)
            .confirm_close(true);
        assert!(c.high_dpi && !c.resizable && c.fullscreen && c.confirm_close);
    }
}
