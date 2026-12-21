# ADR-117: The editor's Help is one Markdown bundle, built from the repo

Status: proposed 2026-12-21 (engine v0.5, round D13).
Move this page to the design notes' v0.5 decisions page when it is accepted.

## Context

The editor had no help of its own: the node and Luau references, the
guides and the changelog lived in the repository, read on GitHub or in a
text editor. Help must work offline in a shipped editor, stay true to
the code (a node added on a branch gets its page with no extra step),
and later feed the website's docs (R2) from the same source. The design
notes are private and must never ship.

## Decision

1. **One format: plain Markdown pages and a small index.** A page is a
   Markdown text with an id that is its path in the bundle, without
   `.md`: `index`, `guides/aseprite`, `nodes/Sprite`, `api/input`,
   `changes/0.4.3`. Links between pages are relative Markdown links
   (`../nodes/Sprite.md#signals`), so the bundle written to a folder
   reads as it is in any Markdown viewer or static site tool.
2. **Sources, all public and in the repo.**
   * Nodes: generated when the bundle is built, from the class database
     the editor runs with (properties, defaults, kinds, enum names and
     property docs), the Add Node summaries and descriptions, and the
     Luau reference's signals and class methods. Nothing is listed by
     hand: a class registered by `register_builtin` or the UI gets its
     page. A test fails when a built-in node has no summary.
   * Luau API: `crates/ember-script/API.md` (made by `make script-api`),
     one page per `##` section.
   * Guides: every `docs/guides/*.md`, found by a build script.
   * Changes: `CHANGELOG.md`, one page per release section.
   Never the design notes, the vault or `docs/decisions`.
3. **Bundled at build time.** The guides, the API reference and the
   changelog are `include_str!`ed into the editor (the guide list is
   written by `build.rs`), so a shipped editor has them. Node pages are
   made at run time from the same class database the inspector uses.
   Links are rewritten when the bundle is built: a link to another
   bundled file becomes a link to its page; a link to a file that is not
   bundled (a demo script) keeps its words and loses the link.
4. **A small Markdown subset, our own reader.** Headings, paragraphs,
   lists (two levels), fenced code, tables, quotes, rules, and inline
   bold, italic, code and links. HTML comments are dropped; other HTML
   shows as text. No new dependency: the reader is a few hundred lines
   with tests, and the editor draws it with its own theme.
5. **What's new.** `help.last_seen_version` in the editor's
   `settings.json`. On opening a game, if it differs from the editor's
   version, Help opens on that version's changes (`[Unreleased]` when
   the changelog has no section for it yet) and the version is saved.
   A first start with no settings at all only saves the version.
   Screenshot and demo runs never show it.
6. **`ember-editor docs <folder>`** writes the bundle as files:
   the pages and `index.json` (each page's id, title and section). It
   is what the website (R2) will build from; the site itself is not
   built now.

## Not decided here

The website's look and hosting (R2), translations, help for a game's
own classes beyond their name, and pictures in pages (none of the
sources has any yet).

## Consequences

Help can never drift from the nodes: it is read from them. A guide is
published by adding a file to `docs/guides`. The changelog and guides
grow the editor's binary by a few hundred kilobytes. Markdown outside
the subset shows plainly rather than breaking.
