#!/usr/bin/env python3
"""Pictures of every piece of the editor's UI, in both themes.

    python3 scripts/ui-shots.py <game folder> [--scene scenes/main.escene]
        [--select Player] [--file art/hero.png] [--out target/ui-shots]

Runs the editor once per state (the scene, each dialog, each bottom tab,
the Project tab, Play, the start screen), in Ember Dark and Ember Light,
saves each window as a PNG, and cuts it into its parts (the top bar, the
docks, the scene view, the floating bars, the dialog) with the rects the
editor writes under EMBER_EDITOR_PARTS. An index.html shows them all.

Needs: a built editor (`cargo build -p ember-editor`), a display, and
Pillow (`pip install pillow`). Each run uses a scratch editor home, so
your own editor settings and recent games are not touched.
"""

import argparse
import concurrent.futures
import html
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

try:
    from PIL import Image
except ImportError:
    sys.exit("ui-shots: needs Pillow (pip install pillow)")

ROOT = Path(__file__).resolve().parent.parent
THEMES = {"dark": "ember-dark", "light": "ember-light"}

# Each state: its name, a title, the environment that opens it, and the
# parts worth cutting out of it ("window" is the whole picture).
EDITOR_PARTS = [
    "top-bar", "left-dock", "scene-view", "right-dock", "bottom-dock",
    "bottom-strip", "status-bar", "zoom-bar", "tool-strip",
]


def states(args):
    yield ("editor", "The editor", {}, ["window", *EDITOR_PARTS])
    for d, title in [
        ("add-node", "Add Node"),
        ("project-general", "Project Settings: General"),
        ("project-input", "Project Settings: Input"),
        ("editor-general", "Editor Settings: General"),
        ("editor-appearance", "Editor Settings: Appearance"),
        ("editor-layout", "Editor Settings: Layout"),
        ("unsaved", "Unsaved changes"),
    ]:
        yield (f"dialog-{d}", title, {"EMBER_EDITOR_DIALOG": d}, ["dialog"])
    for tab in ["output", "console", "shell", "profiler"]:
        yield (f"bottom-{tab}", f"Bottom dock: {tab.title()}",
               {"EMBER_EDITOR_BOTTOM": tab}, ["bottom-dock"])
    if args.file:
        yield ("project-tab", "Project tab", {"EMBER_EDITOR_PROJECT": args.file},
               ["left-dock"])
        yield ("project-menu", "Project tab: a file's menu",
               {"EMBER_EDITOR_PROJECT": args.file, "EMBER_EDITOR_PROJECT_MENU": "1"},
               ["left-dock"])
    yield ("play", "Playing in the editor", {"EMBER_EDITOR_PLAY": "1"},
           ["window", "top-bar", "left-dock", "right-dock"])
    yield ("play-menu", "The Play menu", {"EMBER_EDITOR_PLAY_MENU": "1"}, ["window"])


START_STATES = [
    ("start", "Start screen", {}),
    ("start-new-game", "Start screen: New Game", {"EMBER_EDITOR_DIALOG": "new-game"}),
    ("start-open-game", "Start screen: Open Game", {"EMBER_EDITOR_DIALOG": "open-game"}),
]


def editor_binary():
    exe = ROOT / "target" / "debug" / ("ember-editor.exe" if os.name == "nt" else "ember-editor")
    if not exe.is_file():
        sys.exit(f"ui-shots: no editor at {exe}: run `cargo build -p ember-editor` first")
    return exe


def shoot(exe, cwd, argv, env_extra, theme, out_png, parts_json, frame):
    """Run the editor until frame `frame`, save it to `out_png`."""
    home = Path(tempfile.mkdtemp(prefix="ui-shots-home-"))
    try:
        (home / "settings.json").write_text(json.dumps({"appearance": {"theme": theme}}))
        env = dict(os.environ)
        for k in [k for k in env if k.startswith("EMBER_EDITOR_")]:
            del env[k]
        env.update(env_extra)
        env["EMBER_EDITOR_HOME"] = str(home)
        env["EMBER_SCREENSHOT"] = str(out_png)
        env["EMBER_SCREENSHOT_FRAME"] = str(frame)
        if parts_json:
            env["EMBER_EDITOR_PARTS"] = str(parts_json)
        subprocess.run([str(exe), *argv], cwd=cwd, env=env, timeout=90,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    finally:
        shutil.rmtree(home, ignore_errors=True)
    return out_png.is_file()


def cut(png, parts_json, wanted, out_dir, stem):
    """The parts of `png` named in `wanted`, saved beside it."""
    saved = []
    image = Image.open(png)
    if "window" in wanted:
        saved.append(("window", png.name))
    if not parts_json or not parts_json.is_file():
        return saved
    data = json.loads(parts_json.read_text())
    scale = image.width / data["window"][0]
    for name in wanted:
        rect = data["parts"].get(name)
        if name == "window" or not rect:
            continue
        x, y, w, h = (round(v * scale) for v in rect)
        file = f"{stem}-{name}.png"
        image.crop((x, y, x + w, y + h)).save(out_dir / file)
        saved.append((name, file))
    return saved


def page(sections, out_dir):
    """index.html: each state, dark and light side by side."""
    rows = []
    for name, title, shots in sections:
        cells = []
        for part in dict.fromkeys(p for t in THEMES for p, _ in shots.get(t, [])):
            figs = "".join(
                f'<figure><img src="{html.escape(f)}" loading="lazy" alt="{html.escape(title)}, '
                f'{html.escape(part)}, {t}"><figcaption>{t}</figcaption></figure>'
                for t in THEMES for p, f in shots.get(t, []) if p == part)
            cells.append(f'<div class="part"><h3>{html.escape(part)}</h3><div class="pair">{figs}</div></div>')
        rows.append(f'<section id="{name}"><h2>{html.escape(title)}</h2>{"".join(cells)}</section>')
    nav = "".join(f'<a href="#{n}">{html.escape(t)}</a>' for n, t, _ in sections)
    (out_dir / "index.html").write_text(f"""<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><title>Ember editor UI</title>
<meta name="viewport" content="width=device-width, initial-scale=1">
<style>
body{{font:15px/1.5 system-ui,sans-serif;margin:0;background:#16181d;color:#e7e9ee}}
header{{padding:24px 32px 8px}} h1{{margin:0;font-size:22px}}
nav{{display:flex;flex-wrap:wrap;gap:6px 14px;padding:8px 32px 16px;font-size:13px}}
nav a{{color:#f39a4a;text-decoration:none}}
section{{padding:16px 32px;border-top:1px solid #2a2e36}} h2{{font-size:17px;margin:4px 0 12px}}
h3{{font-size:12px;font-weight:600;color:#9aa1ad;margin:12px 0 6px;text-transform:uppercase;letter-spacing:.05em}}
.pair{{display:grid;grid-template-columns:repeat(auto-fit,minmax(320px,1fr));gap:12px}}
figure{{margin:0}} img{{max-width:100%;border:1px solid #2a2e36;border-radius:6px;display:block}}
figcaption{{font-size:12px;color:#9aa1ad;margin-top:4px}}
</style></head><body><header><h1>Ember editor UI</h1></header><nav>{nav}</nav>{"".join(rows)}</body></html>
""")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("game", help="a game folder (with game.eproject)")
    ap.add_argument("--scene", default=None, help="the scene to open (default: the game's main scene)")
    ap.add_argument("--select", default=None, help="a node to select, e.g. Player")
    ap.add_argument("--file", default=None, help="a file to show in the Project tab, e.g. art/hero.png")
    ap.add_argument("--out", default=str(ROOT / "target" / "ui-shots"))
    ap.add_argument("--frame", type=int, default=30, help="the frame pictured (default 30)")
    ap.add_argument("--jobs", type=int, default=4)
    args = ap.parse_args()

    exe = editor_binary()
    game = Path(args.game).resolve()
    if not (game / "game.eproject").is_file():
        sys.exit(f"ui-shots: {game} has no game.eproject")
    out = Path(args.out).resolve()
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    argv = [args.scene] if args.scene else ["."]
    common = {"EMBER_EDITOR_SELECT": args.select} if args.select else {}

    jobs = []
    for name, title, env, wanted in states(args):
        for t, theme in THEMES.items():
            jobs.append((name, title, t, theme, {**common, **env}, wanted, game, argv))
    for name, title, env in START_STATES:
        for t, theme in THEMES.items():
            jobs.append((name, title, t, theme, env, ["window"], ROOT, []))

    def run(job):
        name, title, t, theme, env, wanted, cwd, run_argv = job
        stem = f"{name}-{t}"
        png, parts = out / f"{stem}.png", out / f"{stem}.json"
        ok = shoot(exe, cwd, run_argv, env, theme, png, parts, args.frame)
        saved = cut(png, parts, wanted, out, stem) if ok else []
        parts.unlink(missing_ok=True)
        if ok and "window" not in wanted:
            png.unlink()
        print(f"  {'ok ' if ok else 'FAILED'} {stem}" + ("" if ok else " (no picture)"))
        return name, title, t, saved

    print(f"ui-shots: {len(jobs)} pictures into {out}")
    results = {}
    titles = {}
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        for name, title, t, saved in pool.map(run, jobs):
            titles[name] = title
            results.setdefault(name, {})[t] = saved
    order = [n for n, *_ in states(args)] + [n for n, *_ in START_STATES]
    page([(n, titles[n], results.get(n, {})) for n in order if n in titles], out)
    failed = sum(1 for n in results.values() for t in THEMES if not n.get(t))
    print(f"ui-shots: {out / 'index.html'}" + (f" ({failed} failed)" if failed else ""))
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
