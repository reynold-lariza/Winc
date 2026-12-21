# Fork integration support

The `dev` branch of this fork implements the native host for `reynold.gitea` and `reynold.chatgpt`.
Their source, installation instructions, current status, protocol and roadmap live in
[reynold-lariza/winc-plugins](https://github.com/reynold-lariza/winc-plugins).

Build with `cargo build --release -p winc` using the repository's Rust toolchain. Install the
plugins through Settings → Plugins → Add Plugin using the plugin repository's Git URL, a local
folder, or a ZIP made with `winc plugin pack`. Python 3.10+ is required by these two companions.
ChatGPT also requires the official Codex CLI; the tested protocol version is `0.179.0`.

This host extends the v1 manifest with `output: integration`. Numeric version `0.3.978` alone does
not establish compatibility: upstream builds without this code reject the new target. Existing
v1 command targets retain their behavior. The fork's schema includes the new target.

`winc-plugin-host` owns bounded JSONL process sessions. `app/plugins/integration` owns native
Markdown tabs, confirmed control links and reviewed editor proposals. Service-specific API and
authentication code stays in the plugin repository. Companions use private inherited stdio;
there is no unauthenticated localhost editor API or embedded web renderer.

The host limits messages and queues, sanitizes inherited environments, masks configured secrets
in views and stops sessions when their tab/workspace/plugin/settings change. Unix sessions use a
separate process group; teardown allows EOF/termination cleanup before a final kill. Windows uses
process-tree termination. These controls do not sandbox a trusted plugin's direct program.

Editor proposals are confined to the current local workspace and checked as a group before any
buffer edits. Symlinks, stale bases, external conflicts, read-only documents and destinations open
in another window are rejected. Application uses normal undoable changes and leaves files unsaved.
There is no direct disk write, deletion/rename support, shared cross-document undo unit or remote
integration execution in this preview.

Validation includes the native build, workspace tests, clippy with warnings denied, the project's
layer/file-size checks, live-helper tab tests and edit-proposal/process-lifecycle regression tests.
The existing test-only SSH connection helper was moved into its test module to keep `remote.rs`
within the pre-existing file-size limit; production SSH behavior is unchanged.

The plugins are initial previews. Real personal-token onboarding, completed OAuth/device login,
live model requests and Linux/Windows interactive acceptance remain to be completed. See the
[implementation ledger](https://github.com/reynold-lariza/winc-plugins/blob/main/docs/IMPLEMENTATION.md).
