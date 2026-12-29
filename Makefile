# Ember Engine — development workflow.
# Usage: `make` (help) or `make <target> [CRATE=<name>] [FILTER=<test>]`

CARGO   ?= cargo
PYTHON  ?= python3
ENGINE  := ember-core ember-physics ember-aseprite ember-macros ember-servers ember-render-macroquad ember-audio-macroquad ember-audio-cpal ember-audio-web \
           ember-input ember-scene ember-ui ember-assets ember-script ember-editor ember ember-player
PORT    ?= 8000
PROJECT ?= crates/ember-player/demo
ENGINE_FLAGS := $(addprefix -p ,$(ENGINE))
comma := ,

.DEFAULT_GOAL := help
.PHONY: help setup setup-wasi hooks build release example ui-demo editor edit \
        edit-script game-check game-test classes help-docs shot demo demo-record \
        test test-engine test-pictures pictures pictures-macroquad pictures-approve test-crate test-count \
        check check-web fix fmt fmt-check layers macroquad gates ci \
        perf perf-compare perf-baseline perf-game perf-web \
        doc icons player player-web player-serve web-check web-sound-check browsers window-check pad-check tone-check export-players \
        status branches stats outdated clean

## —— Help ———————————————————————————————————————————————————————————————
help: ## Show this help
	@awk 'BEGIN{FS=":.*## "} /^## ——/{sub(/^## /,"");printf "\n\033[1m%s\033[0m\n",$$0} /^[a-zA-Z_-]+:.*## /{printf "  \033[36m%-14s\033[0m %s\n",$$1,$$2}' $(MAKEFILE_LIST)
	@echo ""
	@echo "Engine: $(ENGINE)"

## —— Setup ——————————————————————————————————————————————————————————————
setup: hooks ## Install toolchain components (clippy, rustfmt, wasm32) + git hooks
	rustup component add clippy rustfmt
	rustup target add wasm32-unknown-unknown

setup-wasi: ## Install the WASI SDK web builds of scripted projects need (~/.local)
	scripts/setup-wasi.sh

hooks: ## Enable the commit-msg hook (type(scope): Description, no AI or sign-off lines)
	git config core.hooksPath .githooks
	@echo "commit-msg hook enabled — format: type(scope): Description, no AI or sign-off lines"

## —— Build & run ————————————————————————————————————————————————————————
build: ## cargo build --workspace
	$(CARGO) build --workspace

release: ## cargo build --workspace --release
	$(CARGO) build --workspace --release

example: ## Run the engine demo (crates/ember/examples/hello_scene.rs)
	$(CARGO) run -p ember --example hello_scene

ui-demo: ## Run the UI demo (crates/ember/examples/ui_demo.rs)
	$(CARGO) run -p ember --example ui_demo

# Default: a scratch copy of the player demo project (built-in nodes
# only), so saving never edits it.
SCENE ?= target/editor/demo/scenes/main.escene
editor: ## Open a scene in the editor: make editor SCENE=path/to/scene.escene
	@if [ "$(SCENE)" = "target/editor/demo/scenes/main.escene" ] && [ ! -f "$(SCENE)" ]; then \
		mkdir -p target/editor && cp -R crates/ember-player/demo target/editor/demo; fi
	$(CARGO) run -p ember-editor -- $(SCENE)

start: ## Open the editor on its start screen (New Game…, recent games)
	$(CARGO) run -p ember-editor

edit-script: ## Run an editor script on a game: make edit-script PROJECT=<folder> SCRIPT=<file.luau>
	@test -n "$(PROJECT)" -a -n "$(SCRIPT)" || { echo "Missing PROJECT=<folder> or SCRIPT=<file.luau>"; exit 1; }
	@$(CARGO) run -q -p ember-editor -- run $(PROJECT) $(SCRIPT)

game-check: ## Find what is wrong in a game's files: make game-check PROJECT=<folder>
	@test -n "$(PROJECT)" || { echo "Missing PROJECT=<folder>"; exit 1; }
	@$(CARGO) run -q -p ember-editor -- check $(PROJECT)

game-test: ## Run a game's own Luau tests (*.test.luau, *.test.escene): make game-test PROJECT=<folder> [ARGS="--filter seed"]
	@test -n "$(PROJECT)" || { echo "Missing PROJECT=<folder>"; exit 1; }
	@$(CARGO) run -q -p ember-editor -- test $(PROJECT) $(ARGS)

classes: ## Every node class with its properties, signals and methods, as JSON
	@$(CARGO) run -q -p ember-editor -- classes --json

OUT ?= target/help
help-docs: ## Help's pages as Markdown files and index.json (ADR-117): make help-docs [OUT=target/help]
	@$(CARGO) run -q -p ember-editor -- docs $(OUT)

SHOT ?= shot.png
shot: ## A picture of a game's scene, no window: make shot PROJECT=<folder> [SCENE=…] [SHOT=shot.png]
	@test -n "$(PROJECT)" || { echo "Missing PROJECT=<folder>"; exit 1; }
	@$(CARGO) run -q -p ember-editor -- render $(PROJECT) $(if $(filter command line,$(origin SCENE)),$(SCENE)) -o $(SHOT)

ui-shots: ## Pictures of the editor's UI: make ui-shots PROJECT=<folder> [ONLY=dialog-help*,bottom-*] [THEME=dark] [ARGS="--select Player --file art/hero.png"]
	@test -n "$(PROJECT)" || { echo "Missing PROJECT=<folder>"; exit 1; }
	@$(CARGO) build -q -p ember-editor
	@$(PYTHON) scripts/ui-shots.py $(PROJECT) $(if $(ONLY),--only "$(ONLY)") $(if $(THEME),--theme $(THEME)) $(ARGS)

ui-shots-list: ## The pages make ui-shots can picture, for ONLY=
	@$(PYTHON) scripts/ui-shots.py . --list --file any --select any

DEMO ?= demos/first-scene.luau
DEMO_GAME ?= $(PROJECT)
demo: ## Play a demo of the editor in a window: make demo [DEMO=demos/….luau] [DEMO_GAME=<folder>, empty: start screen] [ARGS="--speed 2 --theme light"]
	@$(CARGO) run -q -p ember-editor -- demo $(DEMO) $(DEMO_GAME) $(ARGS)

demo-record: ## The same, saved to target/demo: an mp4 with ffmpeg on the PATH, else PNG frames
	@$(CARGO) run -q --release -p ember-editor -- demo $(DEMO) $(DEMO_GAME) --record target/demo $(ARGS)

## —— Tests ——————————————————————————————————————————————————————————————
test: ## All tests, no fail-fast (workspace)
	$(CARGO) test --workspace --no-fail-fast

test-engine: ## Tests of the engine crates only
	$(CARGO) test $(ENGINE_FLAGS) --no-fail-fast $(FILTER)

test-pictures: ## The render and play runs (they need a graphics adapter, no display)
	$(CARGO) test -p ember-editor --test pictures -- --ignored

pictures: ## Draw every demo and kit game and compare with the approved pictures (no display needed)
	$(CARGO) test -p ember-editor --test picture_approval -- --ignored --nocapture

pictures-macroquad: ## The same as the web draws them, until it moves to wgpu (needs a display)
	EMBER_BACKEND=macroquad $(CARGO) test -p ember-editor --test picture_approval -- --ignored --nocapture

# macroquad's pictures are the ones both backends are held to (ADR-146);
# a picture wgpu must draw its own way: make pictures-approve EMBER_BACKEND=wgpu
pictures-approve: ## After an intended change: approve the new pictures (then look at them, commit them)
	EMBER_PICTURE_APPROVE=1 EMBER_BACKEND=$(or $(EMBER_BACKEND),macroquad) $(CARGO) test -p ember-editor --test picture_approval -- --ignored --nocapture
	@echo "Approved pictures are in crates/ember-editor/tests/approved/ - look at them, then commit."

test-crate: _need-crate ## One engine crate: make test-crate CRATE=ember-scene [FILTER=signal]
	$(CARGO) test -p $(CRATE) $(FILTER)

test-count: ## Count passed/failed tests across the workspace
	@$(CARGO) test --workspace --no-fail-fast 2>&1 | awk '/^test result:/{p+=$$4; f+=$$6} END{printf "passed: %d  failed: %d  total: %d\n", p, f, p+f}'

## —— Quality gates ——————————————————————————————————————————————————————
check: ## Clippy, warnings as errors (the quality gate)
	$(CARGO) clippy --workspace --all-targets -- -D warnings

# Code only native builds use is dead on the web. Needs the WASI SDK (make setup-wasi).
check-web: ## Clippy for the web (wasm32): the player, and wgpu for its move
	bash -c 'source crates/ember-script/web/wasi-env.sh && $(CARGO) clippy --target wasm32-unknown-unknown -p ember-player -- -D warnings && $(CARGO) clippy --target wasm32-unknown-unknown -p ember-player --no-default-features --features macroquad -- -D warnings'
	$(CARGO) clippy --target wasm32-unknown-unknown -p ember-render-wgpu -p ember-host-web -- -D warnings
	$(CARGO) clippy --target wasm32-unknown-unknown -p ember-audio-web --lib --examples -- -D warnings

fix: ## Apply clippy + rustfmt auto-fixes (review the diff!)
	$(CARGO) clippy --workspace --all-targets --fix --allow-dirty --allow-staged
	$(CARGO) fmt --all

fmt: ## Format all code
	$(CARGO) fmt --all

fmt-check: ## Fail if code is not formatted
	$(CARGO) fmt --all -- --check

layers: ## xtask: engine crates only depend on lower layers
	$(CARGO) run -q -p xtask -- check-layers

macroquad: ## xtask: macroquad only imported by backend crates (+ allowlist)
	$(CARGO) run -q -p xtask -- check-macroquad

gates: layers macroquad ## Both architecture checks

ci: fmt-check check check-web gates test ## Everything CI should run

doc: ## Build and open rustdoc for the engine crates
	$(CARGO) doc --no-deps $(ENGINE_FLAGS) --open

script-api: ## Write the Luau API reference again (crates/ember-script/API.md)
	EMBER_BLESS=1 cargo test -q -p ember --features script --test script_api

# `make test` fails while the sheets are stale (xtask's icons test).
icons: ## Draw the editor's icon sheets and table again from its SVGs
	$(CARGO) run -q -p xtask -- icons

player: ## Play a project folder with ember-player: make player PROJECT=<folder>
	$(CARGO) run -p ember-player -- $(PROJECT)

player-web: ## Build a project folder for the browser (target/player-web/<folder>)
	scripts/build-player-web.sh $(PROJECT)

player-serve: ## Serve that build on http://localhost:$(PORT)
	cd target/player-web/$(notdir $(PROJECT)) && $(PYTHON) -m http.server $(PORT)

# The browsers come with Playwright: `npx playwright-core install` once.
PLAYWRIGHT_VERSION ?= 1.60.0
WEB_CHECK ?=
web-check: ## Play the web player in headless Chromium, Firefox, WebKit (node)
	scripts/build-player-web.sh crates/ember-player/demo
	scripts/build-player-web.sh crates/ember-player/webcheck
	@test -d target/web-check/node_modules/playwright-core || npm install --prefix target/web-check \
		--no-save --no-package-lock --no-audit --no-fund playwright-core@$(PLAYWRIGHT_VERSION)
	node scripts/web-check.mjs $(WEB_CHECK)

# The sound of a page on wasm-bindgen (ADR-149), measured in headless
# browsers. Its tool must be the lock file's version: it is built once,
# into target/tools.
WASM_BINDGEN := target/tools/bin/wasm-bindgen
WASM_BINDGEN_VERSION = $(shell awk '/^name = "wasm-bindgen"$$/ { getline; gsub(/version = |"/, ""); print }' Cargo.lock)
SOUND_CHECK ?=
web-sound-check: ## Play tones through ember-audio-web in headless Chromium and WebKit and measure them [SOUND_CHECK="--browsers firefox"]
	@$(WASM_BINDGEN) --version 2>/dev/null | grep -qx "wasm-bindgen $(WASM_BINDGEN_VERSION)" || \
		$(CARGO) install wasm-bindgen-cli --version $(WASM_BINDGEN_VERSION) --locked --root target/tools
	$(CARGO) build --release --target wasm32-unknown-unknown -p ember-audio-web --example sound_page
	$(WASM_BINDGEN) --target web --out-dir target/web-sound-check \
		target/wasm32-unknown-unknown/release/examples/sound_page.wasm
	@test -d target/web-check/node_modules/playwright-core || npm install --prefix target/web-check \
		--no-save --no-package-lock --no-audit --no-fund playwright-core@$(PLAYWRIGHT_VERSION)
	node scripts/web-sound-check.mjs target/web-sound-check $(SOUND_CHECK)

# The browser matrix (Q7): Playwright and its browsers live in
# scripts/browser-matrix (package-lock.json pins the version).
BROWSERS ?=
browsers: ## Play four web builds in headless Chromium, Firefox, WebKit: errors fail, frame times in target/browser-matrix.md [BROWSERS="--browsers webkit"]
	@test -d scripts/browser-matrix/node_modules/playwright-core || \
		(cd scripts/browser-matrix && npm ci --no-audit --no-fund)
	cd scripts/browser-matrix && npx --no-install playwright-core install chromium firefox webkit
	node scripts/browser-matrix/matrix.mjs $(BROWSERS)

# The untouched platforms (docs/guides/untouched-platforms.md): what CI
# tries on the systems nobody has. Python 3, nothing to install.
window-check: ## Open the wgpu window on this machine and check what it shows (it takes screenshots where it may)
	$(CARGO) build -p ember-editor -p ember-player --bins
	python3 scripts/rig/window-check.py --player target/debug/ember-player

pad-check: ## Linux only: play a game with a virtual gamepad made through /dev/uinput
	$(CARGO) build -p ember-editor --bin ember-editor
	python3 scripts/rig/pad-check.py

tone-check: ## Linux only: play a tone into a PulseAudio null sink and judge the recording
	$(CARGO) build -p ember-editor --bin ember-editor
	python3 scripts/rig/tone-check.py

# File > Export copies prebuilt players found next to the editor (ADR-077).
export-players: ## Build the release editor with both players beside it, for File > Export
	$(CARGO) build --release -p ember-editor -p ember-player
	scripts/build-web.sh ember-player --crate-dir crates/ember-player --out target/release/web-player
	@echo ""
	@echo "Players ready. Start this editor to export: target/release/ember-editor"

## —— Performance (ADR-124, ADR-131) ———————————————————————————————————
# The benchmark scenes: perf/ (stress scenes, ramps, single calls), the
# kit games, the editor on a big game.
# Release build, one process per case, window hidden. Not part of `ci`:
# the numbers depend on the machine. Options in PERF (ember-editor perf --help).
PERF ?=
PERF_BIN := target/release/ember-editor
perf: ## Frame times and memory of the benchmark scenes: target/perf/perf.md [PERF="--only sprites,editor --runs 1"]
	$(CARGO) build --release -q -p ember-editor
	$(PERF_BIN) perf $(PERF)

perf-compare: ## The same, compared with this machine's baseline (perf/baselines/): fails past +25%
	$(CARGO) build --release -q -p ember-editor
	$(PERF_BIN) perf --compare $(PERF)

perf-baseline: ## Save a run as this machine's baseline in perf/baselines/ (then commit it)
	$(CARGO) build --release -q -p ember-editor
	$(PERF_BIN) perf --save-baseline $(PERF)

perf-game: ## The same numbers for a game of yours: make perf-game PROJECT=<folder> [PERF="--frames 600 --input hands.txt"]
	@test -n "$(PROJECT)" || { echo "usage: make perf-game PROJECT=<game folder> [PERF=\"--frames 600\"]"; exit 2; }
	$(CARGO) build --release -q -p ember-editor
	$(PERF_BIN) perf --game $(PROJECT) $(PERF)

# The web: the same scenes in the browser matrix (Q7), frame times from
# the page's __ember (ADR-116). Firefox does not start headless on macOS 27.
PERF_GAMES ?= perf/sprites,perf/lights,perf/particles,perf/tilemap,perf/luau,crates/ember-player/demo,crates/ember-editor/templates/platformer
PERF_BROWSERS ?= chromium,webkit
perf-web: ## The perf scenes in headless browsers: target/perf/web.md [PERF_BROWSERS=chromium,firefox,webkit]
	@test -d scripts/browser-matrix/node_modules/playwright-core || \
		(cd scripts/browser-matrix && npm ci --no-audit --no-fund)
	cd scripts/browser-matrix && npx --no-install playwright-core install $(subst $(comma), ,$(PERF_BROWSERS))
	node scripts/browser-matrix/matrix.mjs --games $(PERF_GAMES) --browsers $(PERF_BROWSERS) --frames 60 --out target/perf/web
	@mkdir -p target/perf && cp target/browser-matrix.md target/perf/web.md
	@echo "Web frame times: target/perf/web.md"

## —— Repo ———————————————————————————————————————————————————————————————
status: ## Git status + unpushed commits on every local branch
	@git status --short --branch
	@echo ""; echo "Unpushed / unmerged branches:"
	@git for-each-ref --format='  %(refname:short) %(upstream:track)' refs/heads

branches: ## Local branches not merged into main
	@git branch --no-merged main

stats: ## Lines of Rust per engine crate
	@for d in crates/* crates/ember-render/* crates/ember-audio/*; do \
	  [ -d $$d/src ] && printf "  %-34s %6s lines\n" $$d $$(find $$d -name '*.rs' -not -path '*/target/*' | xargs cat | wc -l); \
	done; true

outdated: ## Show outdated dependencies (needs: cargo install cargo-outdated)
	$(CARGO) outdated --workspace --root-deps-only

clean: ## cargo clean
	$(CARGO) clean

# —— internal guards ——
_need-crate:
	@test -n "$(CRATE)" || { echo "Missing CRATE=<name>. Crates: $(ENGINE)"; exit 1; }
