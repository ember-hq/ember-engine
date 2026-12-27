//! The pixel font check's game (`crates/ember-player/fontcheck`, v0.5
//! E1) loads headless: its pixel font, its NinePatch boxes and its
//! skinned HUD all draw from their pictures, and no text goes to the
//! backend's own fonts.

use ember::MainLoop;
use ember::ProjectRun;
use ember::core::math::Rect;
use ember::input::{Input, InputSink};
use ember::scene::SceneLoop;
use ember::servers::{MockAudio, MockRenderer, RecordedCall};

const GAME: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fontcheck");

fn game() -> SceneLoop<MockRenderer, MockAudio> {
    let (p, assets) = ProjectRun::new(GAME)
        .load()
        .expect("the pixel font check game loads");
    let mut game = p.playing(MockRenderer::new(), MockAudio::new(), assets);
    assert!(game.init());
    game.resize(960.0, 540.0);
    for _ in 0..2 {
        game.set_input(Input::default());
        game.process(1.0 / 60.0);
        game.draw();
    }
    game
}

#[test]
fn every_text_and_box_draws_from_its_picture() {
    let mut game = game();
    game.rendering_mut().take_calls();
    game.draw();
    let calls = game.rendering().calls();
    assert!(
        !calls.iter().any(|c| matches!(
            c,
            RecordedCall::DrawText { .. } | RecordedCall::DrawTextWithFont { .. }
        )),
        "all text is in the pixel font"
    );
    let sprites: Vec<Rect> = calls
        .iter()
        .filter_map(|c| match c {
            RecordedCall::DrawSprite { dst, .. } => Some(*dst),
            _ => None,
        })
        .collect();
    // Glyphs of the title alone are more than a hundred units of sprites;
    // three NinePatch boxes, a panel and a button add their pieces.
    assert!(sprites.len() > 100, "{}", sprites.len());
    assert!(
        sprites
            .iter()
            .all(|r| r.x.fract() == 0.0 && r.y.fract() == 0.0),
        "every piece on whole units"
    );
    assert_eq!(game.tree.take_script_errors(), Vec::<String>::new());
}
