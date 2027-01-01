# ADR-162: Help with writing game code

Status: proposed 2027-01-01. Round 4 of 0.6.4 ("AI and developer
together").

## Context

The script view underlines the first compile error. It has no completion
and no type checking, so a misspelled property or a wrong argument shows
only when that line runs, for a developer and for an AI.

The Luau we build with (through mlua, 0.748) has the compiler only. The
type checker is Luau's `Analysis` library, which it does not carry.

## Decision

### One description of the API

The signatures in `reference.rs` get types
(`input.axis(negative: string, positive: string) → number`). With the
classes in the `ClassDB`, a game's own included, they generate
`ember.d.luau`, the file a type checker reads. A test fails when a
function has no types, as one fails today when it has no entry.

`ember-editor types <game>` writes it into the game with a `.luaurc`, so
VS Code with luau-lsp knows the engine too.

### Luau's own checker, in the editor

A new crate, `ember-luau-analysis`, builds `Analysis` from Luau 0.748's
sources (MIT, about 4 MB, vendored). Only the editor depends on it: a
game, native or web, does not get bigger.

The build starts with a trial, because the editor would then hold Luau's
parser twice (once inside mlua). If the two clash, the checker becomes a
small program of its own that the editor starts.

### What you get

| | Developer | AI |
|---|---|---|
| Errors and warnings | underlined as you type, and listed | `check_scripts` (MCP) |
| Completion | a list under the cursor, with signature and doc | |
| What is this? | hover a name; arguments shown while typing a call | |
| In CI | `ember-editor check` fails on errors | |
| In editor scripts | `editor.check(path)` | |

### A game's own code

**Help** lists the game's modules with the `---` comments above their
functions, next to the engine's reference.

### How strict

Non-strict by default, so scripts that run today stay quiet. `--!strict`
at the top of a file, or the game's `.luaurc`, asks for more: the
standard Luau file, not a setting of our own.

## Nothing released changes shape

Underlines and the completion list are private to `TextEdit` and the
script view, behind new methods. No public type gains a field or a
variant.

## Not in this round

- Renaming a symbol across files, and going to a definition.
- Formatting code.
- Debugging: round 5.

## Done when

- Every function of the reference has types.
- A misspelled engine function and a wrong argument type are underlined
  in the script view, and `check_scripts` reports the same.
- The templates and example games check with no errors.
- Typing `input.` lists its functions with their signatures.
- The editor's build time and size are measured and written here.
