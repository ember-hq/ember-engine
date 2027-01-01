//! Debugging a game in another process (ADR-163): one message a line,
//! over its standard input and output or a socket. The game waits where
//! it stops; the other end asks.

use super::{Answer, Breakpoint, Debugger, Frame, Reason, Resume, Stopped};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::io::{BufRead, Write};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};

/// What starts a line of the game's that is not its own printing.
pub const MARK: &str = "@ember-debug ";
/// Set (to anything) by the editor when it runs a game to debug it.
pub const PIPE_ENV: &str = "EMBER_DEBUG_PIPE";

/// To the game.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum ToGame {
    /// First on a socket: what the game printed at its start.
    Token(String),
    Breakpoints {
        path: String,
        list: Vec<Breakpoint>,
    },
    StopOnError(bool),
    Go(Resume),
    Eval {
        id: u64,
        frame: usize,
        source: String,
    },
}

/// From the game.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum FromGame {
    Stopped {
        reason: Reason,
        frames: Vec<Frame>,
    },
    Answer {
        id: u64,
        answer: Result<Answer, String>,
    },
    Resumed,
}

impl ToGame {
    /// The message as a line, without its end.
    pub fn line(&self) -> String {
        format!("{MARK}{}", ron::to_string(self).unwrap_or_default())
    }

    /// `None` when `line` is not a message.
    pub fn read(line: &str) -> Option<Self> {
        ron::from_str(line.trim_end().strip_prefix(MARK)?).ok()
    }
}

impl FromGame {
    pub fn line(&self) -> String {
        format!("{MARK}{}", ron::to_string(self).unwrap_or_default())
    }

    pub fn read(line: &str) -> Option<Self> {
        ron::from_str(line.trim_end().strip_prefix(MARK)?).ok()
    }
}

struct Wire {
    heard: Receiver<ToGame>,
    out: RefCell<Box<dyn Write>>,
    debugger: RefCell<Option<Debugger>>,
}

impl Wire {
    fn say(&self, message: &FromGame) {
        let mut out = self.out.borrow_mut();
        let _ = writeln!(out, "{}", message.line()).and_then(|()| out.flush());
    }

    /// What changes the breakpoints, stopped or not.
    fn set(&self, message: ToGame) {
        let Some(debugger) = self.debugger.borrow().clone() else {
            return;
        };
        match message {
            ToGame::Breakpoints { path, list } => debugger.set_breakpoints(&path, list),
            ToGame::StopOnError(on) => debugger.set_stop_on_error(on),
            _ => {}
        }
    }

    fn stopped(&self, stopped: &Stopped) -> Resume {
        self.say(&FromGame::Stopped {
            reason: stopped.reason.clone(),
            frames: stopped.frames.clone(),
        });
        loop {
            match self.heard.recv() {
                Ok(ToGame::Go(resume)) => {
                    self.say(&FromGame::Resumed);
                    return resume;
                }
                Ok(ToGame::Eval { id, frame, source }) => {
                    let answer = stopped.eval(frame, &source);
                    self.say(&FromGame::Answer { id, answer });
                }
                Ok(other) => self.set(other),
                // Nobody left to ask: let the game run.
                Err(_) => {
                    if let Some(debugger) = self.debugger.borrow().clone() {
                        for path in debugger.breakpoints().keys() {
                            debugger.set_breakpoints(path, Vec::new());
                        }
                        debugger.set_stop_on_error(false);
                    }
                    return Resume::Continue;
                }
            }
        }
    }
}

/// The game's end of the wire.
#[derive(Clone)]
pub struct Served(Rc<Wire>);

impl Served {
    /// Give it to the game's script host.
    pub fn debugger(&self) -> Debugger {
        self.0.debugger.borrow().clone().expect("set when made")
    }

    /// Take the breakpoints, up to the debugger's first `Go`: before the
    /// game loads, so that its `ready` can stop.
    pub fn wait_for_go(&self) {
        while let Ok(message) = self.0.heard.recv() {
            if matches!(message, ToGame::Go(_)) {
                return;
            }
            self.0.set(message);
        }
    }

    /// Take what came since the last call: once a frame.
    pub fn poll(&self) {
        while let Ok(message) = self.0.heard.try_recv() {
            self.0.set(message);
        }
    }
}

/// Send each message of `input` to `heard` until it closes, on a thread;
/// other lines go to `rest`.
pub fn listen(
    input: impl BufRead + Send + 'static,
    heard: Sender<ToGame>,
    mut rest: Option<Box<dyn Write + Send>>,
) {
    std::thread::spawn(move || {
        for line in input.lines() {
            let Ok(line) = line else { break };
            match ToGame::read(&line) {
                Some(message) => {
                    if heard.send(message).is_err() {
                        break;
                    }
                }
                None => {
                    if let Some(rest) = &mut rest {
                        let _ = writeln!(rest, "{line}");
                    }
                }
            }
        }
    });
}

/// Serve a debugger that speaks on `heard` and listens on `out`.
pub fn serve(heard: Receiver<ToGame>, out: impl Write + 'static) -> Served {
    let wire = Rc::new(Wire {
        heard,
        out: RefCell::new(Box::new(out)),
        debugger: RefCell::new(None),
    });
    let inside = Rc::downgrade(&wire);
    let debugger = Debugger::new(move |stopped| {
        inside
            .upgrade()
            .map_or(Resume::Continue, |wire| wire.stopped(stopped))
    });
    *wire.debugger.borrow_mut() = Some(debugger);
    Served(wire)
}

/// A new channel for [`listen`] and [`serve`].
pub fn line_channel() -> (Sender<ToGame>, Receiver<ToGame>) {
    channel()
}
