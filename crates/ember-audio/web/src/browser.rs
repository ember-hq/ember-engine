//! [`Browser`]: the page this module runs in, and its WebAudio, through
//! web-sys.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use ember_servers::{AudioClipId, SoundId};
use js_sys::{Promise, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    AudioBuffer, AudioBufferSourceNode, AudioContext, AudioContextState, AudioParam,
    AudioScheduledSourceNode, ChannelCountMode, Document, GainNode,
};

use crate::page::{Decoding, Page, Volume};
use crate::ramp::Ramp;
use crate::server::WebAudio;

/// The gestures after which a browser lets a page play. Listened to for
/// as long as the page lives: a phone may hold the sound again (a call,
/// another app), and the next gesture then brings it back.
const GESTURES: [&str; 5] = [
    "pointerdown",
    "pointerup",
    "mousedown",
    "touchend",
    "keydown",
];

/// A clip in the browser's hands.
enum Slot {
    Waiting,
    Ready(AudioBuffer),
    Failed(String),
}

type Slots = Rc<RefCell<HashMap<AudioClipId, Slot>>>;

/// The page's sound: one `AudioContext`, and a gain node for the master
/// volume before its output.
pub struct Browser {
    context: AudioContext,
    master: GainNode,
    clips: Slots,
    sounds: HashMap<SoundId, (AudioBufferSourceNode, GainNode)>,
    /// The left and right gains of the sounds that have a place.
    sides: HashMap<SoundId, (GainNode, GainNode)>,
    document: Option<Document>,
    on_gesture: Closure<dyn FnMut()>,
}

impl WebAudio<Browser> {
    /// Sound in this page. Where it has none, the server is silent: it
    /// never fails, and says so once in the log.
    pub fn new() -> Self {
        let page = Browser::open().map_err(|why| {
            let why = reason(&why);
            ember_core::log_warn!("audio: no sound in this page: {why} (the game runs on)");
        });
        Self::over(page.ok())
    }
}

impl Default for WebAudio<Browser> {
    fn default() -> Self {
        Self::new()
    }
}

impl Browser {
    /// Make the page's audio context, and start it at the player's first
    /// gesture where the browser waits for one.
    pub fn open() -> Result<Self, JsValue> {
        let context = AudioContext::new()?;
        let master = context.create_gain()?;
        master.connect_with_audio_node(&context.destination())?;
        let on_gesture = resume_on_call(context.clone());
        let document = web_sys::window().and_then(|w| w.document());
        if let Some(document) = &document {
            for gesture in GESTURES {
                // On the way down (`true`), so a listener that stops the
                // event at the canvas does not hide it.
                document.add_event_listener_with_callback_and_bool(
                    gesture,
                    on_gesture.as_ref().unchecked_ref(),
                    true,
                )?;
            }
        }
        Ok(Self {
            context,
            master,
            clips: Slots::default(),
            sounds: HashMap::new(),
            sides: HashMap::new(),
            document,
            on_gesture,
        })
    }

    fn connect(
        &self,
        clip: AudioClipId,
        volume: f32,
        pitch: f32,
        looped: bool,
    ) -> Result<(AudioBufferSourceNode, GainNode), JsValue> {
        let clips = self.clips.borrow();
        let Some(Slot::Ready(buffer)) = clips.get(&clip) else {
            return Err("the clip is not decoded".into());
        };
        let (source, gain) = (
            self.context.create_buffer_source()?,
            self.context.create_gain()?,
        );
        source.set_buffer(Some(buffer));
        source.set_loop(looped);
        source.playback_rate().set_value(pitch);
        // An event, not `set_value`: a ramp starts from the last event.
        gain.gain()
            .set_value_at_time(volume, self.context.current_time())?;
        source.connect_with_audio_node(&gain)?;
        gain.connect_with_audio_node(&self.master)?;
        source.start()?;
        Ok((source, gain))
    }

    /// Put a gain for each side between `gain` and the master.
    fn split(&self, gain: &GainNode) -> Result<(GainNode, GainNode), JsValue> {
        // Two channels whatever the clip has, so a mono one is on both.
        gain.set_channel_count(2);
        gain.set_channel_count_mode(ChannelCountMode::Explicit);
        let split = self
            .context
            .create_channel_splitter_with_number_of_outputs(2)?;
        let merge = self
            .context
            .create_channel_merger_with_number_of_inputs(2)?;
        let (left, right) = (self.context.create_gain()?, self.context.create_gain()?);
        gain.disconnect()?;
        gain.connect_with_audio_node(&split)?;
        for (i, side) in [&left, &right].into_iter().enumerate() {
            split.connect_with_audio_node_and_output(side, i as u32)?;
            side.connect_with_audio_node_and_output_and_input(&merge, 0, i as u32)?;
        }
        merge.connect_with_audio_node(&self.master)?;
        Ok((left, right))
    }

    fn param(&self, volume: Volume) -> Option<AudioParam> {
        match volume {
            Volume::Master => Some(self.master.gain()),
            Volume::Of(sound) => self.sounds.get(&sound).map(|(_, gain)| gain.gain()),
        }
    }
}

impl Page for Browser {
    fn now(&self) -> f64 {
        self.context.current_time()
    }

    fn running(&self) -> bool {
        self.context.state() == AudioContextState::Running
    }

    fn decode(&mut self, clip: AudioClipId, bytes: &[u8]) {
        // A copy of the clip's own: the browser takes the buffer away.
        let bytes = Uint8Array::new_from_slice(bytes).buffer();
        let slot = match self.context.decode_audio_data(&bytes) {
            Ok(promise) => {
                spawn_local(decoded(promise, clip, self.clips.clone()));
                Slot::Waiting
            }
            Err(why) => Slot::Failed(reason(&why)),
        };
        self.clips.borrow_mut().insert(clip, slot);
    }

    fn decoding(&self, clip: AudioClipId) -> Decoding {
        match self.clips.borrow().get(&clip) {
            Some(Slot::Waiting) => Decoding::Waiting,
            Some(Slot::Ready(buffer)) => Decoding::Ready {
                seconds: buffer.duration(),
            },
            Some(Slot::Failed(why)) => Decoding::Failed(why.clone()),
            None => Decoding::Failed("no such clip".into()),
        }
    }

    fn forget(&mut self, clip: AudioClipId) {
        self.clips.borrow_mut().remove(&clip);
    }

    fn start(
        &mut self,
        sound: SoundId,
        clip: AudioClipId,
        volume: f32,
        pitch: f32,
        looped: bool,
    ) -> Result<(), String> {
        let nodes = self
            .connect(clip, volume, pitch, looped)
            .map_err(|why| reason(&why))?;
        self.sounds.insert(sound, nodes);
        Ok(())
    }

    // Below, what the browser answers is dropped: it refuses only a
    // number that is no number or a time below 0, which the server does
    // not send, and a sound it does not have is over.

    fn set(&mut self, volume: Volume, to: f32) {
        if let Some(param) = self.param(volume) {
            let now = self.context.current_time();
            let _ = param.cancel_scheduled_values(now);
            let _ = param.set_value_at_time(to, now);
        }
    }

    fn ramp(&mut self, volume: Volume, ramp: Ramp) {
        if let Some(param) = self.param(volume) {
            // A ramp under way at `start` loses its end here: the first
            // line is the part of it that is left.
            let _ = param.cancel_scheduled_values(ramp.start);
            let _ = param.linear_ramp_to_value_at_time(ramp.from, ramp.start);
            let _ = param.linear_ramp_to_value_at_time(ramp.to, ramp.end);
        }
    }

    fn stop_at(&mut self, sound: SoundId, time: f64) {
        if let Some((source, _)) = self.sounds.get(&sound) {
            let _ = AudioScheduledSourceNode::stop_with_when(source, time);
        }
    }

    fn place(&mut self, sound: SoundId, left: f32, right: f32, smooth: bool) {
        let Some((_, gain)) = self.sounds.get(&sound) else {
            return;
        };
        if !self.sides.contains_key(&sound) {
            // In the middle and never placed elsewhere: nothing to add.
            if left >= 1.0 && right >= 1.0 {
                return;
            }
            let Ok(nodes) = self.split(gain) else { return };
            self.sides.insert(sound, nodes);
        }
        let now = self.context.current_time();
        if let Some((l, r)) = self.sides.get(&sound) {
            for (node, to) in [(l, left), (r, right)] {
                let param = node.gain();
                let _ = param.cancel_scheduled_values(now);
                let _ = if smooth {
                    param.set_target_at_time(to, now, 0.01)
                } else {
                    param.set_value_at_time(to, now)
                };
            }
        }
    }

    fn release(&mut self, sound: SoundId) {
        if let Some((left, right)) = self.sides.remove(&sound) {
            let _ = left.disconnect();
            let _ = right.disconnect();
        }
        if let Some((source, gain)) = self.sounds.remove(&sound) {
            let _ = AudioScheduledSourceNode::stop(&source);
            let _ = source.disconnect();
            let _ = gain.disconnect();
        }
    }

    fn warn(&mut self, line: &str) {
        ember_core::log::warn(line);
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        if let Some(document) = &self.document {
            for gesture in GESTURES {
                let _ = document.remove_event_listener_with_callback_and_bool(
                    gesture,
                    self.on_gesture.as_ref().unchecked_ref(),
                    true,
                );
            }
        }
        if let Ok(closing) = self.context.close() {
            spawn_local(async { drop(JsFuture::from(closing).await) });
        }
    }
}

/// Start `context` when called, if it is not running. A refusal is told
/// once.
fn resume_on_call(context: AudioContext) -> Closure<dyn FnMut()> {
    let told = Rc::new(Cell::new(false));
    Closure::new(move || {
        if context.state() == AudioContextState::Running {
            return;
        }
        let Ok(resuming) = context.resume() else {
            return;
        };
        let told = told.clone();
        spawn_local(async move {
            if let Err(why) = JsFuture::from(resuming).await
                && !told.replace(true)
            {
                let why = reason(&why);
                ember_core::log_warn!(
                    "audio: the browser would not start the sound: {why} (the next click or key tries again)"
                );
            }
        });
    })
}

/// Wait for `clip` and put it in its slot, if it was not destroyed
/// meanwhile.
async fn decoded(promise: Promise, clip: AudioClipId, slots: Slots) {
    let slot = match JsFuture::from(promise).await {
        Ok(buffer) => Slot::Ready(buffer.unchecked_into()),
        Err(why) => Slot::Failed(reason(&why)),
    };
    if let Some(waiting) = slots.borrow_mut().get_mut(&clip) {
        *waiting = slot;
    }
}

/// What the browser said, in words.
fn reason(why: &JsValue) -> String {
    match why.dyn_ref::<js_sys::Error>() {
        Some(error) => error.message().into(),
        None => why.as_string().unwrap_or_else(|| format!("{why:?}")),
    }
}
