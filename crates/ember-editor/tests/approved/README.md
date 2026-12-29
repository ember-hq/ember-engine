# Approved pictures

PNG pictures (320×180) of the demo and kit games, made on macOS with
`make pictures-approve`. `picture_approval.rs` compares a fresh drawing
with each one. Do not edit them by hand: change the game, look at the
difference, then run `make pictures-approve`.
See `docs/guides/picture-tests.md`.

CI checks them on Linux only; macOS and Windows are checked locally with `make pictures`.
