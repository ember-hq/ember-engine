//! Debugging a game played inside the editor (ADR-163): what the game
//! does runs on a stack of its own, so that a script can stop half way
//! while the editor goes on drawing and answering.
//!
//! Everything the game uses is moved into the run and handed back when it
//! ends, so nothing of it can be touched while it is stopped. Only the
//! renderer is lent, for each turn.

mod lent;

use corosensei::stack::DefaultStack;
use corosensei::{Coroutine, CoroutineResult, Yielder};
use ember_script::debug::{Answer, Debugger, Frame, Reason, Resume};
use ember_servers::RenderingServer;
use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::rc::Rc;

/// The game's stack: a deep script inside a physics step inside a frame.
const STACK: usize = 8 << 20;

/// Breakpoints asked for by an editor script: path and lines.
pub(crate) type Asked = Vec<(String, Vec<u32>)>;

thread_local! {
    static ASKED: RefCell<Option<Asked>> = const { RefCell::new(None) };
}

/// Run `work`, and take the breakpoints its editor scripts set.
pub(crate) fn asking<T>(work: impl FnOnce() -> T) -> (T, Asked) {
    let before = ASKED.replace(Some(Vec::new()));
    let done = work();
    (done, ASKED.replace(before).unwrap_or_default())
}

/// `editor.breakpoints`, where someone listens.
pub(crate) fn ask(path: &str, lines: &[u32]) -> Result<(), String> {
    ASKED.with_borrow_mut(|asked| {
        let asked = asked
            .as_mut()
            .ok_or("breakpoints are set in the editor window")?;
        asked.push((path.into(), lines.to_vec()));
        Ok(())
    })
}

/// Where the game is stopped.
#[derive(Clone, Debug)]
pub struct Stop {
    pub reason: Reason,
    /// The innermost first.
    pub frames: Vec<Frame>,
}

/// What the stopped script is told.
enum Command {
    Start,
    Eval(usize, String),
    Go(Resume),
}

/// What it says back. Boxed, as is the end of the work: only so much
/// crosses from one stack to another.
enum Said {
    Stopped(Stop),
    Answer(Result<Answer, String>),
}

type Inside = Yielder<Command, Box<Said>>;
type Work<T> = Box<dyn FnOnce(&mut dyn RenderingServer) -> T>;

/// What the running game reaches the editor through.
#[derive(Default)]
struct Link {
    /// Set while the game runs on its own stack.
    yielder: Cell<Option<NonNull<Inside>>>,
    renderer: Cell<Option<NonNull<dyn RenderingServer>>>,
}

impl Link {
    fn lent(&self) -> NonNull<dyn RenderingServer> {
        // A game only draws during a turn, which is when it is lent.
        self.renderer.get().expect("the renderer is lent")
    }
}

/// The breakpoints of one Play, and the way into its runs.
#[derive(Clone)]
pub struct Debugging {
    debugger: Debugger,
    link: Rc<Link>,
}

impl Default for Debugging {
    fn default() -> Self {
        let link: Rc<Link> = Rc::default();
        let inside = link.clone();
        let debugger = Debugger::new(move |stopped| {
            // A script run outside a `Run` goes on: nobody could answer.
            let Some(yielder) = inside.yielder.take() else {
                return Resume::Continue;
            };
            // SAFETY: the yielder lives as long as the run we are in.
            let turn = unsafe { yielder.as_ref() };
            let mut command = turn.suspend(Box::new(Said::Stopped(Stop {
                reason: stopped.reason.clone(),
                frames: stopped.frames.clone(),
            })));
            let resume = loop {
                match command {
                    Command::Eval(frame, source) => {
                        command =
                            turn.suspend(Box::new(Said::Answer(stopped.eval(frame, &source))));
                    }
                    Command::Go(resume) => break resume,
                    Command::Start => break Resume::Continue,
                }
            };
            inside.yielder.set(Some(yielder));
            resume
        });
        Self { debugger, link }
    }
}

impl Debugging {
    /// Breakpoints and what stops, for the game's script host.
    pub fn debugger(&self) -> &Debugger {
        &self.debugger
    }

    /// Run `work`, which may stop at a breakpoint.
    pub fn run<T: 'static>(
        &self,
        rendering: &mut dyn RenderingServer,
        work: impl FnOnce(&mut dyn RenderingServer) -> T + 'static,
    ) -> Result<Turn<T>, String> {
        let stack = DefaultStack::new(STACK).map_err(|e| format!("no stack to debug on: {e}"))?;
        let link = self.link.clone();
        // Boxed too: it holds the game.
        let work: Work<T> = Box::new(work);
        let coroutine = Coroutine::with_stack(stack, move |yielder: &Inside, _| {
            link.yielder.set(Some(NonNull::from(yielder)));
            let mut lent = lent::Lent(link.clone());
            let done = Box::new(work(&mut lent));
            link.yielder.set(None);
            done
        });
        let run = Run {
            coroutine: Some(coroutine),
            link: self.link.clone(),
            stop: RefCell::new(None),
        };
        Ok(run.turn(rendering, Command::Start))
    }
}

/// How a turn of the game ended.
pub enum Turn<T> {
    Done(T),
    Stopped(Run<T>),
}

/// A game stopped inside a script. Dropping it ends the script first.
pub struct Run<T> {
    coroutine: Option<Coroutine<Command, Box<Said>, Box<T>, DefaultStack>>,
    link: Rc<Link>,
    stop: RefCell<Option<Stop>>,
}

impl<T> Run<T> {
    /// Where it is stopped.
    pub fn stop(&self) -> Stop {
        self.stop.borrow().clone().expect("a stopped run")
    }

    fn resume(
        &mut self,
        rendering: &mut dyn RenderingServer,
        command: Command,
    ) -> CoroutineResult<Box<Said>, Box<T>> {
        // SAFETY: only the lifetime is dropped from the type; the pointer
        // is cleared before this returns, while `rendering` is borrowed.
        let lent = unsafe {
            std::mem::transmute::<
                NonNull<dyn RenderingServer + '_>,
                NonNull<dyn RenderingServer + 'static>,
            >(NonNull::from(rendering))
        };
        self.link.renderer.set(Some(lent));
        let said = self
            .coroutine
            .as_mut()
            .expect("a stopped run")
            .resume(command);
        self.link.renderer.set(None);
        said
    }

    fn turn(mut self, rendering: &mut dyn RenderingServer, command: Command) -> Turn<T> {
        match self.resume(rendering, command) {
            CoroutineResult::Yield(said) => {
                // An answer nobody asked for leaves it where it was.
                if let Said::Stopped(stop) = *said {
                    *self.stop.borrow_mut() = Some(stop);
                }
                Turn::Stopped(self)
            }
            CoroutineResult::Return(done) => {
                self.coroutine = None;
                Turn::Done(*done)
            }
        }
    }

    /// Run `source` as stack frame `frame` would see it.
    pub fn eval(
        &mut self,
        rendering: &mut dyn RenderingServer,
        frame: usize,
        source: &str,
    ) -> Result<Answer, String> {
        match self.resume(rendering, Command::Eval(frame, source.to_string())) {
            CoroutineResult::Yield(said) => match *said {
                Said::Answer(answer) => answer,
                Said::Stopped(_) => Err("the script is not stopped".into()),
            },
            CoroutineResult::Return(_) => Err("the script ended".into()),
        }
    }

    /// Go on, to the next stop or to the end of the work.
    pub fn go(self, rendering: &mut dyn RenderingServer, resume: Resume) -> Turn<T> {
        self.turn(rendering, Command::Go(resume))
    }

    /// End the script and finish the work.
    pub fn finish(mut self, rendering: &mut dyn RenderingServer) -> Option<T> {
        self.end(rendering)
    }

    fn end(&mut self, rendering: &mut dyn RenderingServer) -> Option<T> {
        // `Stop` takes every breakpoint away, so one turn is enough; a
        // stack is never dropped with a script on it.
        while self.coroutine.is_some() {
            if let CoroutineResult::Return(done) = self.resume(rendering, Command::Go(Resume::Stop))
            {
                self.coroutine = None;
                return Some(*done);
            }
        }
        None
    }
}

impl<T> Drop for Run<T> {
    fn drop(&mut self) {
        // With nothing to draw on: a game being thrown away.
        let mut nowhere = ember_servers::MockRenderer::new();
        self.end(&mut nowhere);
    }
}
