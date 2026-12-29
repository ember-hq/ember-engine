//! The page: the files it fetches, the canvas's events, and what the
//! rest of the crate calls it by.

use std::collections::VecDeque;

use std::cell::RefCell;
use std::rc::Rc;

use ember_core::CursorIcon;
use ember_input::TouchPhase;
use glam::Vec2;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::convert::FromWasmAbi;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    AddEventListenerOptions, Event, EventTarget, FocusOptions, HtmlCanvasElement, KeyboardEvent,
    MouseEvent, Response, TouchEvent, WheelEvent,
};

use crate::input::{Events, Press, is_ours};

/// The page's window. Without one (a worker) there is no host.
pub fn window() -> Result<web_sys::Window, String> {
    web_sys::window().ok_or_else(|| "there is no page to play in".to_owned())
}

/// What a browser's error says.
pub fn why(error: &JsValue) -> String {
    let told = error
        .dyn_ref::<js_sys::Error>()
        .map(|e| String::from(e.message()));
    told.or_else(|| error.as_string())
        .unwrap_or_else(|| format!("{error:?}"))
}

/// Call the method `name` of `object`, or say that there is none: not
/// every browser has every one, and calling one that is missing would
/// stop the module.
pub fn call(object: &JsValue, name: &str, args: &[JsValue]) -> Result<JsValue, JsValue> {
    let method: js_sys::Function = js_sys::Reflect::get(object, &name.into())?
        .dyn_into()
        .map_err(|_| JsValue::from_str(&format!("this browser has no {name}")))?;
    method.apply(object, &args.iter().collect::<js_sys::Array>())
}

/// Files on their way at the same time. A game may have thousands, and
/// Chromium refuses them, the page's own too, when all are asked for at
/// once.
const AT_ONCE: usize = 64;

/// Fetch `paths`, many at once; each with its bytes or why it did not
/// come.
pub async fn fetch(paths: Vec<String>) -> Vec<(String, Result<Vec<u8>, String>)> {
    let Ok(window) = window() else {
        return Vec::new();
    };
    let mut got = Vec::with_capacity(paths.len());
    let mut asked = VecDeque::with_capacity(AT_ONCE);
    let mut paths = paths.into_iter();
    loop {
        let more = paths.by_ref().take(AT_ONCE - asked.len());
        asked.extend(more.map(|path| (window.fetch_with_str(&path), path)));
        let Some((promise, path)) = asked.pop_front() else {
            return got;
        };
        let bytes = body(promise).await;
        if let Err(e) = &bytes {
            ember_core::log_warn!("fetch {path}: {e}");
        }
        got.push((path, bytes));
    }
}

async fn body(promise: js_sys::Promise) -> Result<Vec<u8>, String> {
    let response = JsFuture::from(promise).await.map_err(|e| why(&e))?;
    let response: Response = response.dyn_into().map_err(|e| why(&e))?;
    if !response.ok() {
        return Err(format!("the server says {}", response.status()));
    }
    let bytes = response.array_buffer().map_err(|e| why(&e))?;
    let bytes = JsFuture::from(bytes).await.map_err(|e| why(&e))?;
    Ok(js_sys::Uint8Array::new(&bytes).to_vec())
}

/// Give the canvas the keyboard, without scrolling to it.
pub fn focus(canvas: &HtmlCanvasElement) {
    let options = FocusOptions::new();
    options.set_prevent_scroll(true);
    let _ = canvas.focus_with_options(&options);
}

/// CSS's name of a pointer's shape.
pub fn cursor(icon: CursorIcon) -> &'static str {
    match icon {
        CursorIcon::Default => "default",
        CursorIcon::Pointer => "pointer",
        CursorIcon::Text => "text",
        CursorIcon::Crosshair => "crosshair",
        CursorIcon::Move => "move",
        CursorIcon::NotAllowed => "not-allowed",
        CursorIcon::ResizeEw => "ew-resize",
        CursorIcon::ResizeNs => "ns-resize",
        CursorIcon::ResizeNesw => "nesw-resize",
        CursorIcon::ResizeNwse => "nwse-resize",
        CursorIcon::Wait => "wait",
        CursorIcon::Help => "help",
    }
}

/// Call `heard` on each `name` event of `target`, for as long as the
/// page is there. The listener may keep the browser from acting on it.
pub fn listen<E>(target: &EventTarget, name: &str, heard: impl FnMut(E) + 'static)
where
    E: FromWasmAbi + 'static,
{
    let options = AddEventListenerOptions::new();
    options.set_passive(false);
    let heard = Closure::<dyn FnMut(E)>::new(heard);
    let added = target.add_event_listener_with_callback_and_add_event_listener_options(
        name,
        heard.as_ref().unchecked_ref(),
        &options,
    );
    if let Err(e) = added {
        ember_core::log_warn!("the page has no {name} event: {}", why(&e));
    }
    heard.forget();
}

/// Where in the canvas a place of the page is.
fn within(canvas: &HtmlCanvasElement, x: i32, y: i32) -> Vec2 {
    let corner = canvas.get_bounding_client_rect();
    Vec2::new(
        x as f32 - corner.left() as f32,
        y as f32 - corner.top() as f32,
    )
}

/// Hear the canvas's keys, mouse, wheel and fingers. The mouse is heard
/// on the whole page once a button went down in the canvas, so a drag
/// that leaves it goes on, and ends.
pub fn hear(window: &web_sys::Window, canvas: &HtmlCanvasElement, events: &Rc<RefCell<Events>>) {
    let on = |events: &Rc<RefCell<Events>>| (canvas.clone(), Rc::clone(events));

    let (at, e) = on(events);
    listen(window, "mousemove", move |m: MouseEvent| {
        let place = within(&at, m.client_x(), m.client_y());
        e.borrow_mut().pointer(place);
    });
    let (at, e) = on(events);
    listen(canvas, "mousedown", move |m: MouseEvent| {
        focus(&at);
        // The middle button would scroll the page.
        if m.button() == 1 {
            m.prevent_default();
        }
        let mut e = e.borrow_mut();
        e.pointer(within(&at, m.client_x(), m.client_y()));
        e.button(m.button(), true);
    });
    let e = Rc::clone(events);
    listen(window, "mouseup", move |m: MouseEvent| {
        e.borrow_mut().button(m.button(), false);
    });
    listen(canvas, "contextmenu", |m: MouseEvent| m.prevent_default());
    let e = Rc::clone(events);
    listen(canvas, "wheel", move |w: WheelEvent| {
        w.prevent_default();
        // `deltaMode` is not read: Firefox then gives pixels, as the
        // others always do.
        e.borrow_mut().wheel(w.delta_x(), w.delta_y());
    });

    let e = Rc::clone(events);
    listen(canvas, "keydown", move |k: KeyboardEvent| {
        let (code, key) = (k.code(), k.key());
        if is_ours(&code) {
            k.prevent_default();
        }
        e.borrow_mut().press(Press {
            code: &code,
            key: &key,
            ctrl: k.ctrl_key(),
            meta: k.meta_key(),
            alt_graph: k.get_modifier_state("AltGraph"),
        });
    });
    let e = Rc::clone(events);
    listen(canvas, "keyup", move |k: KeyboardEvent| {
        e.borrow_mut().release(&k.code());
    });

    for (name, phase) in [
        ("touchstart", TouchPhase::Started),
        ("touchmove", TouchPhase::Moved),
        ("touchend", TouchPhase::Ended),
        ("touchcancel", TouchPhase::Cancelled),
    ] {
        let (at, e) = on(events);
        listen(canvas, name, move |t: TouchEvent| {
            // Or the browser scrolls, and clicks a mouse of its own.
            t.prevent_default();
            if phase == TouchPhase::Started {
                focus(&at);
            }
            let touches = t.changed_touches();
            for touch in (0..touches.length()).filter_map(|i| touches.get(i)) {
                let place = within(&at, touch.client_x(), touch.client_y());
                e.borrow_mut().touch(touch.identifier(), place, phase);
            }
        });
    }
}

/// Tell the page that no game can be drawn in `canvas`.
pub fn failed(canvas: &HtmlCanvasElement, reason: &str) {
    ember_core::log_error!("{reason}");
    let about = web_sys::CustomEventInit::new();
    about.set_detail(&JsValue::from_str(reason));
    about.set_bubbles(true);
    let event: Option<Event> =
        web_sys::CustomEvent::new_with_event_init_dict(crate::FAILED, &about)
            .ok()
            .map(Into::into);
    if let Some(event) = event {
        let _ = canvas.dispatch_event(&event);
    }
}
