// node web/node.mjs hash | bench [plain|simd]
import { readFileSync } from "node:fs";
const names = ["settled yard", "yard with a fire", "blizzard", "thaw", "everything stirred"];
const load = async (n) =>
  (await WebAssembly.instantiate(readFileSync(new URL(`../target/web/${n}.wasm`, import.meta.url)))).instance.exports;
const [what = "hash", build = "simd"] = process.argv.slice(2);
if (what === "hash") {
  for (const kind of ["plain", "simd"]) {
    const e = await load(kind);
    names.forEach((n, s) => {
      e.start(s, 640, 360, 4);
      for (let i = 0; i < 600; i++) e.step();
      console.log(kind, n, (e.hash() >>> 0).toString(16).padStart(8, "0"));
    });
  }
} else {
  const e = await load(build);
  const cell = (a) => {
    a.sort((x, y) => x - y);
    return [a.reduce((x, y) => x + y) / a.length, a[Math.floor(a.length * 0.95)], a.at(-1)].map((v) => v.toFixed(2)).join(" ");
  };
  console.log(`${build} build, node ${process.version}`);
  console.log("| scene | size | move mean p95 worst | heat | draw | all three |");
  for (const [w, h] of [[640, 360], [780, 360], [1024, 512], [1280, 720]])
    names.forEach((n, s) => {
      let best;
      for (let run = 0; run < 3; run++) {
        const t = [[], [], [], []];
        e.start(s, w, h, 4);
        for (let i = 0; i < 300; i++) e.step();
        e.draw();
        for (let i = 0; i < 300; i++) {
          e.before();
          const a = performance.now(); e.step_move();
          const b = performance.now(); e.step_heat();
          const c = performance.now(); e.draw();
          const d = performance.now();
          t[0].push(b - a); t[1].push(c - b); t[2].push(d - c); t[3].push(d - a);
        }
        const sum = t[3].reduce((x, y) => x + y);
        if (!best || sum < best.sum) best = { sum, t };
      }
      console.log(`| ${n} | ${w}x${h} | ${best.t.map(cell).join(" | ")} |`);
    });
}
