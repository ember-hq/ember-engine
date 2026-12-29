//! What a game asks of the page around its canvas (ADR-093): copying
//! and pasted text, a saved file and files taken in, fullscreen, which
//! way up, the safe area, a shake.
//!
//! A browser allows several of these only just after a click or a key.
//! A game asks in its frame, which is a little later, and may ask with
//! no click at all: what the browser refuses waits for the player's next
//! click, tap or key, and is tried once more.
//!
//! Not every browser has every one of these, and calling one that is
//! missing would stop the module. So they are looked up by name first
//! ([`call`]).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use ember_core::Orientation;
use ember_core::math::Insets;
use ember_input::{Input, OpenedFile};
use ember_platform::{MAX_FILE_BYTES, as_text, safe_name};
use js_sys::{Array, Function, Promise, Reflect};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, future_to_promise, spawn_local};
use web_sys::{
    Blob, BlobPropertyBag, ClipboardEvent, Document, DragEvent, Event, File, FileList,
    HtmlAnchorElement, HtmlCanvasElement, HtmlElement, HtmlInputElement, HtmlTextAreaElement, Url,
    Window,
};

use crate::input::{asked, sides};
use crate::page::{focus, listen, why};

/// Something asked of the browser. It may answer later, by a promise.
type Ask = Box<dyn Fn() -> Result<JsValue, JsValue>>;

/// How long a saved file's address stays good, in milliseconds.
const SAVED_FOR: i32 = 10_000;

/// Call the method `name` of `object`, or say that there is none.
fn call(object: &JsValue, name: &str, args: &[JsValue]) -> Result<JsValue, JsValue> {
    let method: Function = Reflect::get(object, &name.into())?
        .dyn_into()
        .map_err(|_| JsValue::from_str(&format!("this browser has no {name}")))?;
    method.apply(object, &args.iter().collect::<Array>())
}

/// What the page holds for the game's next frame.
#[derive(Default)]
struct Held {
    /// Asks for the player's next click, tap or key.
    waiting: RefCell<Vec<Ask>>,
    pasted: RefCell<String>,
    files: RefCell<Vec<OpenedFile>>,
    /// The safe area, until the page changes size.
    insets: Cell<Option<Insets>>,
    orientation: Cell<Orientation>,
}

/// The page around the canvas, for one run.
pub struct System {
    window: Window,
    document: Document,
    canvas: HtmlCanvasElement,
    held: Rc<Held>,
    touch: bool,
    /// The safe area the page's address asks for, to try one on a
    /// desktop: `?ember_insets=47,0,34,0`.
    told: Option<Insets>,
    /// Where the browser's own is read.
    probe: Option<HtmlElement>,
    picker: Option<HtmlInputElement>,
    exported: Option<Result<String, String>>,
}

impl System {
    pub fn new(window: &Window, document: &Document, canvas: &HtmlCanvasElement) -> Self {
        let query = window.location().search().unwrap_or_default();
        let held = Rc::new(Held::default());
        hear(window, document, &held);
        let told = asked(&query, "ember_insets")
            .and_then(sides)
            .map(|[top, right, bottom, left]| Insets::new(top, right, bottom, left));
        Self {
            touch: is_touch(window),
            probe: if told.is_none() {
                probe(document).ok()
            } else {
                None
            },
            told,
            window: window.clone(),
            document: document.clone(),
            canvas: canvas.clone(),
            held,
            picker: None,
            exported: None,
        }
    }

    /// Ask now, or on the player's next gesture where the browser says
    /// this is not one.
    fn soon(&self, ask: Ask) {
        let activation = Reflect::get(&self.window.navigator(), &"userActivation".into());
        let active = activation
            .and_then(|a| Reflect::get(&a, &"isActive".into()))
            .ok()
            .and_then(|a| a.as_bool());
        if active == Some(false) {
            self.held.waiting.borrow_mut().push(ask);
        } else {
            attempt(ask, Some(Rc::clone(&self.held)));
        }
    }

    pub fn is_fullscreen(&self) -> bool {
        self.document.fullscreen_element().is_some()
    }

    pub fn fullscreen(&self, on: bool) {
        if on {
            let (document, canvas) = (self.document.clone(), self.canvas.clone());
            self.soon(Box::new(move || {
                if document.fullscreen_element().is_some() {
                    return Ok(JsValue::UNDEFINED);
                }
                call(&canvas, "requestFullscreen", &[])
            }));
        } else {
            // Fullscreen asked for and not had yet is not wanted now.
            self.held.waiting.borrow_mut().clear();
            if self.is_fullscreen() {
                let document = self.document.clone();
                attempt(
                    Box::new(move || call(&document, "exitFullscreen", &[])),
                    None,
                );
            }
        }
    }

    pub fn copy(&self, text: String) {
        let (window, document) = (self.window.clone(), self.document.clone());
        let canvas = self.canvas.clone();
        self.soon(Box::new(move || {
            let written = Reflect::get(&window.navigator(), &"clipboard".into())
                .and_then(|board| call(&board, "writeText", &[text.as_str().into()]));
            // A frame without the right to it (itch.io's can be one)
            // refuses, but still copies the old way.
            let (document, canvas, text) = (document.clone(), canvas.clone(), text.clone());
            let Ok(written) = written else {
                return copy_by_hand(&document, &canvas, &text);
            };
            Ok(future_to_promise(async move {
                match JsFuture::from(Promise::resolve(&written)).await {
                    Ok(done) => Ok(done),
                    Err(_) => copy_by_hand(&document, &canvas, &text),
                }
            })
            .into())
        }));
    }

    /// Give the player `text` as a download named `name`.
    pub fn save(&mut self, name: &str, text: String) {
        let name = safe_name(name);
        self.exported = Some(Ok(name.clone()));
        let (window, document) = (self.window.clone(), self.document.clone());
        self.soon(Box::new(move || download(&window, &document, &name, &text)));
    }

    /// Open the file picker, for files like `accept` (`.txt`).
    pub fn pick(&mut self, accept: Option<String>) {
        if self.picker.is_none() {
            match picker(&self.document, &self.canvas, &self.held) {
                Ok(made) => self.picker = Some(made),
                Err(e) => ember_core::log_warn!("no file can be picked: {}", why(&e)),
            }
        }
        let Some(picker) = self.picker.clone() else {
            return;
        };
        self.soon(Box::new(move || {
            picker.set_accept(accept.as_deref().unwrap_or_default());
            // `showPicker` says when it may not; `click` just does
            // nothing.
            if Reflect::has(&picker, &"showPicker".into())? {
                call(&picker, "showPicker", &[])
            } else {
                picker.click();
                Ok(JsValue::UNDEFINED)
            }
        }));
    }

    pub fn vibrate(&self, ms: u32) {
        // Few browsers shake; the game does not mind.
        let _ = call(&self.window.navigator(), "vibrate", &[ms.into()]);
    }

    pub fn orient(&self, orientation: Orientation) {
        self.held.orientation.set(orientation);
        lock(&self.window, &self.document, orientation);
    }

    /// What a notch or a round corner covers, in the page's own pixels.
    pub fn safe_insets(&self) -> Insets {
        if let Some(told) = self.told {
            return told;
        }
        if let Some(known) = self.held.insets.get() {
            return known;
        }
        let read = self
            .probe
            .as_ref()
            .map_or(Insets::ZERO, |probe| paddings(&self.window, probe));
        self.held.insets.set(Some(read));
        read
    }

    /// What the page has for this frame's input.
    pub fn fill(&mut self, input: &mut Input) {
        let pasted = std::mem::take(&mut *self.held.pasted.borrow_mut());
        input.pasted = Some(pasted).filter(|text| !text.is_empty());
        input.files = std::mem::take(&mut *self.held.files.borrow_mut());
        input.exported = self.exported.take();
        input.fullscreen = self.is_fullscreen();
        input.touch_screen |= self.touch;
    }
}

/// Ask. Where the browser refuses, `later` keeps it for the player's
/// next gesture; without, that was the last try.
fn attempt(ask: Ask, later: Option<Rc<Held>>) {
    let answer = ask();
    spawn_local(async move {
        let refused = match answer {
            Ok(answer) => JsFuture::from(Promise::resolve(&answer)).await.err(),
            Err(e) => Some(e),
        };
        match (refused, later) {
            (Some(_), Some(held)) => held.waiting.borrow_mut().push(ask),
            (Some(e), None) => ember_core::log_warn!("the browser refused: {}", why(&e)),
            (None, _) => {}
        }
    });
}

/// Hear what the page is given and what it becomes.
fn hear(window: &Window, document: &Document, held: &Rc<Held>) {
    for gesture in ["pointerup", "touchend", "keyup"] {
        let held = Rc::clone(held);
        listen(window, gesture, move |_: Event| {
            let now = std::mem::take(&mut *held.waiting.borrow_mut());
            for ask in now {
                attempt(ask, None);
            }
        });
    }

    let to = Rc::clone(held);
    listen(window, "paste", move |event: ClipboardEvent| {
        let text = event
            .clipboard_data()
            .and_then(|data| data.get_data("text").ok());
        to.pasted.borrow_mut().push_str(&text.unwrap_or_default());
    });
    // Without this the browser leaves the page for the file.
    listen(window, "dragover", |event: DragEvent| {
        event.prevent_default();
    });
    let to = Rc::clone(held);
    listen(window, "drop", move |event: DragEvent| {
        event.prevent_default();
        take(&to, event.data_transfer().and_then(|data| data.files()));
    });

    for changed in ["resize", "orientationchange"] {
        let held = Rc::clone(held);
        listen(window, changed, move |_: Event| held.insets.set(None));
    }
    let (held, window, page) = (Rc::clone(held), window.clone(), document.clone());
    listen(document, "fullscreenchange", move |_: Event| {
        held.insets.set(None);
        lock(&window, &page, held.orientation.get());
    });
}

/// Read `files` for the game's next frames.
fn take(held: &Rc<Held>, files: Option<FileList>) {
    let files = files.into_iter();
    for file in files.flat_map(|files| (0..files.length()).filter_map(move |i| files.get(i))) {
        let held = Rc::clone(held);
        spawn_local(async move {
            match read(&file).await {
                Ok(file) => held.files.borrow_mut().push(file),
                Err(e) => ember_core::log_warn!("⚠️  {e}"),
            }
        });
    }
}

async fn read(file: &File) -> Result<OpenedFile, String> {
    let name = file.name();
    // One that is too big is not read at all.
    if file.size() > MAX_FILE_BYTES as f64 {
        let limit = MAX_FILE_BYTES / (1024 * 1024);
        return Err(format!("{name}: left out, over {limit} MB"));
    }
    let bytes = call(file, "arrayBuffer", &[]).map_err(|e| why(&e))?;
    let bytes = JsFuture::from(Promise::resolve(&bytes))
        .await
        .map_err(|e| format!("{name}: left out, {}", why(&e)))?;
    as_text(&name, js_sys::Uint8Array::new(&bytes).to_vec())
}

/// Copy with no clipboard to ask: select a text and copy the selection.
fn copy_by_hand(
    document: &Document,
    canvas: &HtmlCanvasElement,
    text: &str,
) -> Result<JsValue, JsValue> {
    let area: HtmlTextAreaElement = document.create_element("textarea")?.unchecked_into();
    area.set_value(text);
    area.style().set_property("position", "fixed")?;
    area.style().set_property("opacity", "0")?;
    body(document)?.append_child(&area)?;
    area.select();
    let done = call(document, "execCommand", &["copy".into()]);
    area.remove();
    focus(canvas);
    if done?.is_truthy() {
        Ok(JsValue::UNDEFINED)
    } else {
        Err("the copy was refused".into())
    }
}

fn download(
    window: &Window,
    document: &Document,
    name: &str,
    text: &str,
) -> Result<JsValue, JsValue> {
    let kind = BlobPropertyBag::new();
    kind.set_type("text/plain");
    let parts = Array::of1(&text.into());
    let blob = Blob::new_with_str_sequence_and_options(&parts, &kind)?;
    let address = Url::create_object_url_with_blob(&blob)?;
    let link: HtmlAnchorElement = document.create_element("a")?.unchecked_into();
    link.set_href(&address);
    link.set_download(name);
    body(document)?.append_child(&link)?;
    link.click();
    link.remove();
    // The browser may still be reading it.
    let forget = Closure::once_into_js(move || {
        let _ = Url::revoke_object_url(&address);
    });
    window
        .set_timeout_with_callback_and_timeout_and_arguments_0(forget.unchecked_ref(), SAVED_FOR)?;
    Ok(JsValue::UNDEFINED)
}

fn picker(
    document: &Document,
    canvas: &HtmlCanvasElement,
    held: &Rc<Held>,
) -> Result<HtmlInputElement, JsValue> {
    let picker: HtmlInputElement = document.create_element("input")?.unchecked_into();
    picker.set_type("file");
    picker.style().set_property("display", "none")?;
    let (from, held, canvas) = (picker.clone(), Rc::clone(held), canvas.clone());
    listen(&picker, "change", move |_: Event| {
        take(&held, from.files());
        // So that the same file can be picked again.
        from.set_value("");
        focus(&canvas);
    });
    body(document)?.append_child(&picker)?;
    Ok(picker)
}

fn body(document: &Document) -> Result<HtmlElement, JsValue> {
    document
        .body()
        .ok_or_else(|| JsValue::from_str("the page has no body"))
}

/// Keep the screen one way up. Browsers do so only in fullscreen, and
/// an iPhone's never does.
fn lock(window: &Window, document: &Document, orientation: Orientation) {
    let kind = match orientation {
        Orientation::Any => return,
        Orientation::Portrait => "portrait",
        Orientation::Landscape => "landscape",
    };
    if document.fullscreen_element().is_none() {
        return;
    }
    let screen = Reflect::get(window, &"screen".into());
    let held = screen
        .and_then(|screen| Reflect::get(&screen, &"orientation".into()))
        .and_then(|orientation| call(&orientation, "lock", &[kind.into()]));
    if let Ok(held) = held {
        // Refused or not, the game goes on.
        spawn_local(async move {
            let _ = JsFuture::from(Promise::resolve(&held)).await;
        });
    }
}

/// Whether the screen is a touch screen, as far as the browser tells.
fn is_touch(window: &Window) -> bool {
    window.navigator().max_touch_points() > 0
        || window
            .match_media("(pointer: coarse)")
            .ok()
            .flatten()
            .is_some_and(|coarse| coarse.matches())
}

/// An element nobody sees, padded by what the screen covers.
fn probe(document: &Document) -> Result<HtmlElement, JsValue> {
    let probe: HtmlElement = document.create_element("div")?.unchecked_into();
    probe.style().set_css_text(
        "position:fixed;top:0;left:0;width:0;height:0;visibility:hidden;pointer-events:none;\
         padding:env(safe-area-inset-top,0px) env(safe-area-inset-right,0px) \
         env(safe-area-inset-bottom,0px) env(safe-area-inset-left,0px)",
    );
    body(document)?.append_child(&probe)?;
    Ok(probe)
}

fn paddings(window: &Window, probe: &HtmlElement) -> Insets {
    let Ok(Some(style)) = window.get_computed_style(probe) else {
        return Insets::ZERO;
    };
    let side = |name: &str| {
        let value = style.get_property_value(name).unwrap_or_default();
        value.trim_end_matches("px").parse().unwrap_or(0.0)
    };
    Insets::new(
        side("padding-top"),
        side("padding-right"),
        side("padding-bottom"),
        side("padding-left"),
    )
    .sanitized()
}
