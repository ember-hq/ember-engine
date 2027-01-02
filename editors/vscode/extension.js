// The debugger is `ember-editor debug-adapter`: this only says where it is.
const vscode = require("vscode");

function activate(context) {
  context.subscriptions.push(
    vscode.debug.registerDebugAdapterDescriptorFactory("ember", {
      createDebugAdapterDescriptor(session) {
        const editor = vscode.workspace.getConfiguration("ember").get("editorPath");
        const game = session.configuration.game || session.workspaceFolder?.uri.fsPath;
        return new vscode.DebugAdapterExecutable(editor, ["debug-adapter", game]);
      },
    }),
  );
}

module.exports = { activate, deactivate() {} };
