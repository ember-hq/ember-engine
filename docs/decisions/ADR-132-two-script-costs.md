# ADR-132: Two script costs the numbers found: a write to many nodes, the time limit's clock

Status: proposed 2026-12-27 (engine v0.5, round Q12).
Move this page to the design notes' v0.5 decisions page when it is accepted.

## Context

The measuring round (ADR-131) found two costs in the way scripts run,
both small to fix and both confirmed by a trial before this round:

1. `NodeTree::touch` is called at every property a script writes on a
   node, so that the node catches up before the frame is drawn
   (`Node::catch_up`). It kept the touched nodes in a list and looked
   through the list at each call, so one pass that wrote to `n` nodes
   cost `n²`: 50,000 sprites moved by one script took 566 ms a frame.
2. `LuaHost::with_time_limit` (the editor's Play, `ember-editor play`,
   `test` and `perf`) stops a callback that runs too long. Its hook
   read the clock at every turn of a Luau loop and at every call: an
   empty loop turn cost 20 ns.

## Decision

1. **A node knows it is touched.** Each slot of the tree has a `touched`
   mark; `touch` sets it and adds the node to the list only when it was
   not set. `catch_up` takes the list, clears its marks, then runs the
   nodes: a node touched again while it catches up joins the next list,
   as before. A node that is no longer in the tree is not added (it was
   added and skipped before). The order nodes catch up in is unchanged:
   the order of their first write.

   A set beside the list was tried first: it made the ramp a line too,
   but a write to one node cost more than before (109 ns against 93),
   where the mark costs the lookup `touch` already paid for.
2. **The clock once in 64 turns.** The hook counts its calls and reads
   the clock at every 64th. Once it has seen the deadline passed it
   says so at every turn until that entry into Luau ends, so a `pcall`
   in a loop cannot catch the error and go on (the test that guards
   this is unchanged and passes). A script is stopped at most 64 turns
   after its limit; an entry that ends within 64 turns never reads the
   clock.

Neither changes what a game sees: the same nodes catch up in the same
order, and a loop that never ends is still a script error after the
same five seconds.

## Consequences

M2 Pro, release, median of 3 runs, before (ADR-131's baseline) and
after, the same afternoon:

| | Before | After |
|---|---:|---:|
| `ramp-movers`: sprites moved by one script that fit at 60 FPS | about 6,700 | about 21,200 |
| `ramp-movers`, 1000 / 10,000 / 50,000 sprites, mean frame | 1.8 / 29.7 / 566 ms | 1.1 / 7.3 / 40.2 ms |
| `ramp-movers`, scripts at 50,000 | 542 ms | 17.9 ms |
| `luau` (3000 nodes with a script), mean work | 4.65 ms | 4.01 ms |
| Luau: one loop turn | 20.4 ns | 8.9 ns |
| Luau: a call to a Luau function | 44.5 ns | 24.6 ns |
| Luau to engine: write `node.position` | 92.3 ns | 96.3 ns |
| Engine to Luau: an empty callback | 230 ns | 236 ns |

The last two rows moved by less than runs differ. No case's allocations
changed. `make perf` is about four minutes shorter: `ramp-movers`' last
step was most of it.

`ramp-movers` at 50,000 is now 40 ms, of which the script is 18 ms (a
`vec2` and a write for each sprite), the sprites' own process 6 ms and
the draw 13 ms. What is left of ADR-131's findings, for a later round
if a game asks: the draw pass's cost and memory per node (3), the
allocations of a script callback and of a property written (4).

The baseline in `perf/baselines/macos-aarch64.json` is the one taken
after these fixes.
