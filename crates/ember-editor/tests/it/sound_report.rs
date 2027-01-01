//! The sound of a run, noted and measured (ADR-157): what `play --sound`
//! writes and says.

use ember_audio_cpal::CpalAudio;
use ember_editor::cli::Command;
use ember_editor::listening::{Listening, Out, RATE, report, wav};
use ember_servers::{AudioServer, Mix, PlayOptions, SoundGroup};

#[test]
fn a_sound_is_noted_measured_and_reported() {
    let (audio, tap) = CpalAudio::to_buffer(RATE);
    let mut audio = Listening::new(Out::Mixed(Box::new(audio.metered()))).keeping();
    let cave = SoundGroup::new("cave").volume(0.5);
    audio.set_mix(&Mix::new(vec![cave], vec![]).unwrap());
    // Half as loud as it can be, for 20 ms.
    let flat = vec![[0.5f32; 2]; RATE as usize / 50];
    let clip = audio.load_clip(&wav(&flat)).unwrap();
    let options = PlayOptions::new().group("cave").path("sounds/drip.wav");
    audio.play_with(clip, &options.placement(Some((0.8, -0.5))));
    let mut peaks = vec![0.0f32; 4];
    for frame in 1..=3 {
        tap.render(RATE as usize / 60);
        for (most, now) in peaks.iter_mut().zip(tap.peaks()) {
            *most = most.max(now);
        }
        audio.tick(frame);
    }
    let heard = audio.heard();
    assert_eq!((heard[0].group.as_str(), heard[0].start), ("cave", 1));
    assert_eq!(heard[0].end, Some(2), "20 ms is over in the second frame");
    assert!((heard[0].loudest - 0.4).abs() < 1e-6);
    // music, effects, voice, cave in the file's order.
    let groups: Vec<String> = audio
        .mix()
        .unwrap()
        .groups()
        .iter()
        .map(|g| g.name.clone())
        .collect();
    let cave = groups.iter().position(|g| g == "cave").unwrap();
    assert!(peaks[cave] > 0.1, "{peaks:?}");
    let mut levels = peaks.clone();
    levels.push(peaks[cave]);
    let lines = report(heard, &groups, &[levels], 3).join("\n");
    assert!(
        lines.contains("sounds/drip.wav in cave, volume at most 0.40 (at 0.00 s, left 50%)"),
        "{lines}"
    );
    assert!(
        lines.contains("cave") && !lines.contains("music"),
        "{lines}"
    );
}

#[test]
fn play_writes_what_would_be_heard() {
    let dir = std::env::temp_dir().join(format!("ember-sound-report-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let write = |name: &str, bytes: &[u8]| std::fs::write(dir.join(name), bytes).unwrap();
    write(
        "game.eproject",
        br#"(format: 1, name: "Hum", slug: "ember-test-hum", version: "0.1.0",
             window: (width: 64, height: 64), main_scene: "a.escene")"#,
    );
    write(
        "a.escene",
        br#"(format: 1, uid: "uid://hum", nodes: [
            (name: "Root", class: "Node2D"),
            (name: "Hum", class: "MusicPlayer", parent: ".", properties: {
                "autoplay": Bool(true), "stream": String("hum.wav"),
            }),
        ])"#,
    );
    write("hum.wav", &wav(&vec![[0.25f32; 2]; 4_800]));
    let out = dir.join("out.wav");
    let args: Vec<String> = ["play", dir.to_str().unwrap()]
        .into_iter()
        .chain(["--frames", "30", "--backend", "headless", "--sound"])
        .chain([out.to_str().unwrap()])
        .map(String::from)
        .collect();
    let command = Command::parse(&args).unwrap().unwrap();
    assert_eq!(command.run(ember_core::ClassDB::new()), 0);
    let bytes = std::fs::read(&out).unwrap();
    // Half a second: 24,000 frames of four bytes after the header.
    assert_eq!(bytes.len(), 44 + 96_000);
    let last = i16::from_le_bytes([bytes[bytes.len() - 2], bytes[bytes.len() - 1]]);
    assert!((f32::from(last) / 32767.0 - 0.25).abs() < 0.01, "{last}");
    std::fs::remove_dir_all(&dir).unwrap();
}
