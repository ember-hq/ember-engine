//! Quit in the Mac's application menu (Cmd+Q) goes through the window: an
//! app is asked once, a game has its last frame, and the program goes on
//! until its own loop ends. It opens a real window, so it does nothing
//! unless `EMBER_WINDOW_TESTS` is set (CI's window job on macOS), and it
//! has no harness: a window belongs to the main thread.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    mac::main();
}

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::Cell;
    use std::rc::Rc;

    use ember_core::MainLoop;
    use ember_host_winit::Winit;
    use ember_input::{Input, InputSink};
    use ember_servers::WindowConfig;
    use ember_servers::host::Host;
    use objc2_app_kit::NSApplication;
    use objc2_foundation::MainThreadMarker;

    /// Chooses Quit in frame 5, then counts what it is told.
    #[derive(Default)]
    struct App {
        frame: u32,
        input: Input,
        asked: Rc<Cell<u32>>,
        finalized: Rc<Cell<bool>>,
    }

    impl InputSink for App {
        fn set_input(&mut self, input: Input) {
            self.input = input;
        }
    }

    impl MainLoop for App {
        fn process(&mut self, _dt: f32) -> bool {
            self.frame += 1;
            if self.input.close_requested {
                self.asked.set(self.asked.get() + 1);
            }
            if self.frame == 5 {
                choose_quit();
            }
            self.frame < 30
        }

        fn finalize(&mut self) {
            self.finalized.set(true);
        }
    }

    /// The last item of the application menu, as winit makes it.
    fn choose_quit() {
        let mtm = MainThreadMarker::new().expect("the main thread");
        // SAFETY: the application's own menu, on the main thread.
        unsafe {
            let bar = NSApplication::sharedApplication(mtm).mainMenu().unwrap();
            let menu = bar.itemAtIndex(0).and_then(|i| i.submenu()).unwrap();
            menu.performActionForItemAtIndex(menu.numberOfItems() - 1);
        }
    }

    pub fn main() {
        if std::env::var_os("EMBER_WINDOW_TESTS").is_none() {
            eprintln!("skipped: EMBER_WINDOW_TESTS is not set");
            return;
        }
        let (asked, finalized) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(false)));
        let (a, f) = (asked.clone(), finalized.clone());
        let config = WindowConfig::new("Quit", 320, 180).confirm_close(true);
        Winit::run(config, move |_| App {
            asked: a,
            finalized: f,
            ..App::default()
        })
        .expect("a window");
        assert_eq!(asked.get(), 1, "Quit asks the app, once");
        assert!(finalized.get(), "and the loop ended as it always does");
        println!("Quit in the menu asked once");
    }
}
