# Winc integrations

The `dev` branch implements the native ChatGPT pane for the
[ChatGPT Coding Assistant](https://github.com/reynold-lariza/winc-plugins/tree/main/plugins/chatgpt).
[Gitea Workspace](https://github.com/reynold-lariza/winc-plugins/tree/main/plugins/gitea) uses
the standard v1 plugin API and works in stock Winc 0.3.978 as well as this fork.

On macOS, run `cargo xtask app` to package the editor. In Winc, use **Settings → Plugins → Add Plugin**
with `https://github.com/reynold-lariza/winc-plugins.git`, a plugin folder, or an installable ZIP.
Both plugins need Python 3.10 or later. The assistant uses the official Codex CLI and was tested
against app-server version `0.179.0`.

Open a local project and click **ChatGPT** in the Winc toolbar. The conversation opens in an independent right dock, beside the source. Use the composer to ask about code or request changes with **Edit**. Add a selection from the
editor's context menu, then send it with your draft. **Model**, **Reasoning**, and **Options** control the next turn. Type `/` for the command menu. **Review** opens a diff. After you confirm
**Apply**, Winc makes undoable changes to unsaved buffers.

Winc's `output: integration` target starts a bounded JSONL session through `winc-plugin-host`.
A command can select the native assistant view with `INTEGRATION_VIEW=assistant`. The app owns
the composer, conversation controls, native confirmations and edit application. Service-specific
code lives in the plugin repository. The transport uses inherited stdio and stops when its tab,
workspace, plugin or settings change.

Each edit proposal is confined to the current local workspace and checked as a group before any
buffer changes. Winc rejects symlink destinations, stale bases, external conflicts, read-only documents
and destinations open in another window. Save uses Winc's usual editor workflow. Deletion and rename
proposals, inline completions and remote assistant sessions are outside the current scope.

Run `cargo xtask test --all` and `cargo clippy --workspace --all-targets --locked -- -D warnings`
for native validation. The assistant interaction test opens the pane, attaches a selection, sends
a prompt through a fixture helper, reviews a diff and applies a change to an unsaved buffer.
The plugin repository documents authentication and its own checks.
