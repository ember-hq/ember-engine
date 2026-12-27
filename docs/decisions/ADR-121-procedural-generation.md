# ADR-121: Procedural generation is pure functions of a seed and coordinates, set up by nodes

Status: proposed 2026-12-27 (engine v0.5, round G1).
Move this page to the design notes' v0.5 decisions page when it is accepted.

## Context

The lumberjack game (*Let's make some firewood*) wants an endless, snowy,
side-view forest made for each new game from a seed the player can see and
share: hills, soil and stone, snow by slope and wind, a pond, trees placed by
species ecology and age, rocks, bushes, the cabin's flat spot. The user
asked for this as **reusable engine nodes** that other games can use and
that can get better over time, with the game keeping only its own rules in
short Luau.

An endless world is made in chunks, as the player walks. So:

- the same seed must make the same world on every run and every machine,
  native and web (a shared seed, a save that keeps only the seed and what
  changed: ADR-092);
- a chunk must be made **alone**, from (seed, chunk coordinates), in any
  order, and meet its neighbours without seams;
- making a chunk must be fast enough not to stutter a frame.

Round T1 builds a `ChunkedTileMap` whose generation callback gets (chunk
coordinates, the chunk's rect in cells, seed) and writes cells. The
generation pieces must be usable from there, and from a few lines of Luau.

Luau's own `math.noise(x, y, z)` is in Ember's sandbox (a test checks it),
but it has no seed, one kind of noise and no octaves, and nothing places
things with spacing.

## Decision

1. **The maths is in `ember_core::procgen`**, pure: no state, no clock, no
   allocation per sample. Everything takes world coordinates, so a chunk
   callback needs nothing but the seed.
2. **`WorldSeed` is 32 bits** (it fits a Luau number exactly) with a
   seven-symbol code to show and share (`"3F7K-Q2M"`, Crockford base 32:
   no I, L, O or U; read back in any case, `O` as 0, `I`/`L` as 1). Typed
   text that is not a code or a number is hashed (FNV-1a), so `"snowy
   pines"` is a seed too.
3. **Named streams.** Everything random draws from `seed.stream("trees")`:
   a 64-bit key from SplitMix64 over the seed and the name's FNV-1a hash.
   A stream is a key, not a position: asking it about the same coordinates
   always gives the same answer, in any order. Adding a stream later never
   changes what an older one gives. Coordinates are mixed in with the
   SplitMix64 finalizer; a sequence of numbers comes from PCG32
   (`stream.rng_at2(cx, cy)`: a chunk's own generator).
4. **Noise without float traps.** Value and gradient (Perlin-style) noise in
   1D and 2D, fBm (octaves, lacunarity, gain), ridged, and domain warp. The
   lattice is hashed with integers; the rest is `+ - * /` and `floor` on
   `f64`, which IEEE 754 rounds the same everywhere (Rust does not fuse them
   into FMAs on its own). No `sin`, `exp`, `powf`: their results differ
   between math libraries. Gradients are eight constant unit vectors; fades
   are the quintic polynomial. `f64` keeps the lattice exact far from the
   origin (tested at 10⁹).
5. **Scatter without seams: Matérn type II thinning.** Candidates come from
   a fixed grid over the whole world (cell `c`, try `t`: `hash(stream, c,
   t)`). A rule gives each one a kind and radius, or drops it. A candidate
   is kept when **no other candidate of higher priority** is closer than the
   larger of their two radii. That looks only at candidates within the
   largest radius, so a chunk generates its range plus that margin and
   decides its points exactly as the whole world would. Points are kept in
   half-open ranges `[x0, x1)`, so chunks partition the world. The cost:
   the typical gap is about 1.5 to 2 radii, looser than a packed
   Poisson-disc set (Bridson), which would need a sequential order and so
   could not be made chunk by chunk. More tries per cell pack it closer.
6. **Rules are data.** A `KindRule` has a radius, a weight and allowed
   spans of the ground's height, slope, relief (higher than the ground
   around: a crest above 0, a sheltered hollow below), depth below the
   ground (area scatters), a noise mask, and an age span with a bias
   (`u / (u + (1 − u) b)`: no `powf`). A spot keeps the kinds it fits and
   picks one by weight with its own hash. Birch on open ground, pine on dry
   crests, oak in hollows are three rules (the tree study, sections 5 and 6).
   Each point carries a stable 64-bit `id` (hex in Luau), to save what
   happened to it.
7. **Ground helpers.** `ground_at` (height, slope, relief), `cover_depth`
   (snow or sand by slope and wind: none from `max_slope` up, heaped on the
   lee side), `flattest` (where to put a cabin) and `flatten` (hold a
   stretch level, easing back over a blend).
8. **Four nodes set it up in a scene**:
   - `WorldSeed` (group Node): `seed`. `world:code()`,
     `world:set_text(t)`. The first one in the scene is the seed of every
     layer and scatter; none means seed 0.
   - `NoiseLayer` (Node2D): `stream`, `kind`, `feature_size` (the noise's
     scale: `scale` is the transform's), `octaves`, `lacunarity`, `gain`,
     `ridged`, `warp`, `amplitude`, `offset`, `flats` (each a `(centre x,
     half width)` held level) and `flat_blend`. Its **preview** draws it in
     its own space (None, Line, Ground filled below, or a Field of cells),
     over `preview_size` or the camera's view (`follow_camera`), so a
     designer tunes it by eye in the editor and sees it in the game. The
     game's terrain can simply be a Ground preview.
   - `Scatter2D` (Node2D): `stream`, `mode` (Line, Area), `ground` (a path
     to a `NoiseLayer`), `region` or `follow_camera`, `tries`, `cell`,
     `relief_reach`, `slope_step`, `keep_out` (x ranges), `preview`.
   - `ScatterKind` (Node) under a `Scatter2D`: one kind's rule, its `mask`
     (a path to a `NoiseLayer`) and a preview marker (Dot, Tree, Rock).
   Nodes read the seed from the tree each frame (a node cannot see another
   while drawing), so a changed seed moves everything on the next frame.
9. **Luau**: a pure `procgen` table that works anywhere (`noise`, `random`,
   `hash`, `scatter`, `code`, `seed`, `cover`, `flattest`), and the nodes'
   methods: `layer:sample(x)`, `layer:sample2(x, y)`, `layer:noise()` (a
   noise object to sample fast in a loop), `scatter:points(x0, x1, y0?,
   y1?)`. These read the scene's seed at the call, not the frame's.
10. **The chunk interface** (for T1's `ChunkedTileMap` or a game): a chunk
    callback receives the seed and the chunk's rect and calls the pure
    functions with world coordinates: `Noise::fill1` / `fill2` for rows of
    cells, `Scatter::points` / `ScatterSetup::points` for the chunk's
    range, `Stream::rng_at2(cx, cy)` for anything else. No hook in
    `tiles.rs` was needed; T1 only has to pass the seed (a `WorldSeed`
    node's, via `ember_scene::world_seed(tree)`) to its callback.

## How it is checked

- Golden numbers: SplitMix64, FNV-1a and PCG32's reference output, and
  `procgen::fingerprint(seed)`, a hash of noise of both kinds and a scatter
  for four seeds. A change to any of them changes every saved world, so the
  test fails until the numbers are changed on purpose.
- **Native and web agree**: the fingerprints, built for `wasm32-unknown-
  unknown` and run in Node, match the native ones (2026-12-27, macOS arm64
  native vs Node 22 wasm).
- Chunks: line and area scatters made chunk by chunk equal the whole, in
  Rust, through the nodes, and from Luau.
- The procgen check game (`crates/ember-player/procgencheck`) and two
  approved pictures.
- Editor previews (G2): `ember-scene/tests/procgen_preview.rs` and
  `ember-editor/tests/app_procgen.rs` check that the edit view uses the
  scene's seed, that its points and drawing equal a game's for the same
  view, that unchanged settings make nothing again, that a dragged slider
  remakes the preview every frame, and that the file saves unchanged.

Speed (release, Apple M-series, one core): 1D noise with 4 octaves about
22 ns a sample; a 64 × 64 chunk of 2D noise, 4 octaves, about 0.18 ms; a
512-pixel stretch of a three-kind tree scatter on noise ground about
0.03 ms; a dense 256 × 256 area scatter (radius 6, 305 points) about 1 ms.

## Editor previews (v0.5 G2)

No `process` runs in the editor's edit view, and a node cannot see
others while it draws, so in G1 a `NoiseLayer` previewed with seed 0 and
a `Scatter2D` showed nothing until Play. G2 resolves the scene in the
document layer, the way T1's endless tile maps stream their chunks:

- Each editor frame (not while playing), `Document::preview_procgen(view)`
  finds the `NoiseLayer`s and `Scatter2D`s (from the memoized node list),
  reads the scene's `WorldSeed` once, and calls
  `ember_scene::preview_procgen_of` with the edit view in scene units.
  `NoiseLayer::edit_preview(seed, view)` and the scatter's own update set
  the seed, the followed window and the points, exactly as `process` does
  in a game, through the same code (`snap_range`), so the edit view shows
  the game's points for the same view (a test compares them, and the
  drawn triangles, vertex for vertex).
- **Cache by value, not by revision**: each node keeps what it made with
  its key (the concrete noise or the whole `ScatterSetup`, the snapped
  range, the overlay flag) and makes it again only when the key differs:
  a setting it reads, the seed, or the view crossing a step (the
  preview's `preview_step`, 256 px for a scatter). Comparing a key costs
  microseconds, so idle frames and pans inside a step are free, and any
  change, from the inspector, a script, undo or the MCP bridge, is seen
  without the editor having to know which properties matter. A count of
  remakes (`preview_remakes()`) lets tests prove nothing is made again.
- **Chunks and a frame budget**: a `Scatter2D` keeps its points by chunk
  of 256 px (cut to its range; a Line's run along x only) and puts them
  back together in the order the whole range gives, which the core's
  seamless chunks make exact. A pan makes only the chunks it brings in.
  After a change, the editor gives the scatters 6 ms a frame
  (`PROCGEN_BUDGET`): chunks nearest the middle are made first, the rest
  on the next frames, and their older points stay shown meanwhile, so a
  slider dragged over a big Area scatter never stalls the editor. The
  scene crate takes the budget as an `out_of_time` callback and reads no
  clock (it runs on the web too); a game makes every chunk at once.
- A very wide edit view (zoomed far out) is cut around its centre: 256
  cells across a Field, 2048 points along a line, 8192 px a side for a
  scatter, so the edit view stays fast at any zoom. Games are not cut.
- Dragging an inspector slider is a gesture that sets the value every
  frame; the next frame's preview remakes what it reads (the inspector
  asks in one frame, the editor applies it in the next). The editor keeps
  the last remake's time in `EditorApp::procgen_ms`.
- Timings (release, Apple M-series, while other builds ran): a 1280 × 720
  view with a 4-octave Ground layer, a Field layer, a three-kind tree
  scatter and a radius-10 Area stone scatter, both with rule overlays:
  idle frames under 1 µs; dragging the ground's `feature_size` at most
  about 7 ms a frame (the stones fill over two frames); dragging a pine's
  `radius` under 5 ms; panning 10 px a frame 0.6 ms on average, 3 ms when
  a step brings new chunks. The editor test's simple forest: 0.02 ms for a
  radius drag, 0.06 ms for the ground's amplitude.
- **Inspector**: a `NoiseLayer` shows a thumbnail (its line, filled like
  Ground, or its 2D field in greys) over its preview size with the
  scene's seed, updated in place on each edit; a `WorldSeed` shows its
  code with Copy, New seed (a clock-mixed SplitMix64, one undo step) and a
  field taking a code, a number or any word (Use or Enter).
- **Rule overlay**: `Scatter2D.preview_rules` (a saved property, off by
  default, so old scenes save as they were) tints, in each kind's colour,
  a band under the ground where its rules and mask allow it, and the
  keep-out ranges in red (cells for an Area scatter). It is a node
  property rather than an editor toggle so it needs no new command or
  menu, works per scatter, and shows while playing too. The core's
  `Scatter::allowed_at(x, y, surface)` answers it with the same checks
  the scatter uses (the fingerprints did not move).

## Consequences

- Worlds are stable across versions only while the golden numbers hold:
  changing the hash, the noise or the scatter order is a breaking change
  for saved seeds, and needs a changelog line.
- Neighbour rules are local spans, not "near another birch" (that would
  need an order and break chunks). Soft preferences (a weight that grows
  with a mask) are a natural next step, as is a seamless Poisson-disc
  variant with denser packing, and simplex noise.
- `Scatter2D` places markers, not scenes: a script spawns scenes at the
  points (`tree.spawn`), chunk by chunk. Spawning from the node needs the
  class database inside a node's `process`, which the engine does not hand
  to nodes today.
- The ground, pond, soil layers and snow of the lumberjack game are its
  own short Luau over these pieces (see the guide).
