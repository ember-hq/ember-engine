//! Pixel fonts and skins in the UI (v0.5 E1): a theme or a control's
//! font may be a bitmap `.fnt` font; a skin draws a control from a
//! picture cut in nine instead of the theme's colours. Without either a
//! control draws as it always did.

use ember_core::Color;
use ember_core::math::Rect;
use ember_scene::{DrawContext, Node, NodeName, SliceMargins};
use ember_servers::bitmap_font::{self, BitmapFont, BitmapFontData};
use ember_servers::{FontId, MockRenderer, RecordedCall, RenderingServer, TextureId};
use ember_ui::UiSkin;
use ember_ui::prelude::*;
use glam::Vec2;
use std::sync::Arc;

const SCREEN: Rect = Rect::new(0.0, 0.0, 800.0, 600.0);
const FNT: &str = include_str!("../../../../assets/test_fixtures/ember_pixel.fnt");

fn atlas() -> TextureId {
    TextureId::new(900)
}

fn pixel_font() -> FontId {
    let data = BitmapFontData::parse(FNT).unwrap();
    bitmap_font::register(BitmapFont::new(data, vec![atlas()]))
}

fn draw(node: &dyn Node) -> Vec<RecordedCall> {
    let mut r = MockRenderer::new();
    r.begin_frame(SCREEN);
    node.draw(&mut DrawContext::new(&mut r));
    r.end_frame();
    r.take_calls()
}

fn placed<C: Control>(mut c: C, rect: Rect, theme: Theme) -> C {
    c.set_rect(rect);
    c.base_mut().theme = Arc::new(theme);
    c
}

fn sprites(calls: &[RecordedCall]) -> Vec<(TextureId, Rect, Option<Rect>)> {
    calls
        .iter()
        .filter_map(|c| match c {
            RecordedCall::DrawSprite {
                texture, dst, src, ..
            } => Some((*texture, *dst, *src)),
            _ => None,
        })
        .collect()
}

fn fills(calls: &[RecordedCall]) -> usize {
    calls
        .iter()
        .filter(|c| {
            matches!(
                c,
                RecordedCall::DrawRect { .. } | RecordedCall::DrawRectRounded { .. }
            )
        })
        .count()
}

// --- Pixel fonts ----------------------------------------------------

#[test]
fn a_theme_body_font_that_is_a_pixel_font_measures_and_draws_from_its_atlas() {
    let font = pixel_font();
    let mut theme = Theme::dark();
    theme.font_body = Some(font);
    theme.font_size = 18.0; // twice the font's 9 px
    let r = MockRenderer::new();
    let m = Measure::new(&r, &theme);
    // "Hi" is H (6) + i (2) atlas pixels; the full line's ink is 9 rows
    // (caps from row 0, descenders to row 8): at scale 2.
    assert_eq!(
        Label::new("Hi").measure(SCREEN.size(), &m),
        Vec2::new(16.0, 18.0)
    );
    let label = placed(
        Label::new("Hi").with_align(Alignment::Center),
        Rect::new(0.0, 0.0, 100.0, 40.0),
        theme,
    );
    let calls = draw(&label);
    assert!(
        !calls.iter().any(|c| matches!(
            c,
            RecordedCall::DrawText { .. } | RecordedCall::DrawTextWithFont { .. }
        )),
        "{calls:?}"
    );
    let glyphs = sprites(&calls);
    assert_eq!(glyphs.len(), 2);
    // Centred: (100 - 16) / 2 = 42; the line's 18 units in 40: top at 11.
    assert_eq!(glyphs[0].0, atlas());
    assert_eq!(glyphs[0].1, Rect::new(42.0, 11.0, 10.0, 14.0));
}

#[test]
fn a_controls_own_font_wins_over_the_theme() {
    let font = pixel_font();
    let mut label = Label::new("Hi").with_size(9.0);
    label.font_file.set(Some(font));
    let label = placed(label, Rect::new(0.0, 0.0, 100.0, 20.0), Theme::dark());
    assert_eq!(sprites(&draw(&label)).len(), 2);
    let mut button = Button::new("Hi");
    button.font_file.set(Some(font));
    let button = placed(button, Rect::new(0.0, 0.0, 100.0, 30.0), Theme::dark());
    let calls = draw(&button);
    assert_eq!(sprites(&calls).len(), 2, "{calls:?}");
    assert!(fills(&calls) > 0, "no skin: the theme's fill");
}

#[test]
fn the_text_helpers_draw_pixel_fonts_too() {
    let font = pixel_font();
    let mut r = MockRenderer::new();
    let style = ember_ui::text::TextStyle::new(9.0, Color::WHITE)
        .font(font)
        .centered();
    assert_eq!(ember_ui::text::measure(&r, "Hi", &style).width, 8.0);
    ember_ui::text::draw(&mut r, "Hi", Vec2::new(50.0, 20.0), &style);
    let glyphs = sprites(r.calls());
    assert_eq!(glyphs.len(), 2);
    assert_eq!(glyphs[0].1.x, 46.0);
}

// --- Skins ----------------------------------------------------------

/// A 48 × 16 picture: normal, hover and pressed, 16 × 16 each, 4 px
/// corners; a focus frame under them.
fn skin() -> UiSkin {
    UiSkin::new(
        TextureId::new(42),
        Rect::new(0.0, 0.0, 16.0, 16.0),
        SliceMargins::all(4.0),
    )
    .with_states(
        Some(Rect::new(16.0, 0.0, 16.0, 16.0)),
        Some(Rect::new(32.0, 0.0, 16.0, 16.0)),
        None,
    )
}

#[test]
fn a_skinned_button_draws_its_picture_instead_of_the_fill() {
    let mut theme = Theme::dark();
    theme.button_skin = Some(skin());
    let rect = Rect::new(10.0, 10.0, 120.0, 32.0);
    let button = placed(Button::new("Play"), rect, theme.clone());
    let calls = draw(&button);
    assert_eq!(fills(&calls), 0, "no flat fill: {calls:?}");
    let pieces = sprites(&calls);
    assert_eq!(pieces.len(), 9);
    assert!(pieces.iter().all(|p| p.0 == TextureId::new(42)));
    assert_eq!(
        pieces[0].1,
        Rect::new(10.0, 10.0, 4.0, 4.0),
        "a corner as drawn"
    );
    assert_eq!(pieces[0].2, Some(Rect::new(0.0, 0.0, 4.0, 4.0)));
    assert!(
        calls
            .iter()
            .any(|c| matches!(c, RecordedCall::DrawText { text, .. } if text == "Play")),
        "the text on top"
    );
    // Under the pointer: the hover region.
    let mut hovered = placed(Button::new("Play"), rect, theme.clone());
    hovered.on_mouse_enter();
    let pieces = sprites(&draw(&hovered));
    assert_eq!(pieces[0].2, Some(Rect::new(16.0, 0.0, 4.0, 4.0)));
    // Disabled has no region: the normal one.
    let off = placed(Button::new("Play").disabled(), rect, theme.clone());
    assert_eq!(
        sprites(&draw(&off))[0].2,
        Some(Rect::new(0.0, 0.0, 4.0, 4.0))
    );
    // A flat button (a list row) keeps the theme's look.
    let flat = placed(Button::new("Row").flat(), rect, theme);
    assert!(sprites(&draw(&flat)).is_empty());
}

#[test]
fn without_a_skin_or_font_a_button_draws_as_before() {
    let rect = Rect::new(10.0, 10.0, 120.0, 32.0);
    let plain = draw(&placed(Button::new("Play"), rect, Theme::dark()));
    assert!(sprites(&plain).is_empty());
    assert!(fills(&plain) > 0);
    // The same calls with the new fields left alone.
    let mut theme = Theme::dark();
    theme.font_body = None;
    theme.button_skin = None;
    assert_eq!(draw(&placed(Button::new("Play"), rect, theme)), plain);
}

#[test]
fn a_skinned_panel_and_text_input_draw_their_pictures() {
    let mut theme = Theme::dark();
    theme.panel_skin = Some(skin());
    theme.field_skin = Some(skin().with_focus(Rect::new(0.0, 16.0, 16.0, 16.0)));
    let rect = Rect::new(0.0, 0.0, 200.0, 100.0);
    let panel = placed(Panel::new(), rect, theme.clone());
    let calls = draw(&panel);
    assert_eq!((sprites(&calls).len(), fills(&calls)), (9, 0));
    // A panel with its own colour (a scrim) keeps it.
    let scrim = placed(
        Panel::new().with_background(Color::BLACK),
        rect,
        theme.clone(),
    );
    assert!(sprites(&draw(&scrim)).is_empty());
    let input = placed(TextInput::new(), Rect::new(0.0, 0.0, 200.0, 30.0), theme);
    let calls = draw(&input);
    assert_eq!(sprites(&calls).len(), 9, "{calls:?}");
}

#[test]
fn a_controls_skin_properties_are_scene_data() {
    use ember_core::Variant;
    let mut b = Button::new("Play");
    assert!(b.set_property("skin", &Variant::String("ui/button.png".into())));
    assert!(b.set_property("skin_margins", &Variant::String("4, 4, 4, 6".into())));
    assert!(b.set_property("skin_hover", &Variant::String("16, 0, 16, 16".into())));
    assert!(b.set_property("font", &Variant::String("fonts/pixel.fnt".into())));
    assert_eq!(b.skin.margins, SliceMargins::new(4.0, 4.0, 4.0, 6.0));
    assert_eq!(b.font_file.path, "fonts/pixel.fnt");
    assert_eq!(
        b.get_property("skin_hover"),
        Some(Variant::String("16, 0, 16, 16".into()))
    );
    for key in ["font", "skin", "skin_margins", "skin_focus"] {
        assert!(b.property_list().contains(&key), "{key}");
        assert!(!b.property_doc(key).is_empty(), "{key}");
    }
    let mut p = Panel::new();
    assert!(p.set_property("skin", &Variant::String("ui/panel.png".into())));
    assert!(p.property_list().contains(&"skin_normal"));
    let mut l = Label::new("Hi");
    assert!(l.set_property("font", &Variant::String("fonts/pixel.fnt".into())));
    assert_eq!(
        l.get_property("font"),
        Some(Variant::String("fonts/pixel.fnt".into()))
    );
}
