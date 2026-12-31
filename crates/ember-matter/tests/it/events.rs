//! What a world tells to who listens.

use ember_matter::{Event, Happening, Happening::*, World, mats::*, stuff};

const SECOND: u32 = 60;

fn world(air: f32) -> World {
    let mut g = World::new(192, 128, 7, air);
    g.set_heat_every(4);
    g.listen(true);
    g
}

fn put(g: &mut World, x: i32, y: i32, w: i32, h: i32, name: &str) {
    g.fill_rect(x, y, w, h, stuff(name).unwrap());
}

fn run(g: &mut World, ticks: u32) -> Vec<(u32, Event)> {
    let (mut all, mut new) = (Vec::new(), Vec::new());
    for _ in 0..ticks {
        g.step();
        g.events(&mut new);
        all.extend(new.iter().map(|e| (g.tick, *e)));
    }
    all
}

fn sum(events: &[(u32, Event)], kind: Happening) -> u32 {
    let of = events.iter().filter(|e| e.1.kind == kind);
    of.map(|e| e.1.amount).sum()
}

#[test]
fn a_fire_catches_and_burns_through() {
    let mut g = world(-8.0);
    g.set_fire_speed(6.0);
    put(&mut g, 1, 100, 190, 27, "stone");
    put(&mut g, 80, 97, 24, 3, "ember");
    put(&mut g, 80, 92, 24, 5, "dry wood");
    let all = run(&mut g, 120 * SECOND);
    let caught = sum(&all, Caught);
    assert!((100..400).contains(&caught), "{caught} of 120 pixels");
    let through = sum(&all, Collapsed);
    assert!((12..=24).contains(&through), "{through} of 24 columns");
    for (_, e) in all
        .iter()
        .filter(|e| matches!(e.1.kind, Caught | Collapsed))
    {
        assert!((78.0..106.0).contains(&e.at[0]), "{e:?}");
        assert!((85.0..101.0).contains(&e.at[1]), "{e:?}");
    }
}

#[test]
fn water_splashes_and_puts_embers_out() {
    let mut g = world(8.0);
    put(&mut g, 1, 100, 190, 27, "stone");
    put(&mut g, 60, 98, 12, 2, "ember");
    let stone = run(&mut g, SECOND);
    assert_eq!(sum(&stone, Splashed), 0);
    put(&mut g, 60, 60, 12, 6, "water");
    let all = run(&mut g, 5 * SECOND);
    assert!(sum(&all, Splashed) > 10, "{all:?}");
    assert!(sum(&all, Hissed) > 5, "{all:?}");
    // It fell 32 pixels first.
    assert!(all.iter().find(|e| e.1.kind == Splashed).unwrap().0 > SECOND + 30);
}

#[test]
fn water_that_only_runs_does_not_splash() {
    let mut g = world(8.0);
    put(&mut g, 1, 100, 190, 27, "stone");
    put(&mut g, 60, 90, 12, 10, "water");
    // The last of the heap drops a few pixels at most.
    run(&mut g, 2 * SECOND);
    assert_eq!(sum(&run(&mut g, 10 * SECOND), Splashed), 0);
}

#[test]
fn soil_that_slides_into_water_splashes() {
    let mut g = world(8.0);
    put(&mut g, 1, 100, 190, 27, "stone");
    put(&mut g, 40, 90, 2, 10, "stone");
    put(&mut g, 90, 90, 2, 10, "stone");
    put(&mut g, 42, 92, 48, 8, "water");
    run(&mut g, 3 * SECOND);
    g.pour_circle(66.0, 70.0, 5.0, stuff("soil").unwrap());
    assert!(sum(&run(&mut g, 5 * SECOND), Splashed) > 3);
}

#[test]
fn snow_melts_and_a_puddle_freezes_over() {
    let mut g = world(12.0);
    put(&mut g, 1, 100, 190, 27, "stone");
    put(&mut g, 60, 98, 12, 2, "snow");
    g.set_water_speed(16.0);
    let melted = sum(&run(&mut g, 240 * SECOND), Melted);
    assert_eq!(melted, 24);

    let mut g = world(-18.0);
    g.set_water_speed(16.0);
    put(&mut g, 1, 100, 190, 27, "stone");
    put(&mut g, 58, 96, 2, 4, "stone");
    put(&mut g, 72, 96, 2, 4, "stone");
    put(&mut g, 60, 98, 12, 2, "water");
    let all = run(&mut g, 240 * SECOND);
    assert_eq!(sum(&all, Froze) as usize, g.count(ICE));
    assert!(g.count(ICE) >= 12, "{}", g.count(ICE));
}

#[test]
fn a_dug_bank_tells_when_it_slumps() {
    let mut g = world(8.0);
    put(&mut g, 1, 60, 190, 67, "soil");
    assert_eq!(sum(&run(&mut g, 5 * SECOND), Slumped), 0, "nobody dug");
    for y in 0..5 {
        g.dig_circle(100.0, 62.0 + y as f32 * 6.0, 6.0, false);
    }
    let all = run(&mut g, 30 * SECOND);
    assert!(sum(&all, Slumped) > 40, "{all:?}");
}

/// A block tells a kind four times a second at most, whatever happens there.
#[test]
fn messages_are_batched() {
    let mut g = world(8.0);
    put(&mut g, 1, 60, 190, 67, "soil");
    g.dig_circle(96.0, 80.0, 14.0, false);
    g.dig_circle(96.0, 66.0, 10.0, false);
    let all = run(&mut g, 60 * SECOND);
    assert!(all.len() > 4);
    let block = |e: &Event| (e.at[0] as u32 / 64, e.at[1] as u32 / 64);
    for (i, (tick, e)) in all.iter().enumerate() {
        for (later, other) in &all[i + 1..] {
            if other.kind == e.kind && block(other) == block(e) {
                assert!(later - tick >= 15, "{e:?} at {tick}, {other:?} at {later}");
            }
        }
    }
}

#[test]
fn listening_changes_nothing_in_the_world() {
    let play = |heard: bool| {
        let mut g = world(4.0);
        g.listen(heard);
        put(&mut g, 1, 80, 190, 47, "soil");
        put(&mut g, 20, 77, 24, 3, "ember");
        put(&mut g, 20, 72, 24, 5, "dry wood");
        put(&mut g, 30, 40, 8, 6, "water");
        put(&mut g, 60, 70, 40, 10, "snow");
        g.dig_circle(130.0, 84.0, 9.0, false);
        let told = run(&mut g, 30 * SECOND).len();
        (g.hash(), told)
    };
    let (heard, unheard) = (play(true), play(false));
    assert_eq!(heard.0, unheard.0);
    assert!(heard.1 > 5);
    assert_eq!(unheard.1, 0);
}
