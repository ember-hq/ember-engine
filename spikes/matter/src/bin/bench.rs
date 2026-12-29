//! cargo run --release --bin bench [heat|sizes|png <dir>]
use matter_spike::{mats, scenes::*};
use std::time::Instant;

struct Times(Vec<f64>);
impl Times {
    fn line(&mut self) -> String {
        self.0.sort_by(f64::total_cmp);
        let n = self.0.len();
        format!("{:5.2} {:5.2} {:5.2}", self.mean(), self.0[n * 95 / 100], self.0[n - 1])
    }
    fn mean(&self) -> f64 {
        self.0.iter().sum::<f64>() / self.0.len() as f64
    }
}

fn run(scene: Scene, w: usize, h: usize, heat: u32, warm: usize, ticks: usize) -> (f64, String) {
    let mut g = build(scene, w, h);
    g.set_heat_every(heat);
    let mut px = vec![0u32; w * h];
    let mut rects = Vec::new();
    for _ in 0..warm {
        g.step();
    }
    g.draw(&mut px, &mut rects);
    let (mut a, mut b, mut c, mut all) = (Times(vec![]), Times(vec![]), Times(vec![]), Times(vec![]));
    let (mut moved, mut visited, mut heated, mut drawn) = (0u64, 0u64, 0u64, 0u64);
    for _ in 0..ticks {
        if scene == Scene::Stirred {
            g.stir(w * h / 50);
        }
        g.stats = Default::default();
        let t = Instant::now();
        g.step_move();
        let t1 = t.elapsed().as_secs_f64() * 1e3;
        g.step_heat();
        g.tick += 1;
        let t2 = t.elapsed().as_secs_f64() * 1e3;
        drawn += g.draw(&mut px, &mut rects) as u64;
        let t3 = t.elapsed().as_secs_f64() * 1e3;
        a.0.push(t1);
        b.0.push(t2 - t1);
        c.0.push(t3 - t2);
        all.0.push(t3);
        moved += g.stats.moved as u64;
        visited += g.stats.visited as u64;
        heated += g.stats.heated as u64;
    }
    std::hint::black_box(&px);
    let n = ticks as u64;
    let text = format!(
        "| {} | {} | {} | {} | {} | {} | {} | {} |",
        a.line(), b.line(), c.line(), all.line(), moved / n, visited / n, heated / n, drawn / n
    );
    (all.mean(), text)
}

/// The run with the lowest mean of three: other programs only add time.
fn best(scene: Scene, w: usize, h: usize, heat: u32) -> String {
    let mut runs: Vec<_> = (0..3).map(|_| run(scene, w, h, heat, 300, 300)).collect();
    runs.sort_by(|a, b| a.0.total_cmp(&b.0));
    runs.swap_remove(0).1
}

fn main() {
    let what = std::env::args().nth(1).unwrap_or("sizes".into());
    let head = "move mean p95 worst | heat | draw | all three | moved | looked at | heated | drawn |";
    match what.as_str() {
        "heat" => {
            println!("| scene | heat one tick in | {head}");
            for (s, name) in SCENES {
                for n in [1, 2, 4, 8] {
                    println!("| {name} | {n} {}", best(s, 640, 360, n));
                }
            }
        }
        "png" => {
            let dir = std::env::args().nth(2).unwrap();
            for (s, name) in SCENES {
                for ticks in [0, 600, 3600] {
                    let mut g = build(s, 640, 360);
                    for _ in 0..ticks {
                        g.step();
                    }
                    let mut px = vec![0u32; 640 * 360];
                    g.wake_all();
                    g.draw(&mut px, &mut vec![]);
                    let mut out = b"P6 640 360 255\n".to_vec();
                    for p in px {
                        let p = if p >> 24 == 0 { 0x6b4a40 } else { p };
                        out.extend([p as u8, (p >> 8) as u8, (p >> 16) as u8]);
                    }
                    std::fs::write(format!("{dir}/{}-{ticks}.ppm", name.replace(' ', "_")), out).unwrap();
                    let c: Vec<_> = (1..mats::COUNT).map(|m| format!("{} {}", mats::MATS[m].name, g.count(m as u8))).collect();
                    println!("{name} {ticks}: {}", c.join(", "));
                }
            }
        }
        "hash" => {
            for (s, name) in SCENES {
                let mut g = build(s, 640, 360);
                g.set_heat_every(4);
                for _ in 0..600 {
                    g.step();
                }
                println!("{name} {:08x}", g.hash());
            }
        }
        _ => {
            println!("| scene | size | {head}");
            for (w, h) in [(640, 360), (780, 360), (1024, 512), (1280, 720)] {
                for (s, name) in SCENES {
                    println!("| {name} | {w}x{h} {}", best(s, w, h, 4));
                }
            }
        }
    }
}
