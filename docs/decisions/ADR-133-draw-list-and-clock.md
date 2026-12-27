# ADR-133: The draw pass keeps its list, and the clock is read only to time

Status: proposed 2026-12-27 (engine v0.5, round Q13).
Move this page to the design notes' v0.5 decisions page when it is accepted.

## Context

Finding 3 of the measuring round (ADR-131): the draw pass cost about
0.13 µs a node even for nodes that draw nothing (13 ms for 100,000),
asked the allocator for about 630 bytes a node each frame, and the
process peaked at 1.4 GB for 100,000 plain nodes. The cause was not
known.

Two measurements found it:

- **What the program holds.** The counting allocator now also counts
  what is given back, so `perf` can say the bytes held after a frame. A
  ramp gives them for each step: 100,000 plain nodes held 33 MB, about
  280 bytes a node. The 1.4 GB was not held: it was the allocator's
  churn.
- **A sample of the running case** (macOS `sample`, 6 s of the
  100,000-node step). Of 1782 samples in `NodeTree::draw`, 1649 were in
  `ember_core::perf::now()`: reading the clock.

## Decision

1. **`draw` keeps its list.** `NodeTree::draw` walks the tree into a
   list of draws (two a node: its `draw` and its
   `draw_after_children`), sorts it by layer and z, and draws it. The
   list was made anew each frame, growing from nothing, and sorted with
   a stable sort, which needs a second list. It is now kept by the tree
   from one frame to the next (behind a lock, as `draw` takes `&self`;
   given back when the tree has shrunk to a quarter), and sorted only
   when the walk left it out of order, with a sort that needs no second
   list. The order is the same: no two draws compare equal (their place
   in the walk is the last key), so the two sorts agree.
2. **The clock only to time.** The profiler times UI nodes apart, in
   `draw` and in each node callback, as `start.and(now())`:
   `Option::and` takes a value, so `now()` ran for every draw and every
   callback, profiler on or not. Both are `and_then(|_| now())`.
3. **`perf` says what is held.** `alloc_count::live()`; a ramp's steps
   have `heap_mb`, the report a *Held* column and `A node holds about N
   bytes`.

Not done: a smaller item (it is about 128 bytes; the kept list is 26 MB
for 100,000 nodes), no `draw_after_children` item for nodes that have
none, one walk instead of four passes over the list. The walk is now
about 0.09 µs a node; the demo game has 1446 nodes, so that is 0.13 ms
of its 3.4 ms of draw, and its draw's time is elsewhere (about 200 draw
calls, lights, text). That is where the next measurement should look.

## Consequences

M2 Pro, release, median of 3 runs, before (ADR-132's baseline) and
after. The machine was busy for the runs after (a load of 10 to 14):
the memory and the allocations do not depend on it, the times do, and
the cases this round does not touch read 20 to 30% slower in the same
run (`luau`'s work: 4.0 to 5.2 ms). The baseline is not retaken here.

| | Before | After |
|---|---:|---:|
| `ramp-nodes`, 100,000 nodes: peak memory | 1409 MB | 147 MB |
| `ramp-sprites`, 50,000 sprites: peak memory | 823 MB | 186 MB |
| `ramp-nodes`: asked of the allocator a frame | 63.4 MB | under 1 kB |
| `ramp-sprites`: asked a frame | 35.5 MB | 1.0 MB |
| `sprites` (4000): asked a frame | 2.6 MB | 107 kB |
| `luau` (3000 scripted nodes): asked a frame | 2.8 MB | 0.5 MB |
| `ramp-nodes`, 100,000 nodes: mean work (busy machine after) | 13.2 ms | 9.2 ms |
| `ramp-sprites`, 50,000: mean work (busy machine after) | 16.9 ms | 15.8 ms |

Held at the last step, with the kept list in it: 59 MB for 100,000 plain
nodes, 84 MB for 50,000 sprites.

Every approved picture draws as before (compared exactly on macOS: the
same one picture differs by one level in 37 pixels as on `main`).
