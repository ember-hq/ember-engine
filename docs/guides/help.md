# Help in the editor

The editor has its own documentation, and it works **offline**: every
node, the Luau API, the guides and the release notes are built into the
editor. Nothing is fetched from the web.

## Open it

- **F1** opens Help. With a node selected, it opens that node's page:
  what it does, its properties, its signals and its methods.
- **Help › Help** does the same as F1.
- **Help › What's New** shows the changes of the editor version you run.
- **Help › All Changes** lists every release.

After an update, the first game you open shows **What's new** once. Close
it with Esc; it does not come back until the next version.

## Find a page

The list at the left has every page, by part: **Start**, **Guides**,
**Luau API**, **Nodes** and **Changes**. Type in the search to rank them:
a page whose title matches comes first, then pages that use all your
words.

| Key | |
|---|---|
| ↑ ↓ | The page above or below in the list |
| Page Up, Page Down | Scroll the page |
| Alt+← | Back (or the **Back** button) |
| Esc, F1 | Close (or the ×, or a click beside the window) |

A link opens its page. A web address opens in your browser.

## Where the pages come from

Help is made from the engine's own files, so it is never out of date:

| Part | Made from |
|---|---|
| Nodes | The node classes themselves: the same properties, defaults and descriptions the inspector shows, and the signals and methods scripts use. |
| Luau API | `crates/ember-script/API.md` (`make script-api` writes it). |
| Guides | Every file in `docs/guides`. |
| Changes | `CHANGELOG.md`, one page per release. |

A node added to the engine gets its page by itself. A test fails when a
built-in node has no summary or a property has no description, so every
page has words.

## The pages as files

`make help-docs` (or `ember-editor docs <folder>`) writes every page as a
Markdown file, with `index.json` listing them:

```text
target/help/index.md
target/help/guides/aseprite.md
target/help/nodes/Sprite.md
target/help/api/input.md
target/help/changes/0.4.3.md
target/help/index.json      each page's id, title, hint and part
```

Links between pages are relative (`../nodes/Sprite.md`), so the folder
reads in any Markdown viewer. The website's docs will be built from it.

## Writing for Help

Help reads a plain part of Markdown: headings, paragraphs, lists (two
levels), fenced code, tables, quotes, rules, and **bold**, *italic*,
`code` and links. Link another guide by its file name
(`[the web export](export-web.md)`), a heading with `#` (`#a-ci-job`).
A link to a file that is not in Help (a demo script) shows as plain
words. The decisions behind this are in ADR-117.
