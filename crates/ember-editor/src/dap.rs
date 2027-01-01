//! `ember-editor debug-adapter [<game folder>]` (ADR-163): the Debug
//! Adapter Protocol on standard input and output, for Zed, Neovim, Helix
//! and VS Code. It launches the game in `ember-player`, or attaches to
//! one waiting with `ember-player --debug <address>`.

use crate::play::OutputLine;
use crate::play_window::{PlayWindow, WindowState, player_in};
use ember_script::debug::wire::{FromGame, ToGame};
use ember_script::debug::{Answer, Breakpoint, Frame, Reason, Resume, Var};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

/// The one thread a game's scripts run on.
const THREAD: u64 = 1;
const ANSWER: Duration = Duration::from_secs(5);

/// A game waiting on a socket.
struct Remote {
    stream: TcpStream,
    said: Receiver<FromGame>,
    asked: u64,
    heard: Vec<FromGame>,
}

enum Game {
    None,
    Launched(PlayWindow),
    Attached(Remote),
}

impl Game {
    fn tell(&mut self, message: &ToGame) {
        match self {
            Self::None => {}
            Self::Launched(window) => window.tell(message),
            Self::Attached(remote) => {
                let _ = writeln!(remote.stream, "{}", message.line());
            }
        }
    }

    fn said(&mut self) -> Vec<FromGame> {
        match self {
            Self::None => Vec::new(),
            Self::Launched(window) => window.take_debug(),
            Self::Attached(remote) => {
                let mut said = std::mem::take(&mut remote.heard);
                said.extend(remote.said.try_iter());
                said
            }
        }
    }

    fn eval(&mut self, frame: usize, source: &str) -> Result<Answer, String> {
        match self {
            Self::None => Err("no game".into()),
            Self::Launched(window) => window.eval(frame, source),
            Self::Attached(remote) => {
                remote.asked += 1;
                let id = remote.asked;
                let ask = ToGame::Eval {
                    id,
                    frame,
                    source: source.into(),
                };
                writeln!(remote.stream, "{}", ask.line()).map_err(|e| e.to_string())?;
                loop {
                    match remote.said.recv_timeout(ANSWER) {
                        Ok(FromGame::Answer { id: of, answer }) if of == id => return answer,
                        Ok(FromGame::Answer { .. }) => {}
                        Ok(other) => remote.heard.push(other),
                        Err(_) => return Err("the game does not answer".into()),
                    }
                }
            }
        }
    }
}

/// What a `variablesReference` stands for.
#[derive(Clone)]
enum Scope {
    Locals(usize),
    Upvalues(usize),
    /// What the expression holds, in a frame.
    Of(usize, String),
}

/// The adapter's side of one session.
pub struct Adapter<W: Write> {
    out: W,
    sent: u64,
    /// The game folder, for its scripts' paths.
    root: PathBuf,
    player: PathBuf,
    game: Game,
    /// `launch` or `attach`, waiting for `configurationDone`.
    start: Option<Value>,
    breakpoints: BTreeMap<String, Vec<Breakpoint>>,
    stop_on_error: bool,
    frames: Vec<Frame>,
    scopes: Vec<Scope>,
    done: bool,
}

impl<W: Write> Adapter<W> {
    pub fn new(out: W, root: PathBuf, player: PathBuf) -> Self {
        Self {
            out,
            sent: 0,
            root,
            player,
            game: Game::None,
            start: None,
            breakpoints: BTreeMap::new(),
            stop_on_error: false,
            frames: Vec::new(),
            scopes: Vec::new(),
            done: false,
        }
    }

    /// The client said goodbye.
    pub fn done(&self) -> bool {
        self.done
    }

    fn send(&mut self, mut message: Value) {
        self.sent += 1;
        message["seq"] = json!(self.sent);
        let body = message.to_string();
        let _ = write!(self.out, "Content-Length: {}\r\n\r\n{body}", body.len());
        let _ = self.out.flush();
    }

    fn event(&mut self, event: &str, body: Value) {
        self.send(json!({ "type": "event", "event": event, "body": body }));
    }

    fn output(&mut self, category: &str, text: &str) {
        self.event(
            "output",
            json!({ "category": category, "output": format!("{text}\n") }),
        );
    }

    /// A script's path in the game, from the editor's whole one.
    fn in_game(&self, path: &str) -> Option<String> {
        let whole = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        let path = whole(Path::new(path));
        let relative = path.strip_prefix(whole(&self.root)).ok()?;
        Some(relative.to_string_lossy().replace('\\', "/"))
    }

    /// Answer one request of the client's.
    pub fn request(&mut self, request: &Value) {
        let command = request["command"].as_str().unwrap_or_default().to_string();
        let args = &request["arguments"];
        let reply = self.run(&command, args);
        let mut response = json!({
            "type": "response",
            "request_seq": request["seq"],
            "command": command,
            "success": reply.is_ok(),
        });
        match reply {
            Ok(body) => response["body"] = body,
            Err(e) => response["message"] = json!(e),
        }
        self.send(response);
        match command.as_str() {
            "initialize" => self.event("initialized", json!({})),
            "disconnect" | "terminate" => self.event("terminated", json!({})),
            _ => {}
        }
    }

    fn run(&mut self, command: &str, args: &Value) -> Result<Value, String> {
        Ok(match command {
            "initialize" => json!({
                "supportsConfigurationDoneRequest": true,
                "supportsConditionalBreakpoints": true,
                "supportsEvaluateForHovers": true,
                "supportsTerminateRequest": true,
                "exceptionBreakpointFilters": [
                    { "filter": "errors", "label": "Stop on errors", "default": false }
                ],
            }),
            "launch" | "attach" => {
                if let Some(game) = args["game"].as_str() {
                    self.root = PathBuf::from(game);
                }
                self.start = Some(json!({ "how": command, "with": args }));
                json!({})
            }
            "setBreakpoints" => self.set_breakpoints(args)?,
            "setExceptionBreakpoints" => {
                self.stop_on_error = args["filters"]
                    .as_array()
                    .is_some_and(|f| f.iter().any(|f| f == "errors"));
                self.game.tell(&ToGame::StopOnError(self.stop_on_error));
                json!({})
            }
            "configurationDone" => {
                self.start_game()?;
                json!({})
            }
            "threads" => json!({ "threads": [{ "id": THREAD, "name": "scripts" }] }),
            "stackTrace" => self.stack_trace(),
            "scopes" => {
                let frame = args["frameId"].as_u64().unwrap_or(0) as usize;
                let locals = self.scope(Scope::Locals(frame));
                let upvalues = self.scope(Scope::Upvalues(frame));
                json!({ "scopes": [
                    { "name": "Locals", "variablesReference": locals, "expensive": false },
                    { "name": "Upvalues", "variablesReference": upvalues, "expensive": false },
                ] })
            }
            "variables" => self.variables(args)?,
            "evaluate" => {
                let source = args["expression"].as_str().ok_or("no expression")?;
                let frame = args["frameId"].as_u64().unwrap_or(0) as usize;
                let answer = self.game.eval(frame, source)?;
                let reference = if answer.value.has_children {
                    self.scope(Scope::Of(frame, source.into()))
                } else {
                    0
                };
                json!({
                    "result": answer.value.value,
                    "type": answer.value.kind,
                    "variablesReference": reference,
                })
            }
            "continue" => {
                self.go(Resume::Continue);
                json!({ "allThreadsContinued": true })
            }
            "next" => {
                self.go(Resume::Over);
                json!({})
            }
            "stepIn" => {
                self.go(Resume::Into);
                json!({})
            }
            "stepOut" => {
                self.go(Resume::Out);
                json!({})
            }
            "disconnect" | "terminate" => {
                self.end();
                json!({})
            }
            other => return Err(format!("`{other}` is not supported")),
        })
    }

    fn set_breakpoints(&mut self, args: &Value) -> Result<Value, String> {
        let path = args["source"]["path"].as_str().ok_or("no source path")?;
        let wanted: Vec<Breakpoint> = args["breakpoints"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|b| {
                        Some(Breakpoint {
                            line: u32::try_from(b["line"].as_u64()?).ok()?,
                            condition: b["condition"].as_str().map(str::to_string),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let inside = self.in_game(path);
        let said: Vec<Value> = wanted
            .iter()
            .map(|b| json!({ "verified": inside.is_some(), "line": b.line }))
            .collect();
        if let Some(path) = inside {
            self.breakpoints.insert(path.clone(), wanted.clone());
            self.game.tell(&ToGame::Breakpoints { path, list: wanted });
        }
        Ok(json!({ "breakpoints": said }))
    }

    fn start_game(&mut self) -> Result<(), String> {
        let start = self.start.take().ok_or("launch or attach first")?;
        let args = &start["with"];
        if start["how"] == "attach" {
            let address = args["address"].as_str().ok_or("`address` is missing")?;
            let token = args["token"].as_str().ok_or("`token` is missing")?;
            let stream = TcpStream::connect(address).map_err(|e| format!("{address}: {e}"))?;
            let read = stream.try_clone().map_err(|e| e.to_string())?;
            let (send, said) = channel();
            std::thread::spawn(move || {
                for line in BufReader::new(read).lines() {
                    let Ok(line) = line else { break };
                    if let Some(message) = FromGame::read(&line)
                        && send.send(message).is_err()
                    {
                        break;
                    }
                }
            });
            self.game = Game::Attached(Remote {
                stream,
                said,
                asked: 0,
                heard: Vec::new(),
            });
            self.game.tell(&ToGame::Token(token.into()));
            for (path, list) in self.breakpoints.clone() {
                self.game.tell(&ToGame::Breakpoints { path, list });
            }
            self.game.tell(&ToGame::StopOnError(self.stop_on_error));
            self.game.tell(&ToGame::Go(Resume::Continue));
        } else {
            let scene = args["scene"].as_str();
            let window = PlayWindow::start_debugged(
                &self.player,
                &self.root,
                scene,
                &self.breakpoints,
                self.stop_on_error,
            )?;
            self.game = Game::Launched(window);
        }
        Ok(())
    }

    fn go(&mut self, resume: Resume) {
        self.frames.clear();
        self.scopes.clear();
        self.game.tell(&ToGame::Go(resume));
    }

    fn end(&mut self) {
        if let Game::Launched(window) = std::mem::replace(&mut self.game, Game::None) {
            window.stop();
        }
        self.done = true;
    }

    fn scope(&mut self, scope: Scope) -> usize {
        self.scopes.push(scope);
        self.scopes.len()
    }

    fn stack_trace(&self) -> Value {
        let frames: Vec<Value> = self
            .frames
            .iter()
            .enumerate()
            .map(|(id, f)| {
                let name = match f.function.as_str() {
                    "" => "(file)",
                    name => name,
                };
                let path = self.root.join(&f.path);
                json!({
                    "id": id,
                    "name": name,
                    "line": f.line,
                    "column": 1,
                    "source": { "name": f.path, "path": path.to_string_lossy() },
                })
            })
            .collect();
        json!({ "totalFrames": frames.len(), "stackFrames": frames })
    }

    fn variables(&mut self, args: &Value) -> Result<Value, String> {
        let reference = args["variablesReference"].as_u64().unwrap_or(0) as usize;
        let scope = reference
            .checked_sub(1)
            .and_then(|i| self.scopes.get(i))
            .cloned()
            .ok_or("no such variables")?;
        let (frame, vars, parent): (usize, Vec<Var>, Option<String>) = match scope {
            Scope::Locals(f) | Scope::Upvalues(f) => {
                let frame = self.frames.get(f).ok_or("no such frame")?;
                let vars = match scope {
                    Scope::Locals(_) => frame.locals.clone(),
                    _ => frame.upvalues.clone(),
                };
                (f, vars, None)
            }
            Scope::Of(f, source) => {
                let vars = self.game.eval(f, &source)?.children;
                (f, vars, Some(source))
            }
        };
        let variables: Vec<Value> = vars
            .iter()
            .map(|v| {
                let path = match &parent {
                    None => v.name.clone(),
                    Some(parent) if v.name.starts_with('[') => format!("{parent}{}", v.name),
                    Some(parent) => format!("{parent}[{:?}]", v.name),
                };
                let reference = if v.has_children {
                    self.scope(Scope::Of(frame, path))
                } else {
                    0
                };
                json!({
                    "name": v.name,
                    "value": v.value,
                    "type": v.kind,
                    "variablesReference": reference,
                })
            })
            .collect();
        Ok(json!({ "variables": variables }))
    }

    /// Pass on what the game said and printed, and notice its end.
    pub fn poll(&mut self) {
        let mut lines = Vec::new();
        let mut ended = None;
        if let Game::Launched(window) = &mut self.game {
            lines = window.take_output();
            if let WindowState::Exited(code) = window.poll() {
                lines.extend(window.finish());
                ended = Some(code);
            }
        }
        for line in lines {
            let category = match line {
                OutputLine::Error(_) => "stderr",
                _ => "stdout",
            };
            self.output(category, line.text());
        }
        for message in self.game.said() {
            let FromGame::Stopped { reason, frames } = message else {
                continue;
            };
            self.frames = frames;
            self.scopes.clear();
            let (reason, text) = match reason {
                Reason::Breakpoint => ("breakpoint", None),
                Reason::Step => ("step", None),
                Reason::Condition(e) => ("breakpoint", Some(e)),
                Reason::Error(e) => ("exception", Some(e)),
            };
            self.event(
                "stopped",
                json!({ "reason": reason, "text": text, "threadId": THREAD, "allThreadsStopped": true }),
            );
        }
        if let Some(code) = ended {
            self.game = Game::None;
            self.event("exited", json!({ "exitCode": code.unwrap_or(1) }));
            self.event("terminated", json!({}));
        }
    }
}

/// The next message: headers, a blank line, then that many bytes.
fn read_message(input: &mut impl BufRead) -> Option<Value> {
    let mut length = None;
    loop {
        let mut header = String::new();
        if input.read_line(&mut header).ok()? == 0 {
            return None;
        }
        let header = header.trim();
        if header.is_empty() {
            break;
        }
        if let Some(value) = header.strip_prefix("Content-Length:") {
            length = value.trim().parse::<usize>().ok();
        }
    }
    let length = length.filter(|&n| n <= 1 << 20)?;
    let mut body = vec![0; length];
    input.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

/// Serve the client on `input` and `out` until it leaves.
pub fn serve(
    input: impl BufRead + Send + 'static,
    out: impl Write,
    root: PathBuf,
    player: PathBuf,
) {
    let (send, requests) = channel();
    std::thread::spawn(move || {
        let mut input = input;
        while let Some(message) = read_message(&mut input) {
            if send.send(message).is_err() {
                break;
            }
        }
    });
    let mut adapter = Adapter::new(out, root, player);
    while !adapter.done() {
        match requests.recv_timeout(Duration::from_millis(15)) {
            Ok(request) => adapter.request(&request),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                adapter.end();
                break;
            }
        }
        adapter.poll();
    }
}

/// The command, after its name.
pub fn run(args: &[String]) -> Result<(), String> {
    let root = match args {
        [] => std::env::current_dir().map_err(|e| e.to_string())?,
        [folder] if !folder.starts_with('-') => PathBuf::from(folder),
        _ => return Err("usage: ember-editor debug-adapter [<game folder>]".into()),
    };
    let dir = crate::export::player_dir().unwrap_or_else(|| PathBuf::from("."));
    serve(
        BufReader::new(std::io::stdin()),
        std::io::stdout().lock(),
        root,
        player_in(&dir),
    );
    Ok(())
}
