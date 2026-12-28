# ADR-148: Plugins come from a git address, and a lock file keeps the commit

Status: proposed 2026-12-29 (stage 3 of the plugins, ADR-144).
Move this page to the design notes' decisions page when it is accepted.

## Context

A plugin could be added from a folder on the same computer. Sharing one
meant sending a folder, and nothing said where a game's copy came from
or whether a newer one existed.

## Decision

### An address is a git repository

Plugins → Library takes an address, and so does `ember-editor plugins
<game> add <address>`: `https://…`, `ssh://…`, `git@host:me/kit`,
`file://…`, or the page of a folder as GitHub and GitLab show it. The
repository is one plugin, or holds several in folders.

There is no registry and no store. A repository already has a history,
access rights and a place to report what is wrong.

### The computer's own `git` does it

| | the `git` program (chosen) | a git library in the editor | downloading archives |
|---|---|---|---|
| Private repositories | the person's sign-ins, ssh keys and proxies work | each to be done again | a token per host |
| Any host | yes | yes | one format per host |
| What the editor gains | nothing to ship | a large dependency | an archive reader, a web client |
| Without git installed | does not work, and says so | works | works |

Somebody who takes plugins from git nearly always has git. Players
never need it, and neither does a game that already has its plugins.

### The game keeps its copy, and `plugins.lock` keeps where it is from

Adding still copies into `plugins/<id>/`, which is committed with the
game. `plugins.lock`, beside `plugins.ron`, keeps the address, the
branch or tag asked for, the folder, the version and the commit. A game
therefore works offline, and everybody has the same copy. If the folder
is lost, Restore gets that commit again, not the newest.

The file is separate from `plugins.ron`, which the game reads and builds
ship. No build has `plugins.lock`: it may name a private repository. A
plugin added again from a folder, or removed, leaves the file.

### An update is a higher `version`, and is read before it is taken

Nothing is asked or fetched unless somebody says so. "Check for
updates" asks each address where its branch is now, and fetches only
those that moved. An update is offered when the `version` in
`plugin.ron` is higher, the same rule as for a library folder: a commit
is not a release.

What changed is the first lines of the commits that touched the
plugin's folder. What is then taken is the copy that was shown, even if
the address moved in between.

The game's copy is compared with the commit it came from. If somebody
edited it, the window says which files before Update is pressed, and
the command refuses without `--replace`. The old copy goes to the
trash, as always.

A plugin taken at a tag or a commit stays there.

### What comes from an address is not trusted

The lock file travels with a game, so an address may be somebody
else's.

- Only https, ssh and files. `git://` and `http://` can be changed on
  the way, and git's `ext::` runs commands.
- An address with a password or a token in it is refused: it would be
  committed with the game.
- The lock file is held to the same rules as what is typed.
- No hook runs, no submodule is fetched, a link in the repository
  becomes a text file, and git never stops to ask a question.

A plugin's scripts then run in the same sandbox as before. It can still
change the game's scenes when its commands are used (ADR-147), and the
window says to add only plugins one trusts.

## Not done, and why

- **Plugins that need other plugins.** No plugin does yet, and it is
  where versions start to conflict.
- **Checking for updates by itself.** Opening a game would reach the
  network and tell each host about it.
- **Merging an update with the game's own changes.** The old copy is in
  the trash, and a game under git has it too.
- **Reading a plugin's own changelog.** Commit lines exist for every
  repository; a second source can come if they prove too rough.
