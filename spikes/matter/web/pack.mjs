import { readFileSync, writeFileSync } from "node:fs";
const root = new URL("..", import.meta.url);
const b64 = (n) => readFileSync(new URL(`target/web/${n}.wasm`, root)).toString("base64");
const page = readFileSync(new URL("web/page.html", root), "utf8")
  .replace("@SIMD@", () => b64("simd")).replace("@PLAIN@", () => b64("plain"));
writeFileSync(new URL("web/dist/index.html", root), page);
console.log(`web/dist/index.html ${(page.length / 1024).toFixed(0)} KB`);
