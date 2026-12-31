//! Spine's timelines: keys with their curves, read as raw numbers and
//! turned into the engine's.

use ember_core::Variant;
use ember_scene::animation::{KeyEase, ValueKey};
use serde_json::Value;

pub(super) fn number(value: &Value, key: &str, or: f32) -> f32 {
    value
        .get(key)
        .and_then(Value::as_f64)
        .map_or(or, |v| v as f32)
}

pub(super) fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// The time of a key.
pub(super) fn time(key: &Value) -> f32 {
    number(key, "time", 0.0)
}

/// How a stretch leaves `key`, for a channel that goes from `from` to `to`.
/// `channel` is which of the key's curves is that channel's (version 4).
pub(super) fn ease(
    key: &Value,
    next_time: f32,
    channel: usize,
    (from, to): (f32, f32),
    version: u32,
) -> KeyEase {
    let Some(curve) = key.get("curve") else {
        return KeyEase::Linear;
    };
    if curve.as_str() == Some("stepped") {
        return KeyEase::Hold;
    }
    let at = |list: &[Value], i: usize| list.get(i).and_then(Value::as_f64).map(|v| v as f32);
    match curve {
        // Version 4: the two handles in time and value, a set a channel.
        Value::Array(all) if version >= 4 => {
            let start = channel * 4;
            let (t0, t1) = (time(key), next_time);
            let (span, rise) = (t1 - t0, to - from);
            if span <= 0.0 || rise.abs() < 1e-6 {
                return KeyEase::Linear;
            }
            let handle =
                |i: usize| Some(((at(all, i)? - t0) / span, (at(all, i + 1)? - from) / rise));
            match (handle(start), handle(start + 2)) {
                (Some((x1, y1)), Some((x2, y2))) => KeyEase::Curve(x1, y1, x2, y2),
                _ => KeyEase::Linear,
            }
        }
        // Version 3.7: the handles of a curve from (0,0) to (1,1).
        Value::Array(all) => match (at(all, 0), at(all, 1), at(all, 2), at(all, 3)) {
            (Some(a), Some(b), Some(c), Some(d)) => KeyEase::Curve(a, b, c, d),
            _ => KeyEase::Linear,
        },
        // Version 3.8: the same, in four fields.
        Value::Number(first) => KeyEase::Curve(
            first.as_f64().unwrap_or(0.0) as f32,
            number(key, "c2", 0.0),
            number(key, "c3", 1.0),
            number(key, "c4", 1.0),
        ),
        _ => KeyEase::Linear,
    }
}

/// The keys of a timeline whose channels are `fields` (with what they are
/// when a key leaves them out), made into values by `value`. The curve of
/// the channel that moves most eases the whole.
pub(super) fn keys(
    timeline: &[Value],
    fields: &[(&str, f32)],
    version: u32,
    value: impl Fn(&[f32]) -> Variant,
) -> Vec<ValueKey> {
    let read = |k: &Value| -> Vec<f32> {
        fields
            .iter()
            .map(|&(field, or)| number(k, field, or))
            .collect()
    };
    timeline
        .iter()
        .enumerate()
        .map(|(i, key)| {
            let now = read(key);
            let ease = timeline.get(i + 1).map_or(KeyEase::Linear, |next| {
                let then = read(next);
                let channel = (0..now.len())
                    .max_by(|&a, &b| {
                        (then[a] - now[a])
                            .abs()
                            .total_cmp(&(then[b] - now[b]).abs())
                    })
                    .unwrap_or(0);
                ease(
                    key,
                    time(next),
                    channel,
                    (now[channel], then[channel]),
                    version,
                )
            });
            ValueKey {
                at: time(key),
                value: value(&now),
                ease,
            }
        })
        .collect()
}

/// A timeline's value at `at`, straight between its keys: for joining two
/// timelines of one axis each.
pub(super) fn sample(timeline: &[Value], field: &str, or: f32, at: f32) -> f32 {
    let next = timeline.partition_point(|k| time(k) <= at);
    if next == 0 {
        return timeline.first().map_or(or, |k| number(k, field, or));
    }
    let a = &timeline[next - 1];
    let Some(b) = timeline.get(next) else {
        return number(a, field, or);
    };
    let t = (at - time(a)) / (time(b) - time(a)).max(1e-6);
    let (x, y) = (number(a, field, or), number(b, field, or));
    x + (y - x) * t
}
