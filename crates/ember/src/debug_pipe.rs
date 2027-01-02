//! A game that can be debugged from outside it (ADR-163): by the editor
//! that started it, over its standard input and output, or from another
//! computer, over a socket (`ember-player --debug <address>`).

use ember_core::{MainLoop, PlatformRequest};
use ember_input::{Input, InputSink};
use ember_script::debug::wire::{self, Served, ToGame};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::Receiver;
use std::time::Duration;

/// The lines the game's Profiler pipe would have read from stdin.
pub(crate) type Rest = Box<dyn BufRead + Send>;

/// Where a debugger talks from, before the game loads.
pub(crate) struct Link {
    heard: Receiver<ToGame>,
    out: Box<dyn Write + Send>,
}

impl Link {
    /// The editor's pipe. The second value is the rest of stdin.
    pub(crate) fn over_stdio() -> std::io::Result<(Self, Rest)> {
        let (read, write) = std::io::pipe()?;
        let (send, heard) = wire::line_channel();
        wire::listen(
            BufReader::new(std::io::stdin()),
            send,
            Some(Box::new(write)),
        );
        let out = Box::new(std::io::stdout());
        Ok((Self { heard, out }, Box::new(BufReader::new(read))))
    }

    /// Wait on `address` for a debugger that knows the token printed
    /// here. Nothing listens unless the game was started asking for it.
    pub(crate) fn over_socket(address: &str) -> Result<Self, String> {
        let listener = TcpListener::bind(address).map_err(|e| format!("{address}: {e}"))?;
        let token = token()?;
        let at = listener.local_addr().map_err(|e| e.to_string())?;
        println!("ember: waiting for a debugger on {at}, token {token}");
        let _ = std::io::stdout().flush();
        loop {
            let (stream, from) = listener.accept().map_err(|e| e.to_string())?;
            match greeted(&stream, &token) {
                Ok(()) => {
                    let out = stream.try_clone().map_err(|e| e.to_string())?;
                    let (send, heard) = wire::line_channel();
                    wire::listen(BufReader::new(stream), send, None);
                    return Ok(Self {
                        heard,
                        out: Box::new(out),
                    });
                }
                Err(e) => eprintln!("ember: refused a debugger from {from}: {e}"),
            }
        }
    }

    /// The game's end, once the debugger has said what to stop at.
    pub(crate) fn serve(self) -> Served {
        let served = wire::serve(self.heard, self.out);
        served.wait_for_go();
        served
    }
}

/// The first line must be the token. Read a byte at a time, so that
/// nothing after it is taken from the stream.
fn greeted(mut stream: &TcpStream, token: &str) -> Result<(), String> {
    let wait = Some(Duration::from_secs(5));
    stream.set_read_timeout(wait).map_err(|e| e.to_string())?;
    let mut line = Vec::new();
    let mut byte = [0];
    while line.len() < 200 {
        stream.read_exact(&mut byte).map_err(|e| e.to_string())?;
        if byte[0] == b'\n' {
            break;
        }
        line.push(byte[0]);
    }
    stream.set_read_timeout(None).map_err(|e| e.to_string())?;
    match ToGame::read(&String::from_utf8_lossy(&line)) {
        Some(ToGame::Token(given)) if given == token => Ok(()),
        _ => Err("wrong token".into()),
    }
}

fn token() -> Result<String, String> {
    let mut bytes = [0u8; 12];
    getrandom::fill(&mut bytes).map_err(|e| format!("no random token: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// `game`, taking the debugger's changes once a frame.
pub(crate) struct Debugged<G> {
    pub game: G,
    pub served: Served,
}

impl<G: MainLoop> MainLoop for Debugged<G> {
    fn init(&mut self) -> bool {
        self.game.init()
    }
    fn process(&mut self, dt: f32) -> bool {
        self.served.poll();
        self.game.process(dt)
    }
    fn physics_process(&mut self, fixed_dt: f32) {
        self.game.physics_process(fixed_dt);
    }
    fn draw(&mut self) {
        self.game.draw();
    }
    fn finalize(&mut self) {
        self.game.finalize();
    }
    fn resize(&mut self, width: f32, height: f32) {
        self.game.resize(width, height);
    }
    fn take_errors(&mut self) -> Vec<String> {
        self.game.take_errors()
    }
    fn take_warnings(&mut self) -> Vec<String> {
        self.game.take_warnings()
    }
    fn take_requests(&mut self) -> Vec<PlatformRequest> {
        self.game.take_requests()
    }
}

impl<G: InputSink> InputSink for Debugged<G> {
    fn set_input(&mut self, input: Input) {
        self.game.set_input(input);
    }
}
