# Test files from `aseprite-test-data`

These files come from the crate `aseprite-test-data` 0.1.0 by MaulingMonkey
(https://crates.io/crates/aseprite-test-data), made with Aseprite 1.2.25.
The crate is licensed `Apache-2.0 OR MIT`; we use it under the MIT option
(its text is in `LICENSE-MIT`, copyright 2020 MaulingMonkey).

Copied unchanged, from its `data/1.2.25/_src` (the `.aseprite` files) and
`data/1.2.25/hash` (the sheets the Aseprite program exported from them,
`*.aseprite.png`, and `complex.aseprite.json`, its description of them):

- `complex.aseprite` (2509 bytes): 9 frames, 25 layers, blend modes, tags, slices
- `basic-rgba-1x1-green-srgb.aseprite` (562 bytes)
- `basic-grey-1x1-white.aseprite` (1014 bytes)
- `basic-indexed-1x1-transparent.aseprite` (556 bytes)

It is not a Cargo dependency: only these files are kept, for
`tests/real_files.rs`.
