# Ember debugging for VS Code

Breakpoints and stepping in a game's Luau scripts. The work is done by
`ember-editor debug-adapter`; this extension tells VS Code how to start it.

To try it, copy this folder to `~/.vscode/extensions/ember-debug`, restart
VS Code, open a game folder and start "Play the game" from Run and Debug.
Set `ember.editorPath` if `ember-editor` is not on your `PATH`.

It is not published to the Marketplace, and has not yet been tried in VS
Code itself: the adapter it starts is tested against a real game.
