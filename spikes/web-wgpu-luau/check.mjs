#!/usr/bin/env node
// Serves dist/ on 127.0.0.1 (a free port) and loads the page in headless
// browsers with the project's pinned Playwright (scripts/browser-matrix).
// Prints the console, page errors, the WebGL renderer and saves two
// screenshots per browser under out/.
//
// Usage: node check.mjs [--browsers chromium,webkit] [--tag name] [--wait ms]

import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const require = createRequire(path.join(HERE, '../../scripts/browser-matrix/package.json'));
const pw = require('playwright-core');

const args = process.argv.slice(2);
const opt = (name, fallback) => {
    const i = args.indexOf(name);
    return i >= 0 ? args[i + 1] : fallback;
};
const browsers = opt('--browsers', 'chromium').split(',');
const tag = opt('--tag', 'page');
const wait = Number(opt('--wait', '1500'));
const query = opt('--query', '');
const DIST = path.join(HERE, 'dist');
const OUT = path.join(HERE, 'out');
fs.mkdirSync(OUT, { recursive: true });

const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm' };
const server = http.createServer((req, res) => {
    const name = decodeURIComponent(new URL(req.url, 'http://x').pathname).replace(/^\/+/, '') || 'index.html';
    const file = path.join(DIST, name);
    if (!file.startsWith(DIST) || !fs.existsSync(file)) {
        res.writeHead(404).end('not found');
        return;
    }
    res.writeHead(200, { 'Content-Type': TYPES[path.extname(file)] || 'application/octet-stream' });
    fs.createReadStream(file).pipe(res);
});
await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
const url = `http://127.0.0.1:${server.address().port}/${opt('--page', 'index.html')}${query}`;

const LAUNCH = {
    chromium: { args: ['--enable-unsafe-swiftshader', '--ignore-gpu-blocklist', ...(opt('--chromium-args', '') || '').split(' ').filter(Boolean)] },
    webkit: {},
    firefox: {},
};

let failed = false;
for (const name of browsers) {
    console.log(`\n=== ${name} ===`);
    let browser;
    try {
        browser = await pw[name].launch({ timeout: 60000, ...LAUNCH[name] });
        console.log(`version: ${browser.version()}`);
        const page = await browser.newPage({ viewport: { width: 720, height: 720 } });
        page.on('console', (m) => console.log(`[console.${m.type()}] ${m.text()}`));
        page.on('pageerror', (e) => { failed = true; console.log(`[pageerror] ${e.message}`); });
        await page.goto(url);
        await page.waitForFunction(() => window.__spike && window.__spike.done, null, { timeout: 60000 });
        const renderer = await page.evaluate(() => {
            const gl = document.createElement('canvas').getContext('webgl2');
            if (!gl) return 'no webgl2';
            const ext = gl.getExtension('WEBGL_debug_renderer_info');
            return ext ? gl.getParameter(ext.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER);
        });
        console.log(`webgl2 renderer: ${renderer}`);
        console.log(`navigator.gpu: ${await page.evaluate(() => 'gpu' in navigator)}`);
        for (const shot of ['a', 'b']) {
            await page.waitForTimeout(wait);
            const state = await page.evaluate(() => ({
                results: window.__spike.results,
                error: window.__spike.error,
                gfx: window.__spike.gfx ? window.__spike.gfx() : null,
            }));
            const file = path.join(OUT, `${tag}-${name}-${shot}.png`);
            await page.screenshot({ path: file });
            console.log(`shot ${shot}: out/${path.basename(file)}  gfx: ${state.gfx}`);
            if (state.error) failed = true;
            if (shot === 'b') console.log('results: ' + JSON.stringify(state.results, null, 1));
        }
        // The canvas read back in the page (drawImage into a 2D canvas):
        // independent of how the headless browser composes a screenshot.
        const pixels = await page.evaluate(() => new Promise((resolve) => {
            requestAnimationFrame(() => {
                const source = document.getElementById('spike-canvas');
                const copy = document.createElement('canvas');
                copy.width = source.width;
                copy.height = source.height;
                const ctx = copy.getContext('2d');
                ctx.drawImage(source, 0, 0);
                const at = (x, y) => Array.from(ctx.getImageData(x, y, 1, 1).data).join(',');
                resolve(`canvas ${source.width}x${source.height}; corner ${at(10, 10)}; centre ${at(source.width / 2, source.height / 2)}; left of quad ${at(100, 180)}`);
            });
        }));
        console.log(`readback: ${pixels}`);
        // A script that fails every frame must not stop the frames; then a
        // new script takes over (hot swap).
        if (await page.evaluate(() => !!window.__spike.setScript)) {
            const swap = async (label, source, shot) => {
                const set = await page.evaluate((s) => window.__spike.setScript(s), source);
                await page.waitForTimeout(500);
                const gfx = await page.evaluate(() => window.__spike.gfx());
                console.log(`${label}: set -> ${set}; gfx: ${gfx.replace(/^.*\| frames/, 'frames')}`);
                if (shot) {
                    await page.screenshot({ path: path.join(OUT, `${tag}-${name}-${shot}.png`) });
                    console.log(`shot ${shot}: out/${tag}-${name}-${shot}.png`);
                }
            };
            await swap('failing script', 'function colour(t) error("frame boom") end');
            await swap('failing script, later', 'function colour(t) local x = nil; return x.y end');
            await swap('bad script (kept the old one)', 'function colour(t) return +', null);
            await swap('green script', 'function colour(t) return 0.1, 0.9, 0.3 end', 'c');
        }
    } catch (e) {
        failed = true;
        console.log(`FAILED: ${e.message}`);
    } finally {
        if (browser) await browser.close();
    }
}
server.close();
process.exit(failed ? 1 : 0);
