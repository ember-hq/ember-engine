#!/usr/bin/env node
// The browser matrix (v0.5 Q7): builds a few games for the web, plays each
// in headless Chromium, Firefox and WebKit (Playwright), and fails when a
// game does not run, draws nothing, or puts an error in the console. Frame
// times come from the web player's `window.__ember` (ADR-116). The result
// is a Markdown table in target/browser-matrix.md and, on GitHub Actions,
// in the job's summary.
//
// Usage (`make browsers` installs Playwright and runs it):
//     node scripts/browser-matrix/matrix.mjs [options]
//
//   --games <list>       project folders, comma-separated (default: the
//                        player's demo, passcheck, litcheck and the
//                        platformer template)
//   --browsers <list>    chromium,firefox,webkit (default: all three)
//   --frames <n>         frames timed per run, 30 to 600 (default: 300)
//   --no-build           use the builds already in <out>/web
//   --headed <list>      browsers to run with a window, not headless
//                        (CI: firefox, on a virtual display)
//   --opt                with --macroquad: build with wasm-opt
//   --build-only         build, do not play
//   --macroquad          the games drawn with macroquad, as up to 0.5.0
//   --out <dir>          builds, screenshots, results.json
//                        (default: target/browser-matrix, with
//                        --macroquad target/browser-matrix-macroquad; the table is beside it)
//   --allow <file>       known harmless browser messages
//                        (default: scripts/browser-matrix/allow.txt)
//   --inject-error <t>   each page logs console.error(t) once it runs: a
//                        check that an error fails the matrix
//
// Browsers: `npx playwright-core install chromium firefox webkit` in
// scripts/browser-matrix once. On a macOS newer than Playwright knows,
// WebKit may want PLAYWRIGHT_HOST_PLATFORM_OVERRIDE=mac14-arm64.
// Exit status: 0 when every run passed, 1 when one failed, 2 on bad usage.

import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '../..');
const ALL_BROWSERS = ['chromium', 'firefox', 'webkit'];
const NAMES = { chromium: 'Chromium', firefox: 'Firefox', webkit: 'WebKit' };
const DEFAULT_GAMES = [
    'crates/ember-player/demo',
    'crates/ember-player/passcheck',
    'crates/ember-player/litcheck',
    'crates/ember-editor/templates/platformer',
];
const LOAD_TIMEOUT_MS = 60000;
// A blank canvas is one colour; the platformer template is four.
const MIN_COLOURS = 3;

// ─── Options ───

function usage(code) {
    const text = fs.readFileSync(fileURLToPath(import.meta.url), 'utf8')
        .split('\n').slice(1, 33).map((l) => l.replace(/^\/\/ ?/, '')).join('\n');
    console.log(text);
    process.exit(code);
}

const options = {
    games: DEFAULT_GAMES,
    browsers: ALL_BROWSERS,
    headed: [],
    frames: 300,
    build: true,
    buildOnly: false,
    opt: false,
    macroquad: false,
    out: null,
    allow: path.join(HERE, 'allow.txt'),
    injectError: null,
};
const args = process.argv.slice(2);
const value = (name) => {
    const v = args.shift();
    if (v === undefined) { console.error(`${name} needs a value`); usage(2); }
    return v;
};
while (args.length > 0) {
    const arg = args.shift();
    if (arg === '-h' || arg === '--help') usage(0);
    else if (arg === '--games') options.games = value(arg).split(',').filter(Boolean);
    else if (arg === '--browsers') options.browsers = value(arg).split(',').filter(Boolean);
    else if (arg === '--headed') options.headed = value(arg).split(',').filter(Boolean);
    else if (arg === '--frames') options.frames = Number(value(arg));
    else if (arg === '--no-build') options.build = false;
    else if (arg === '--opt') options.opt = true;
    else if (arg === '--macroquad') options.macroquad = true;
    else if (arg === '--build-only') options.buildOnly = true;
    else if (arg === '--out') options.out = path.resolve(value(arg));
    else if (arg === '--allow') options.allow = path.resolve(value(arg));
    else if (arg === '--inject-error') options.injectError = value(arg);
    else { console.error(`unknown option ${arg}`); usage(2); }
}
for (const b of [...options.browsers, ...options.headed]) {
    if (!ALL_BROWSERS.includes(b)) { console.error(`unknown browser ${b}`); usage(2); }
}
if (!Number.isInteger(options.frames) || options.frames < 30 || options.frames > 600) {
    console.error('--frames must be a whole number from 30 to 600');
    usage(2);
}
const games = options.games.map((g) => {
    const dir = path.resolve(ROOT, g);
    if (!fs.existsSync(path.join(dir, 'game.eproject'))) {
        console.error(`no game.eproject in ${dir}`);
        process.exit(2);
    }
    return { name: path.basename(dir), dir, rel: path.relative(ROOT, dir) };
});
options.out ??= path.join(ROOT, `target/browser-matrix${options.macroquad ? '-macroquad' : ''}`);
const WEB = path.join(options.out, 'web');
fs.mkdirSync(options.out, { recursive: true });

// ─── The allow-list: one message part per line, or /a regex/flags ───

function readAllow(file) {
    if (!fs.existsSync(file)) return [];
    return fs.readFileSync(file, 'utf8').split('\n')
        .map((l) => l.trim())
        .filter((l) => l && !l.startsWith('#'))
        .map((l) => {
            const re = l.match(/^\/(.+)\/([a-z]*)$/);
            return re ? new RegExp(re[1], re[2]) : l;
        });
}
const allow = readAllow(options.allow);
const allowed = (text) => allow.some((a) => (typeof a === 'string' ? text.includes(a) : a.test(text)));

// ─── Builds ───

if (options.build) {
    for (const game of games) {
        console.log(`→ web build of ${game.rel}`);
        const out = path.join(WEB, game.name);
        const result = spawnSync(path.join(ROOT, 'scripts/build-player-web.sh'),
            [game.dir, '--out', out, ...(options.opt ? [] : ['--no-opt']), ...(options.macroquad ? ['--macroquad'] : [])],
            { cwd: ROOT, stdio: 'inherit' });
        if (result.status !== 0) {
            console.error(`❌ the web build of ${game.rel} failed`);
            process.exit(1);
        }
    }
}
if (options.buildOnly) process.exit(0);
for (const game of games) {
    if (!fs.existsSync(path.join(WEB, game.name, 'index.html'))) {
        console.error(`no web build in ${path.join(WEB, game.name)}: run without --no-build`);
        process.exit(2);
    }
}

// ─── A static server for the builds ───

const TYPES = {
    '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.wasm': 'application/wasm',
    '.png': 'image/png', '.ogg': 'audio/ogg', '.wav': 'audio/wav', '.mp3': 'audio/mpeg',
    '.ttf': 'font/ttf', '.json': 'application/json',
};

function serve(dir) {
    const server = http.createServer((req, res) => {
        const url = decodeURIComponent(new URL(req.url, 'http://x').pathname);
        if (url.endsWith('/favicon.ico')) { res.writeHead(204); res.end(); return; }
        const file = path.join(dir, url.endsWith('/') ? `${url}index.html` : url);
        if (!file.startsWith(dir + path.sep)) { res.writeHead(403); res.end(); return; }
        fs.readFile(file, (err, data) => {
            if (err) { res.writeHead(404); res.end(); return; }
            res.writeHead(200, {
                'content-type': TYPES[path.extname(file)] || 'text/plain; charset=utf-8',
                'cache-control': 'no-store',
            });
            res.end(data);
        });
    });
    return new Promise((ok) => server.listen(0, '127.0.0.1', () => ok(server)));
}

// ─── Playwright ───

async function loadPlaywright() {
    try {
        return await import(path.join(HERE, 'node_modules/playwright-core/index.mjs'));
    } catch {
        console.error('Playwright is missing: run `npm ci` in scripts/browser-matrix (make browsers does).');
        process.exit(2);
    }
}

// Headless pages have no GPU on CI: Chromium needs SwiftShader allowed for
// WebGL, Firefox may block software WebGL. Locally these change nothing
// when a GPU is there.
const LAUNCH = {
    chromium: { args: ['--enable-unsafe-swiftshader', '--ignore-gpu-blocklist'] },
    firefox: { firefoxUserPrefs: { 'webgl.force-enabled': true } },
    webkit: {},
};

// A console warning that is a GL or engine error in disguise: Chromium and
// Firefox report WebGL errors as warnings, the engine marks its own with ⚠️.
const SERIOUS_WARNING = /⚠️|INVALID_|GL_INVALID|WebGL warning|WebGL: /;

const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));

async function waitFor(test, ms) {
    for (const end = Date.now() + ms; Date.now() < end; await sleep(100)) {
        if (await test()) return true;
    }
    return !!(await test());
}

// The GPU or software renderer this browser's WebGL uses, from a blank page.
async function glRenderer(context) {
    const page = await context.newPage();
    try {
        return await page.evaluate(() => {
            const gl = document.createElement('canvas').getContext('webgl');
            if (!gl) return 'no WebGL';
            const info = gl.getExtension('WEBGL_debug_renderer_info');
            return String(gl.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : gl.RENDERER));
        });
    } catch (e) {
        return `unknown (${String(e).split('\n')[0]})`;
    } finally {
        await page.close();
    }
}

// How many colours a screenshot has (a blank page has one or two),
// counted in the page with a 2D canvas so no image code is needed here.
async function colours(page, png) {
    return page.evaluate(async (data) => {
        const img = new Image();
        img.src = `data:image/png;base64,${data}`;
        await img.decode();
        const canvas = document.createElement('canvas');
        canvas.width = img.width;
        canvas.height = img.height;
        const g = canvas.getContext('2d');
        g.drawImage(img, 0, 0);
        const px = g.getImageData(0, 0, img.width, img.height).data;
        const seen = new Set();
        for (let i = 0; i < px.length; i += 4 * 7) seen.add((px[i] << 16) | (px[i + 1] << 8) | px[i + 2]);
        return seen.size;
    }, png.toString('base64'));
}

async function play(browser, browserName, game, baseUrl) {
    const run = {
        game: game.name, browser: browserName, ok: false, errors: [], warnings: [], allowed: 0,
        frames: 0, stats: null, colours: 0, screenshot: null,
    };
    const context = await browser.newContext({ viewport: { width: 960, height: 540 } });
    if (options.injectError !== null) {
        await context.addInitScript((text) => {
            const wait = () => (window.__ember && window.__ember.frames > 30 ? console.error(text) : setTimeout(wait, 100));
            setTimeout(wait, 100);
        }, options.injectError);
    }
    const page = await context.newPage();
    const problem = (list, text) => {
        if (allowed(text)) run.allowed++;
        else list.push(text);
    };
    page.on('console', (m) => {
        const type = m.type();
        const text = m.text();
        if (type === 'error' || type === 'assert') problem(run.errors, `console ${type}: ${text}`);
        else if (type === 'warning' && SERIOUS_WARNING.test(text)) problem(run.errors, `console warning: ${text}`);
        else if (type === 'warning') problem(run.warnings, text);
    });
    page.on('pageerror', (e) => problem(run.errors, `page error: ${e.message}`));
    page.on('crash', () => run.errors.push('the page crashed'));
    page.on('requestfailed', (r) => problem(run.errors, `request failed: ${r.url()} (${r.failure()?.errorText})`));
    page.on('response', (r) => { if (r.status() >= 400) problem(run.errors, `HTTP ${r.status()}: ${r.url()}`); });

    const frames = () => page.evaluate(() => (window.__ember ? window.__ember.frames : -1));
    try {
        const response = await page.goto(`${baseUrl}/${game.name}/index.html`);
        if (!response || !response.ok()) run.errors.push(`the page did not load (${response ? response.status() : 'no response'})`);
        if ((await frames()) < 0) {
            run.errors.push('no window.__ember: this build\'s index.html is older than the frame hook (ADR-116)');
        } else {
            // Warm up past loading (the first frames fetch files and compile shaders).
            const warm = await waitFor(async () => (await frames()) > 60, LOAD_TIMEOUT_MS);
            const cannot = await page.evaluate(() => {
                const e = document.getElementById('error');
                return !!e && getComputedStyle(e).display !== 'none';
            });
            if (cannot) run.errors.push('the page shows "this browser cannot run this game"');
            else if (!warm) run.errors.push(`the game did not start: ${await frames()} frames in ${LOAD_TIMEOUT_MS / 1000} s`);
            else {
                const start = await frames();
                const timed = await waitFor(async () => (await frames()) >= start + options.frames, LOAD_TIMEOUT_MS);
                if (!timed) run.errors.push(`only ${(await frames()) - start} of ${options.frames} frames in ${LOAD_TIMEOUT_MS / 1000} s`);
                run.stats = await page.evaluate((n) => window.__ember.stats(n), options.frames);
            }
            run.frames = await frames();
            const shot = path.join(options.out, `${browserName}-${game.name}.png`);
            const png = await page.screenshot({ path: shot });
            run.screenshot = path.relative(ROOT, shot);
            run.colours = await colours(page, png);
            if (run.colours < MIN_COLOURS) run.errors.push(`the canvas looks blank (${run.colours} colours in the screenshot)`);
            // Errors that come a moment late still count.
            await sleep(500);
        }
    } catch (e) {
        run.errors.push(`the run stopped: ${String(e).split('\n')[0]}`);
    } finally {
        await context.close().catch(() => {});
    }
    run.ok = run.errors.length === 0;
    return run;
}

// ─── Main ───

const pw = await loadPlaywright();
const server = await serve(WEB);
const baseUrl = `http://127.0.0.1:${server.address().port}`;
const results = [];
const browsers = {};
for (const browserName of options.browsers) {
    let browser;
    try {
        browser = await pw[browserName].launch({
            timeout: LOAD_TIMEOUT_MS,
            headless: !options.headed.includes(browserName),
            ...LAUNCH[browserName],
        });
    } catch (e) {
        const text = String(e).split('\n').filter((l) => l.trim());
        const why = text[0] || String(e);
        // The browser's own last words, from Playwright's call log.
        const said = text.filter((l) => /\[(err|out)\]/.test(l)).slice(-2)
            .map((l) => `the browser said: ${l.replace(/^.*\[(err|out)\]\s*/, '')}`);
        console.log(`❌ ${NAMES[browserName]} did not start: ${why}`);
        for (const l of said) console.log(`   ${l}`);
        browsers[browserName] = { version: '?', renderer: '?', notStarted: why };
        for (const game of games) {
            results.push({ game: game.name, browser: browserName, ok: false, errors: [`the browser did not start: ${why}`, ...said], warnings: [], allowed: 0, frames: 0, stats: null });
        }
        continue;
    }
    const probe = await browser.newContext();
    browsers[browserName] = { version: browser.version(), renderer: await glRenderer(probe) };
    await probe.close();
    console.log(`… ${NAMES[browserName]} ${browsers[browserName].version} (${browsers[browserName].renderer})`);
    for (const game of games) {
        const run = await play(browser, browserName, game, baseUrl);
        const s = run.stats;
        console.log(`  ${run.ok ? 'ok  ' : 'FAIL'} ${game.name}`
            + (s ? `  ${s.interval.mean.toFixed(1)} ms mean, ${s.interval.p95.toFixed(1)} ms p95, work ${s.work.mean.toFixed(2)} ms` : '')
            + (run.ok ? '' : `  ${run.errors[0]}`));
        results.push(run);
    }
    await browser.close();
}
server.close();

// ─── The report ───

const ms = (v) => `${v.toFixed(1)} ms`;
// No home folder in a report that may be shared.
const cell = (text) => String(text).split(os.homedir()).join('~').replace(/\|/g, '\\|').replace(/\s+/g, ' ').slice(0, 160);
const onCi = !!process.env.GITHUB_ACTIONS;
const lines = [];
const failed = results.filter((r) => !r.ok);
const windowed = options.browsers.filter((b) => options.headed.includes(b));
const how = windowed.length === 0 ? 'headless' : `headless (${windowed.join(', ')} with a window)`;
lines.push(`## Browser matrix${options.macroquad ? ', drawn with macroquad' : ''} ${failed.length === 0 ? '✅' : '❌'}`);
lines.push('');
lines.push(`${results.length - failed.length} of ${results.length} runs passed: ${games.length} games × `
    + `${options.browsers.length} browsers, ${options.frames} frames timed per run, ${how}, 960×540.`);
lines.push('');
lines.push('| Game | Browser | Result | Mean frame | p95 frame | Mean work | p95 work | First error |');
lines.push('|---|---|---|---:|---:|---:|---:|---|');
for (const r of results) {
    const s = r.stats;
    lines.push(`| ${r.game} | ${NAMES[r.browser]} | ${r.ok ? 'ok' : '**FAIL**'} | `
        + `${s ? ms(s.interval.mean) : '–'} | ${s ? ms(s.interval.p95) : '–'} | `
        + `${s ? `${s.work.mean.toFixed(2)} ms` : '–'} | ${s ? `${s.work.p95.toFixed(2)} ms` : '–'} | `
        + `${r.errors.length ? cell(r.errors[0]) : ''} |`);
}
lines.push('');
lines.push('*Frame* is the time from one animation frame to the next (16.7 ms at 60 Hz); '
    + '*work* is the time in the game\'s frame code. Both come from `window.__ember` (ADR-116).');
lines.push('');
lines.push('| Browser | Version | WebGL renderer |');
lines.push('|---|---|---|');
for (const b of options.browsers) {
    lines.push(`| ${NAMES[b]} | ${cell(browsers[b].version)} | ${cell(browsers[b].renderer)} |`);
}
lines.push('');
if (onCi) {
    lines.push(`Run on GitHub Actions (${os.platform()} ${os.arch()}, no GPU): WebGL is drawn in software `
        + '(SwiftShader in Chromium, Mesa llvmpipe in Firefox and WebKit), so these frame times are '
        + 'not real-device numbers. Compare runs with each other, not with a player\'s computer.');
} else {
    lines.push(`Run on ${os.platform()} ${os.arch()} (${os.cpus()[0]?.model ?? 'unknown CPU'}), headless: `
        + 'frame times depend on this machine and on headless mode.');
}
const details = results.filter((r) => r.errors.length > 1 || r.warnings.length > 0 || r.allowed > 0);
if (details.length > 0) {
    lines.push('');
    lines.push('### Messages');
    for (const r of details) {
        lines.push('');
        lines.push(`**${r.game} × ${NAMES[r.browser]}**${r.allowed ? ` (${r.allowed} allowed by the allow-list)` : ''}`);
        for (const e of r.errors) lines.push(`- error: ${cell(e)}`);
        for (const w of [...new Set(r.warnings)].slice(0, 10)) lines.push(`- warning: ${cell(w)}`);
    }
}
lines.push('');
const markdown = lines.join('\n');

fs.mkdirSync(path.join(ROOT, 'target'), { recursive: true });
const table = path.join(ROOT, `target/browser-matrix${options.macroquad ? '-macroquad' : ''}.md`);
fs.writeFileSync(table, markdown);
fs.writeFileSync(path.join(options.out, 'results.json'), JSON.stringify({ browsers, results }, null, 2));
if (process.env.GITHUB_STEP_SUMMARY) fs.appendFileSync(process.env.GITHUB_STEP_SUMMARY, `${markdown}\n`);
console.log(`\n${markdown}`);
console.log(`Written to ${path.relative(ROOT, table)}; screenshots in ${path.relative(ROOT, options.out)}`);
process.exit(failed.length === 0 ? 0 : 1);
