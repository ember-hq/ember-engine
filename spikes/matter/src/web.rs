//! Plain exports for the page. One world at a time.

use crate::scenes::*;
use crate::world::*;

struct Page {
    world: World,
    pixels: Vec<u32>,
    rects: Vec<Rect>,
    scene: Scene,
}
static mut PAGE: Option<Page> = None;

fn page() -> &'static mut Page {
    // One thread, and no call keeps the reference.
    unsafe { (*std::ptr::addr_of_mut!(PAGE)).as_mut().unwrap() }
}

#[unsafe(no_mangle)]
extern "C" fn start(scene: u32, w: u32, h: u32, heat_every: u32) {
    let scene = SCENES[scene as usize].0;
    let mut world = build(scene, w as usize, h as usize);
    world.set_heat_every(heat_every);
    let page = Page { world, pixels: vec![0; (w * h) as usize], rects: Vec::new(), scene };
    unsafe { *std::ptr::addr_of_mut!(PAGE) = Some(page) }
}
/// What the bench does between ticks and does not time.
#[unsafe(no_mangle)]
extern "C" fn before() {
    let p = page();
    if p.scene == Scene::Stirred {
        p.world.stir(p.world.w * p.world.h / 50);
    }
}
#[unsafe(no_mangle)]
extern "C" fn step_move() {
    page().world.step_move();
}
#[unsafe(no_mangle)]
extern "C" fn step_heat() {
    let w = &mut page().world;
    w.step_heat();
    w.tick = w.tick.wrapping_add(1);
}
#[unsafe(no_mangle)]
extern "C" fn step() {
    page().world.step();
}
#[unsafe(no_mangle)]
extern "C" fn draw() -> u32 {
    let p = page();
    p.world.draw(&mut p.pixels, &mut p.rects)
}
#[unsafe(no_mangle)]
extern "C" fn pixels() -> *const u32 {
    page().pixels.as_ptr()
}
#[unsafe(no_mangle)]
extern "C" fn rects() -> *const Rect {
    page().rects.as_ptr()
}
#[unsafe(no_mangle)]
extern "C" fn rect_count() -> u32 {
    page().rects.len() as u32
}
#[unsafe(no_mangle)]
extern "C" fn hash() -> u32 {
    page().world.hash()
}
#[unsafe(no_mangle)]
extern "C" fn visited() -> u32 {
    page().world.stats.visited
}
#[unsafe(no_mangle)]
extern "C" fn set_air(t: f32, sky: f32) {
    page().world.set_ambient(t);
    page().world.sky = sky;
}
#[unsafe(no_mangle)]
extern "C" fn drop_at(x: u32, y: u32, mat: u32) {
    use crate::mats::*;
    let (mass, h) = match mat as u8 {
        SNOW => (150, -3.0),
        WATER => (1000, MELT + 8.0),
        EMBER => (1000, 650.0),
        _ => (100, -3.0),
    };
    let w = &mut page().world;
    if (x as usize) < w.w && (y as usize) < w.h && open(w.cells[y as usize * w.w + x as usize].mat) {
        w.put(x as usize, y as usize, Cell { mat: mat as u8, life: 0, mass, h });
    }
}
/// Every pixel must be drawn and sent again.
#[unsafe(no_mangle)]
extern "C" fn stir_all() {
    page().world.wake_all();
}
