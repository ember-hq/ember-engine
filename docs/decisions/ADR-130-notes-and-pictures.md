# ADR-130: A game's notes and pictures in the editor

Status: proposed 2026-12-27 (engine v0.5, editor round N1).
Move this page to the design notes' v0.5 decisions page when it is accepted.

## Context

A game's folder often holds its notes: an Obsidian vault of Markdown
files (the GDD, decisions, logs, research) with level sheets and
reference pictures beside them. The editor's Project tab did not list
`.md` files at all, so those folders looked empty, and a picture in the
selection card was drawn at its own size inside a 56 px box: a 640 × 360
sheet showed only its top-left corner, blown up, blurred and cut by the
card. Long file names also ran into the size beside them.

## Decision

1. **Notes are files the editor knows.** `.md` (and `.markdown`) lists
   in the Project tab as a *note*, with its own colour (`file_note` in
   the theme). Its card counts its words; Open, Enter or a double click
   opens it.
2. **They open in the script view, rendered.** The script view's tab row
   holds every open text file, note and picture. A note reads rendered;
   **Edit** shows its text in the code editor (in one colour, no Luau
   check) and **Read** renders it again, unsaved changes included. Save,
   Reload and Open outside work as for a script, and a note changed on
   disk is read again when nothing is unsaved.
3. **The same Markdown reader as Help (ADR-117), widened.** No new
   dependency: `parse_note` adds what a vault writes to the subset:
   frontmatter as a property block, `%%comments%%` dropped,
   `[[wikilinks]]` (with `#heading` and `|alias`), pictures
   (`![alt](a.png)`, `![[a.png]]`, a width after `|`), callouts
   (`> [!tip] Title`, coloured by Obsidian's groups of kinds), task
   lists, lists nested four deep and indented with tabs, and a table
   whose head is empty drawn without a head row. Help's own pages read
   as before. A note's headings are a step larger than Help's.
4. **Links lead where Obsidian leads.** A wikilink names a note
   anywhere in the game's folder: the one in the note's own folder wins,
   then the shortest path. A Markdown link is a path from the note
   (`%20` read as a space), else a name. A link opens the note (scrolled
   to its heading), a picture or script in its tab, a scene, sprite
   sheet or tile set in its editor, any other file selected in Project;
   a web address opens in the browser.
5. **Pictures are drawn true.** A picture is decoded by the editor
   itself (whatever the game's import filter for it) and drawn from
   two kinds of texture: the picture with nearest sampling when it is
   drawn at least its own size, and a chain of halved copies (each pixel
   the alpha-weighted mean of four) sampled smoothly when smaller. The
   card's preview spans the card, takes the picture's shape (72 to
   176 px high), fits it whole times when it fits and centres it, on a
   checkerboard when it has see-through pixels; it never draws past the
   card. In a note a picture is drawn at most twice its size in whole
   steps, or the width the note asks for, smaller when the column is
   narrower. Open on an image (or a double click) shows it in a tab:
   the wheel and − / + zoom in halves below one and whole steps above
   (to 8×, then doubling to 64×), a drag pans, a double click toggles
   its true size, Fit fits it again; a picture changed on disk is shown
   anew.
6. **A row's name never touches its detail.** The name and its dim
   detail (an image's size, a sound's length) are one line: when the
   row is too narrow the detail goes first (the card shows it), then
   the name is cut with "…" before its extension.

## Not decided here

Embedding one note in another (`![[Note]]`), block references, tags as
links, highlights (`==x==`), strikethrough, folding callouts, HTML in
notes, other picture formats than PNG, search across notes and
creating notes from a template.

## Consequences

A game's design notes sit beside its scenes and read as they do in
Obsidian, without leaving the editor. Pictures in the card, a note or
their tab stay crisp at whole scales and smooth when smaller. A
picture's decoded copy and its textures are held only while it shows
(released at the next draw after it is swapped out). Markdown outside
the subset shows as text, never as an error.
