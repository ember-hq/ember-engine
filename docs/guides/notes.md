# Notes and pictures

A game's folder can hold its notes: Markdown files (`.md`), often an
[Obsidian](https://obsidian.md) vault with the design document,
decisions, logs and reference pictures. The editor lists them in the
**Project** tab, reads them rendered and lets you change them.

## Reading a note

Select a note in Project: its card shows its size and how many words it
has. **Open** (or Enter, or a double click) opens it in a tab of the
**Script** view, beside the open scripts.

A note shows as it would in Obsidian:

- the properties at its top (its frontmatter) in a small block;
- headings, **bold**, *italic*, `code`, lists and numbered lists, task
  lists with their boxes, quotes, rules and tables;
- callouts (`> [!tip] Title`), in the colour of their kind;
- code blocks in the code font;
- pictures (`![[map.png]]` or `![a map](map.png)`), at their true size or
  twice it when there is room, smaller when the column is narrow.
  `![[map.png|320]]` asks for a width.

A link opens what it names. `[[Decisions]]` finds the note of that name
anywhere in the game's folder (the one beside the note first),
`[[GDD#Loop]]` opens it at that heading and `[[#Loop]]` scrolls this
note. A path (`../art/sheet.png`) is read from the note. A link to a
picture or a script opens it in its tab, to a scene in the scene view,
and a web address opens in your browser.

## Changing a note

**Edit** shows the note's text. Type, then **Save** (⌘S or Ctrl+S).
**Read** shows it rendered again, your unsaved changes included. The tab
reads `name •` while something is unsaved. A note changed in another
program (Obsidian, say) is read again by itself when you have nothing
unsaved in it.

## Pictures

Select a picture in Project: the card shows it whole, at its true size
or a whole number of times bigger when it fits (pixel art stays sharp),
smaller and smooth when it is large. Its size is under it.

**Open** in the card (or a double click on the row) shows the picture in
its own tab:

| | |
|---|---|
| Wheel, − and + | Zoom: 1:2, 1:4 below its size, 2×, 3×… above |
| Drag | Move it |
| Double click | Its true size, or fitted again |
| Fit | Show it whole |

The picture is shown anew when its file changes on disk, so you can keep
it open while you draw.
