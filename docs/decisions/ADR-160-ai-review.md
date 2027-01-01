# ADR-160: You keep or reject an AI's changes

Status: accepted 2027-01-01. Round 2 of 0.6.4 ("AI and developer
together").

## Context

Each bridge call that edits the scene is one undo step and a line in
Output. That is not enough to stay in charge: one job is many calls, undo
goes one step at a time, and tools such as `animation_change` write files
that undo does not cover. An AI also edits scripts with its own file tools,
which the editor never sees.

## Decision

### A task, and a snapshot

A **task** is what an AI does between two of your decisions. It begins with
`start_task`, which gives a reason ("make the jump higher"), or with the
first change a client makes, named after the client.

When it begins, the editor keeps a copy of the game folder's files, and of
the open scene as it is on screen, unsaved changes included. Build and
export folders are left out. The copy sits in the editor's config folder,
not in the game.

Changes are applied at once, as today. You judge the result after.

### Review

A chip in the top bar says **claude: 4 changes**. It opens a window:

- the reason;
- each file added, changed or removed, with the changed lines for text
  files;
- for the open scene, the nodes added, removed and changed;
- **Keep**, **Reject all**, and **Reject** on one file.

**Reject** puts the files back as the copy has them and reloads what is
open. Because the copy is of the folder, this covers scripts the AI wrote
with its own tools too.

The folder cannot say who wrote a file. A file you also saved during the
task is marked **you saved this too**, and Reject all leaves it: its own
**Reject** button still puts it back.

A reject can be taken back (**Restore**) until the next task starts.

### For the AI and for scripts

| | |
|---|---|
| `start_task` | Names the job about to be done |
| `review_changes` | What has changed in the task so far |
| `editor.changes()` | The same, from Luau |

There is no tool that keeps or rejects: only you do that. The AI is told
the outcome in its next call.

## Nothing released changes shape

The review is a window of its own, not a new tab, so no released public
type gains a field or a variant.

## Not in this round

- Holding changes back until you approve them. The AI could then not play
  or test its own work.
- Rejecting single lines or single nodes.
- History across tasks: that is git's job.

## Done when

- An AI changes the scene, an animation file and a script; Reject all puts
  all three back, byte for byte.
- Keep leaves them and clears the chip.
- A file you saved during the task survives Reject all.
- The bridge guide describes it.
