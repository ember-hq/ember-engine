// crates/ember-script/web/wasi_shim.js
//
// Nothing to do any more. This file used to give Luau's C++ runtime its
// WASI functions and run its static constructors; both are inside the wasm
// now (crates/ember-script/src/wasi.rs).
//
// It stays for one more version, empty, so that a page which still loads
// it and a build script which still copies it keep working. Take the line
//     <script src="wasi_shim.js"></script>
// out of your page, and the copy out of your script. A page left with an
// older, full copy of this file works too: the copy finds nothing to run,
// and the console says it "is not used in the rust code".
