#!/usr/bin/env node
// Plays tones through ember-audio-web (ADR-149) in headless browsers and
// measures what comes out: pitch, level, stops, loops, volumes, and what a
// page does before the player's first gesture. Nothing is heard: the page's
// output goes to a recorder in place of the speakers.
//
// Usage (`make web-sound-check` builds the page first):
//     node scripts/web-sound-check.mjs <page folder> [--browsers chromium,webkit]
//
// Playwright and its browsers: as for scripts/web-check.mjs.
// Exit status: 0 when every check passed, 1 when one failed, 2 on bad usage.

import { createRequire } from 'node:module';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const args = process.argv.slice(2);
let browsers = ['chromium', 'webkit'];
let folder;
while (args.length > 0) {
    const arg = args.shift();
    if (arg === '--browsers') browsers = (args.shift() || '').split(',').filter(Boolean);
    else folder = path.resolve(arg);
}
if (!folder || !fs.existsSync(path.join(folder, 'sound_page.js'))) {
    console.error('no page: run `make web-sound-check`');
    process.exit(2);
}

async function loadPlaywright() {
    for (const home of ['target/web-check', 'scripts/browser-matrix']) {
        try { return createRequire(path.join(ROOT, home, 'package.json'))('playwright-core'); } catch { /* next */ }
    }
    console.error('Playwright is missing: `make web-sound-check` installs it in target/web-check.');
    process.exit(2);
}

// ─── In the page ───

// Before the module runs: what the server connects to the speakers goes to
// `tap` instead, and from there to a recorder that gives silence out.
function catchOutput() {
    const connect = AudioNode.prototype.connect;
    AudioNode.prototype.connect = function (to, ...rest) {
        if (!(to instanceof AudioDestinationNode)) return connect.call(this, to, ...rest);
        window.tap = { context: this.context, master: this, connect };
        return to;
    };
}

async function setUp() {
    const { default: init, Sound } = await import('/sound_page.js');
    await init();
    window.sound = new Sound();
    setInterval(() => window.sound.flush(), 16);
    if (!window.tap) return;
    const { context, master, connect } = window.tap;
    const code = `registerProcessor('recorder', class extends AudioWorkletProcessor {
        process([input]) {
            this.port.postMessage([currentFrame, input[0] ? input[0].slice() : new Float32Array(128)]);
            return true;
        }
    });`;
    await context.audioWorklet.addModule(URL.createObjectURL(new Blob([code], { type: 'text/javascript' })));
    const recorder = new AudioWorkletNode(context, 'recorder');
    const heard = [];
    recorder.port.onmessage = ({ data }) => heard.push(data);
    connect.call(master, recorder);
    connect.call(recorder, context.destination);

    const rate = context.sampleRate;
    const wait = (seconds) => new Promise((done) => setTimeout(done, seconds * 1000));
    // A WAV of whole periods, so a loop of it has no step of its own.
    const tone = (hertz, seconds) => {
        const frames = Math.round(rate * seconds);
        const data = new DataView(new ArrayBuffer(44 + frames * 2));
        const text = (at, s) => [...s].forEach((c, i) => data.setUint8(at + i, c.charCodeAt(0)));
        text(0, 'RIFF'); data.setUint32(4, 36 + frames * 2, true); text(8, 'WAVEfmt ');
        data.setUint32(16, 16, true); data.setUint16(20, 1, true); data.setUint16(22, 1, true);
        data.setUint32(24, rate, true); data.setUint32(28, rate * 2, true);
        data.setUint16(32, 2, true); data.setUint16(34, 16, true);
        text(36, 'data'); data.setUint32(40, frames * 2, true);
        for (let i = 0; i < frames; i++) {
            data.setInt16(44 + i * 2, Math.round(16384 * Math.sin(2 * Math.PI * hertz * i / rate)), true);
        }
        return new Uint8Array(data.buffer);
    };
    window.kit = {
        wait, rate,
        now: () => context.currentTime,
        state: () => context.state,
        load: async (hertz, seconds) => {
            const clip = window.sound.load(tone(hertz, seconds));
            while (!window.sound.ready(clip)) await wait(0.01);
            return clip;
        },
        // What came out from one time of the sound clock to another.
        samples: async (from, to) => {
            while (context.currentTime < to + 0.1) await wait(0.02);
            await wait(0.05);
            const first = Math.round(from * rate);
            const out = new Float32Array(Math.round(to * rate) - first);
            for (const [at, piece] of heard) {
                for (let i = 0; i < piece.length; i++) {
                    const j = at + i - first;
                    if (j >= 0 && j < out.length) out[j] = piece[i];
                }
            }
            return out;
        },
        // How loud one pitch is in `s` (Goertzel).
        level: (s, hertz) => {
            let re = 0; let im = 0;
            s.forEach((v, i) => {
                const a = 2 * Math.PI * hertz * i / rate;
                re += v * Math.cos(a); im += v * Math.sin(a);
            });
            return 2 * Math.hypot(re, im) / s.length;
        },
        // The pitch, from the first rise through zero to the last.
        hertz: (s) => {
            const rises = [];
            for (let i = 1; i < s.length; i++) {
                if (s[i - 1] < 0 && s[i] >= 0) rises.push(i - 1 + s[i - 1] / (s[i - 1] - s[i]));
            }
            return (rises.length - 1) * rate / (rises.at(-1) - rises[0]);
        },
        // The largest step from one sample to the next: a click is one.
        step: (s) => s.reduce((most, v, i) => (i ? Math.max(most, Math.abs(v - s[i - 1])) : 0), 0),
        // The last moment anything is heard, in seconds from the start.
        end: (s) => s.findLastIndex((v) => Math.abs(v) > 1e-4) / rate,
    };
}

// Each gives [what, value, wanted, tolerance]. Tones are at 0.5 of full.
async function beforeTheGesture() {
    const { sound, kit } = window;
    const [music, other] = [await kit.load(480, 0.25), await kit.load(1200, 0.25)];
    window.clips = { music, other };
    window.playing = sound.looped(music, 0.5);
    sound.stop(sound.looped(other, 1));
    await kit.wait(0.3);
    return [['before the gesture: the page is playing', Number(kit.state() === 'running'), 0, 0]];
}

async function measure() {
    const { sound, kit, clips } = window;
    const out = [];
    const about = (what, value, wanted, tolerance) => out.push([what, value, wanted, tolerance]);
    // The gesture was just made: the sound that waited is heard, from its start.
    while (kit.state() !== 'running') await kit.wait(0.01);
    let at = kit.now();
    await kit.wait(0.6);
    let s = await kit.samples(0, at + 0.6);
    about('after it, the loop asked for before: level', kit.level(s.slice(-kit.rate * 0.4), 480), 0.25, 0.003);
    about('  the one stopped before: level', kit.level(s, 1200), 0, 0.001);
    const from = s.findIndex((v) => v !== 0);
    about('  it starts at its first sample: level there', Math.abs(s[from]), 0, 0.02);
    // A quarter of a second a turn: this holds two seams or more.
    s = s.slice(-kit.rate * 0.5);
    about('loop: hertz over its seams', kit.hertz(s), 480, 0.5);
    about('  largest step, as at 48 kHz (the tone has 0.0157)', kit.step(s) * kit.rate / 48000, 0.0157, 0.0005);

    const steady = async (seconds = 0.2) => {
        const start = kit.now() + 0.06;
        return kit.samples(start, start + seconds);
    };
    const second = sound.looped(clips.other, 0.5);
    await kit.wait(0.1);
    sound.volume(window.playing, 0.1);
    s = await steady();
    about('two sounds, the first turned to 0.1: its level', kit.level(s, 480), 0.05, 0.002);
    about('  the other', kit.level(s, 1200), 0.25, 0.003);
    const same = sound.looped(clips.other, 0.5);
    await kit.wait(0.1);
    sound.volume(same, 0);
    s = await steady();
    about('two sounds of one clip, one at 0: level', kit.level(s, 1200), 0.25, 0.003);
    // No frame after it: a hidden page gets none.
    sound.master(0.5);
    s = await steady();
    about('master volume at 0.5: level', kit.level(s, 1200), 0.125, 0.002);
    sound.master(1);
    sound.stop(same);
    sound.volume(window.playing, 0);
    await kit.wait(0.1);

    at = kit.now();
    sound.stop(second);
    s = await kit.samples(at - 0.05, at + 0.2);
    about('stop: silent after, in seconds', kit.end(s) - 0.05, 0.015, 0.012);
    // 1200 hertz at 0.25: 0.0392 a sample at 48 kHz, and the fade adds 0.001.
    about('  no click: largest step', kit.step(s) * kit.rate / 48000, 0.0392, 0.0015);
    sound.stop_all();
    await kit.wait(0.1);

    const long = await kit.load(480, 1);
    for (const [pitch, seconds] of [[1, 1], [1.5, 0.667], [0.5, 2]]) {
        at = kit.now();
        sound.play(long, 1, pitch);
        s = await kit.samples(at, at + seconds + 0.2);
        about(`pitch ${pitch}: hertz`, kit.hertz(s.slice(kit.rate * 0.1, kit.rate * 0.5)), 480 * pitch, 0.5);
        about('  level', kit.level(s.slice(kit.rate * 0.1, kit.rate * 0.5), 480 * pitch), 0.5, 0.005);
        const heardFrom = s.findIndex((v) => Math.abs(v) > 1e-4) / kit.rate;
        about('  seconds', kit.end(s) - heardFrom, seconds, 0.005);
    }

    const bad = sound.load(new Uint8Array([1, 2, 3, 4]));
    while (!sound.ready(bad)) await kit.wait(0.01);
    sound.stop(sound.looped(bad, 1));
    await kit.wait(0.1);
    return out;
}

// Everything asked of a page with no sound at all.
function askEverything() {
    const { sound } = window;
    const clip = sound.load(new Uint8Array(8));
    const id = sound.looped(clip, 1);
    sound.play(clip, 1, 2);
    sound.volume(id, 0.5); sound.master(0.5); sound.flush(); sound.stop(id);
    sound.stop_all(); sound.destroy(clip); sound.flush();
    return [['no AudioContext: a sound still gets its number', id, 1, 0]];
}

// ─── The run ───

// The page starts by itself and says when it is ready: what Playwright's
// `evaluate` runs counts as a gesture, and the browser would let it play.
const HTML = `<!doctype html><title>sound</title><canvas width="200" height="200"></canvas>
<script type="module">
await (${setUp})();
console.log('ready ' + JSON.stringify(window.tap ? await (${beforeTheGesture})() : []));
</script>`;
const TYPES = { '.js': 'text/javascript', '.wasm': 'application/wasm' };
const server = http.createServer((request, response) => {
    const name = path.basename(request.url);
    const file = path.join(folder, name);
    if (request.url === '/') {
        response.setHeader('Content-Type', 'text/html');
        response.end(HTML);
    } else if (TYPES[path.extname(name)] && fs.existsSync(file)) {
        response.setHeader('Content-Type', TYPES[path.extname(name)]);
        response.end(fs.readFileSync(file));
    } else {
        response.statusCode = 404;
        response.end();
    }
});
await new Promise((done) => server.listen(0, '127.0.0.1', done));
const url = `http://localhost:${server.address().port}/`;

let failed = 0;
function report(rows) {
    for (const [what, value, wanted, tolerance] of rows) {
        const good = Math.abs(value - wanted) <= tolerance;
        if (!good) failed += 1;
        console.log(`  ${good ? 'ok  ' : 'FAIL'} ${what}: ${+value.toFixed(4)} (${wanted} ± ${tolerance})`);
    }
}

const playwright = await loadPlaywright();
for (const name of browsers) {
    // Chromium's own rule for pages, which a headless one may relax.
    const launch = name === 'chromium' ? { args: ['--autoplay-policy=document-user-activation-required'] } : {};
    const browser = await playwright[name].launch(launch);
    console.log(`${name} ${browser.version()}`);
    const open = async (script) => {
        const page = await browser.newPage();
        page.lines = [];
        page.on('console', (m) => { if (m.text().startsWith('audio:')) page.lines.push(m.text()); });
        page.on('pageerror', (e) => report([[`page error: ${e.message}`, 1, 0, 0]]));
        await page.addInitScript(script);
        const ready = page.waitForEvent('console', (m) => m.text().startsWith('ready '));
        await page.goto(url);
        report(JSON.parse((await ready).text().slice(6)));
        return page;
    };
    let page = await open(catchOutput);
    await page.mouse.click(50, 50);
    report(await page.evaluate(measure));
    // What a phone does for a call: the next gesture must bring it back.
    await page.evaluate(() => window.tap.context.suspend());
    await page.mouse.click(50, 50);
    const back = () => new Promise((done) => setTimeout(() => done(window.kit.state() === 'running'), 300));
    report([['held by the system, then a click: the page is playing', Number(await page.evaluate(back)), 1, 0]]);
    report([['a clip that is no sound: lines in the log', page.lines.length, 1, 0]]);
    page.lines.forEach((l) => console.log(`       ${l}`));
    page = await open(() => { delete window.AudioContext; });
    report(await page.evaluate(askEverything));
    report([['  lines in the log', page.lines.length, 1, 0]]);
    page.lines.forEach((l) => console.log(`       ${l}`));
    await browser.close();
}
server.close();
console.log(failed ? `${failed} failed` : 'all passed');
process.exit(failed ? 1 : 0);
