//! 验证后台插件命令对文档和保存流程的影响。

use winc_config::plugin::Permission;
use winc_editor::shell::BackgroundOutput;

use super::*;

fn enable(app: &mut App, dir: &Path, commands: &str) {
    enable_with(app, dir, &format!(r#"{{"commands":{commands}}}"#));
}

/// 启用只有 `contributes` 的插件。
fn enable_with(app: &mut App, dir: &Path, contributes: &str) {
    let root = dir.join("plugins");
    manifest(
        &root,
        "commands",
        &format!(
            r#"{{
                "id":"commands","name":"Commands","version":"1.0.0","winc":">=0.2.0",
                "permissions":["process"],"contributes":{contributes}
            }}"#
        ),
    );
    app.config.plugins_enabled = Some(true);
    app.config.plugins_active.insert("commands".into(), true);
    app.state
        .approve_plugin("commands", "1.0.0", &[Permission::Process]);
    app.receive_plugins(Some(Arc::new(PluginCatalog::load(root, &[], || true))));
}

fn finish(app: &mut App, stdout: &str) {
    let run = app
        .plugin_runtime
        .command_runs
        .background
        .pop_front()
        .unwrap();
    let done = run.command.finish(
        run.entry.config.name,
        run.problems.as_ref(),
        BackgroundOutput {
            stdout: stdout.into(),
            cut: false,
            failure: None,
            exit: winc_editor::shell::BackgroundExit::Code(0),
        },
    );
    app.finish_background_plugin_command(done);
}

#[cfg(unix)]
#[test]
fn native_integration_reuses_its_tab_and_stops_when_disabled() {
    let dir = search_folder("native-integration");
    let mut app = app_with(&dir, false);
    let script = r##"while IFS= read -r message; do printf '%s\n' '{"type":"view","markdown":"# Integration fixture\n\n[Ping](winc-integration:commands/ping)"}'; done"##;
    let commands = Json::Array(vec![Json::object([
        ("id", Json::String("open".into())),
        ("title", Json::String("Integration fixture".into())),
        ("command", Json::String("/bin/sh".into())),
        (
            "args",
            Json::Array(vec![Json::String("-c".into()), Json::String(script.into())]),
        ),
        ("shell", Json::Bool(false)),
        ("in", Json::String("background".into())),
        ("output", Json::String("integration".into())),
    ])])
    .compact();
    enable(&mut app, &dir, &commands);
    assert!(app.run_plugin_command(0));
    let document = app.editor.active().unwrap().id;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        app.poll_integration("commands");
        if matches!(&app.editor.active().unwrap().reading, Some(winc_editor::Reading::Ready(text)) if text.contains("Integration fixture"))
        {
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(app.editor.active().unwrap().reading.is_some());
    assert!(app.open_integration_link("winc-integration:commands/ping"));
    assert!(app.run_plugin_command(0));
    assert_eq!(app.editor.active().unwrap().id, document);
    app.config.plugins_active.insert("commands".into(), false);
    app.refresh_plugins();
    assert!(app.open_integration_link("winc-integration:commands/ping"));
    app.close_documents(&[document]);
    assert!(app.editor.document(document).is_none());
    delete_for_test(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn assistant_dock_never_becomes_an_editor_tab_and_reviews_edits() {
    use crate::app::plugins::integration::AssistantAction;
    use winc_config::plugin::ButtonLocation;
    let dir = search_folder("assistant-workflow");
    let path = dir.join("invoice.py");
    winc_backend::fs::write(&path, "def invoice_total(items):\n    return sum(items)\n").unwrap();
    let mut app = app_with(&path, false);
    app.split_editor(winc_editor::panes::Axis::Column);
    let original_panes = app.editor.panes.tree.panes();
    let root = app.editor.root().unwrap().to_string_lossy();
    let view = |markdown: &str, status: &str| {
        Json::object([
            ("type", Json::String("view".into())),
            ("markdown", Json::String(markdown.into())),
            (
                "assistant",
                Json::object([
                    ("signedIn", Json::Bool(true)),
                    ("busy", Json::Bool(false)),
                    ("status", Json::String(status.into())),
                    ("follow", Json::Bool(true)),
                    ("model", Json::String("Fixture model".into())),
                    ("effort", Json::String("High".into())),
                    ("permission", Json::String("Ask approval".into())),
                    (
                        "choices",
                        Json::parse(r#"{
                            "efforts": [
                                {"title":"Model default","action":"efforts:auto","selected":false},
                                {"title":"High","action":"efforts:high","selected":true,
                                 "detail":"Greater reasoning depth for complex problems"},
                                {"title":"Low","action":"efforts:low",
                                 "detail":"Faster responses with lighter reasoning"}
                            ],
                            "approvals": [
                                {"title":"Ask for approval","action":"approvals:on-request","selected":true},
                                {"title":"Sandboxed · no prompts","action":"approvals:never",
                                 "detail":"Run inside the sandbox and deny escalation requests."},
                                {"title":"Full access (YOLO)","action":"approvals:full-access",
                                 "detail":"Edit commands run outside the sandbox without asking."}
                            ]
                        }"#).unwrap(),
                    ),
                    (
                        "commands",
                        Json::Array(vec![Json::object([
                            ("name", Json::String("status".into())),
                            (
                                "description",
                                Json::String("Show current session details".into()),
                            ),
                        ])]),
                    ),
                ]),
            ),
        ])
        .compact()
    };
    let open = view(
        "## What are you working on?\n\nAsk a question below, or add a selection from your editor.",
        "Ready",
    );
    let answer = view(
        "**You**\n\nWhat does this function return?\n\n**Assistant**\n\nIt adds the item amounts and returns their total. An empty list returns zero.",
        "Ready",
    );
    let status = view("## Session status\n\nReasoning effort: high", "Ready");
    let low = view(
        "**You**\n\nWhat does this function return?\n\n**Assistant**\n\nIt adds the item amounts and returns their total. An empty list returns zero.",
        "Reasoning updated",
    ).replace(r#""effort":"High""#, r#""effort":"Low""#);
    let changes = view(
        "**Assistant**\n\nI prepared a type annotation for the return value. Review the change before applying it.",
        "Changes ready",
    );
    let proposal = Json::object([
        ("type", Json::String("proposal".into())),
        ("root", Json::String(root.into_owned())),
        (
            "files",
            Json::Array(vec![Json::object([
                ("path", Json::String("invoice.py".into())),
                (
                    "base",
                    Json::String("def invoice_total(items):\n    return sum(items)\n".into()),
                ),
                (
                    "text",
                    Json::String(
                        "def invoice_total(items) -> int:\n    return sum(items)\n".into(),
                    ),
                ),
            ])]),
        ),
    ])
    .compact();
    let script = format!(
        "while IFS= read -r message; do case \"$message\" in \
         *'\"action\":\"slash\"'*'\"PLUGIN_PROMPT\":\"/status\"'*) printf '%s\\n' '{status}';; \
         *'\"action\":\"efforts:low\"'*) printf '%s\\n' '{low}';; \
         *'What does this function return?'*'def invoice_total'*) printf '%s\\n' '{answer}';; \
         *'Add an integer return type'*) printf '%s\\n' '{proposal}' '{changes}';; \
         *'\"action\":\"applied\"'*) printf '%s\\n' '{changes}';; \
         *) printf '%s\\n' '{open}';; esac; done"
    );
    let command = |id: &str, attachment| {
        let mut command = vec![
            ("id", Json::String(id.into())),
            ("title", Json::String("ChatGPT".into())),
            ("command", Json::String("/bin/sh".into())),
            (
                "args",
                Json::Array(vec![
                    Json::String("-c".into()),
                    Json::String(script.clone()),
                ]),
            ),
            ("shell", Json::Bool(false)),
            ("in", Json::String("background".into())),
            ("output", Json::String("integration".into())),
            (
                "env",
                Json::object([
                    ("INTEGRATION_VIEW", Json::String("assistant".into())),
                    ("PLUGIN_ACTION", Json::String(id.into())),
                ]),
            ),
        ];
        if attachment {
            command.push(("stdin", Json::String("selection".into())));
        }
        Json::object(command)
    };
    enable_with(
        &mut app,
        &dir,
        &format!(
            r#"{{"commands":{},"buttons":[{{"command":"toggle","where":"statusBar","icon":"winc:generate","title":"ChatGPT · Show or hide"}}]}}"#,
            Json::Array(vec![
                command("open", false),
                command("attach", true),
                command("toggle", false)
            ])
            .compact()
        ),
    );
    let source = app.editor.active().unwrap().id;
    let source_pane = app.editor.panes.focused;
    let press_status = |app: &mut App| {
        paint(app);
        let (rect, _) = app.plugin_button_rects(ButtonLocation::StatusBar)[0];
        click(app, (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0));
    };
    press_status(&mut app);
    let wait = |app: &mut App, expected: &str| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            app.poll_integration("commands");
            if app
                .assistant_reading()
                .is_some_and(|text| text.contains(expected))
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "No response containing {expected:?}"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    let paint_transcript = |app: &mut App| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !app.assistant_markdown_current() {
            paint(app);
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        paint(app);
    };
    wait(&mut app, "What are you working on?");
    assert!(app.plugin_button_active(ButtonLocation::StatusBar, 0));
    assert_eq!(app.editor.panes.focused, source_pane);
    assert_eq!(app.editor.panes.tree.panes(), original_panes);
    assert_eq!(app.editor.pane_tabs(source_pane).0, vec![source]);
    assert_eq!(app.editor.active().unwrap().id, source);
    assert!(app.assistant_area().x >= app.layout.editor.right());
    paint_transcript(&mut app);
    shoot_if_asked(&mut app, "dock-ready");
    app.assistant_field().unwrap().set_text("/sta");
    let popup = app.assistant_layout().unwrap().menu;
    assert_eq!(popup[0].name, "status");
    shoot_if_asked(&mut app, "dock-slash");
    use winit::keyboard::{Key, NamedKey};
    assert!(app.assistant_key(&Key::Named(NamedKey::Tab), false));
    assert_eq!(app.assistant_field().unwrap().text(), "/status ");
    assert!(app.assistant_key(&Key::Named(NamedKey::Enter), false));
    wait(&mut app, "Session status");
    assert_eq!(app.assistant_options(), Some(("Fixture model", "High")));
    app.unsplit_editor();
    assert_eq!(app.editor.tabs().len(), 1);
    assert_eq!(app.editor.active().unwrap().id, source);
    assert!(app.assistant_area().w > 0.0);
    app.editor.active_mut().unwrap().selection = winc_core::Selection::new(0, 24);
    assert!(app.run_plugin_command(1));
    wait(&mut app, "What are you working on?");
    assert_eq!(app.editor.active().unwrap().id, source);
    assert_eq!(app.assistant_text().unwrap().1, Some("invoice.py"));
    app.assistant_field()
        .unwrap()
        .set_text("What does this function return?");
    paint(&mut app);
    let press = |app: &mut App, action: AssistantAction| {
        let layout = app.assistant_layout().unwrap();
        let (_, rect, _) = layout
            .controls
            .iter()
            .find(|(control, _, _)| *control == action)
            .unwrap();
        click(app, (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0));
    };
    press(&mut app, AssistantAction::Send);
    wait(&mut app, "An empty list returns zero.");
    paint_transcript(&mut app);
    shoot_if_asked(&mut app, "dock-answer");
    press(&mut app, AssistantAction::Effort);
    assert!(app.popup().is_some());
    assert!(
        app.assistant_reading()
            .unwrap()
            .contains("An empty list returns zero.")
    );
    shoot_if_asked(&mut app, "dock-reasoning-menu");
    for _ in 0..3 {
        assert!(app.popup_logical_key(&Key::Named(NamedKey::ArrowDown)));
    }
    assert!(app.popup_logical_key(&Key::Named(NamedKey::Enter)));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while app.assistant_options().unwrap().1 != "Low" {
        assert!(std::time::Instant::now() < deadline);
        app.poll_integration("commands");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        app.assistant_reading()
            .unwrap()
            .contains("An empty list returns zero.")
    );
    assert!(app.popup().is_none());
    press(&mut app, AssistantAction::Permissions);
    shoot_if_asked(&mut app, "dock-approvals-menu");
    app.run_menu_command(crate::app::MenuCommand::AssistantChoice(2));
    assert!(
        app.overlays
            .alert
            .as_ref()
            .unwrap()
            .message
            .contains("full access")
    );
    assert!(app.alert_key(&Key::Named(NamedKey::Escape), false));
    press(&mut app, AssistantAction::Mode);
    app.assistant_field()
        .unwrap()
        .set_text("Add an integer return type");
    press(&mut app, AssistantAction::Send);
    wait(&mut app, "I prepared a type annotation");
    press(&mut app, AssistantAction::Review);
    paint_transcript(&mut app);
    shoot_if_asked(&mut app, "dock-review");
    assert!(
        app.assistant_reading()
            .unwrap()
            .contains("+def invoice_total(items) -> int:")
    );
    assert_eq!(
        app.editor
            .document(source)
            .unwrap()
            .text()
            .rope()
            .unwrap()
            .to_string(),
        "def invoice_total(items):\n    return sum(items)\n",
    );
    press(&mut app, AssistantAction::Apply);
    assert!(app.overlays.alert.is_some());
    assert!(app.alert_key(
        &winit::keyboard::Key::Named(winit::keyboard::NamedKey::Enter),
        false
    ));
    let edited = app.editor.document(source).unwrap();
    assert!(edited.is_dirty());
    assert!(edited.text().rope().unwrap().to_string().contains("-> int"));
    assert_eq!(
        winc_backend::fs::read_to_string(&path).unwrap(),
        "def invoice_total(items):\n    return sum(items)\n"
    );
    press_status(&mut app);
    assert_eq!(app.editor.active().unwrap().id, source);
    assert!(app.assistant_layout().is_none());
    assert!(!app.plugin_button_active(ButtonLocation::StatusBar, 0));
    app.stop_integration("commands");
    delete_for_test(&dir).unwrap();
}

#[test]
fn replace_selection_is_one_undo_step_and_drops_output_when_the_document_changes() {
    let dir = search_folder("plugin-replace-selection");
    let path = dir.join("transform.txt");
    winc_backend::fs::write(&path, "a cafe z").unwrap();
    let mut app = app_with(&path, false);
    enable(
        &mut app,
        &dir,
        r#"[
        {"id":"transform","title":"Transform","command":"tool","in":"background",
         "stdin":"selection","output":"replaceSelection","save":"file"}
    ]"#,
    );

    let selection = winc_core::Selection::new(2, 6);
    app.editor.active_mut().unwrap().selection = selection;
    app.run(winc_editor::Command::Insert("café".to_owned()));
    app.editor.active_mut().unwrap().selection = selection;
    assert!(app.run_plugin_command(0));
    assert_eq!(winc_backend::fs::read_to_string(&path).unwrap(), "a café z");
    assert_eq!(
        app.plugin_runtime.command_runs.background[0].command.input,
        "café".as_bytes()
    );
    finish(&mut app, "tea\r\n");
    let text = |app: &App| {
        app.editor
            .active()
            .unwrap()
            .text()
            .rope()
            .unwrap()
            .to_string()
    };
    assert_eq!(text(&app), "a tea z");
    app.run(winc_editor::Command::Undo);
    assert_eq!(text(&app), "a café z");

    app.editor.active_mut().unwrap().selection = selection;
    assert!(app.run_plugin_command(0));
    app.run(winc_editor::Command::Insert("cake".to_owned()));
    finish(&mut app, "discard this\n");
    assert_eq!(text(&app), "a cake z");
    delete_for_test(&dir).unwrap();
}

#[test]
fn popup_output_is_dropped_when_the_selection_moved_before_it_arrived() {
    let dir = search_folder("plugin-popup-output");
    let path = dir.join("lookup.txt");
    winc_backend::fs::write(&path, "hello world").unwrap();
    let mut app = app_with(&path, false);
    enable(
        &mut app,
        &dir,
        r#"[
        {"id":"look","title":"Look","command":"tool","in":"background","output":"popup"}
    ]"#,
    );
    let select = |app: &mut App, from, to| {
        app.editor.active_mut().unwrap().selection = winc_core::Selection::new(from, to);
    };

    select(&mut app, 0, 5);
    assert!(app.run_plugin_command(0));
    select(&mut app, 6, 11);
    finish(&mut app, "late\n");
    assert!(app.lsp_hover_card().is_none());

    select(&mut app, 0, 5);
    assert!(app.run_plugin_command(0));
    app.focus = Focus::Tree;
    finish(&mut app, "unfocused\n");
    assert!(app.lsp_hover_card().is_none());
    app.focus = Focus::Editor;

    select(&mut app, 0, 5);
    assert!(app.run_plugin_command(0));
    finish(&mut app, "found\n");
    let (at, lines) = app.lsp_hover_card().unwrap();
    assert_eq!((at, lines[0].text.as_str()), (5, "found"));
    delete_for_test(&dir).unwrap();
}

#[test]
fn save_commands_coalesce_per_file_and_use_the_saved_document() {
    let dir = search_folder("plugin-run-on-save");
    let first = dir.join("short.rs");
    let second = dir.join("other.rs");
    winc_backend::fs::write(&second, "another file").unwrap();
    let mut app = app_with(&first, false);
    let first_id = app.editor.active().unwrap().id;
    app.open_path(&second);
    let second_id = app.editor.active().unwrap().id;
    enable(
        &mut app,
        &dir,
        r#"[
        {"id":"check","title":"Check","command":"tool","args":["${file:name}","${file:line}"],
         "in":"background","runOnSave":{"extensions":["rs"]}}
    ]"#,
    );

    for _ in 0..3 {
        assert!(app.save_document(first_id, None));
    }
    assert!(app.save_document(second_id, None));
    assert_eq!(app.plugin_runtime.command_runs.background.len(), 2);
    assert_eq!(
        app.plugin_runtime.command_runs.background[0]
            .entry
            .config
            .args,
        ["short.rs", "1"]
    );
    assert_eq!(
        app.plugin_runtime.command_runs.background[1]
            .entry
            .config
            .args,
        ["other.rs", "1"]
    );

    finish(&mut app, "");
    assert_eq!(app.plugin_runtime.command_runs.background.len(), 2);
    assert_eq!(
        app.plugin_runtime.command_runs.background[1]
            .entry
            .config
            .args,
        ["short.rs", "1"]
    );
    finish(&mut app, "");
    finish(&mut app, "");
    assert!(app.plugin_runtime.command_runs.background.is_empty());
    delete_for_test(&dir).unwrap();
}

#[test]
fn a_saving_command_in_run_on_save_runs_once() {
    let dir = search_folder("plugin-save-once");
    let path = dir.join("main.rs");
    winc_backend::fs::write(&path, "fn main() {}\n").unwrap();
    let mut app = app_with(&path, false);
    enable(
        &mut app,
        &dir,
        r#"[{"id":"check","title":"Check","command":"tool","in":"background","save":"file",
            "runOnSave":{"extensions":["rs"]}}]"#,
    );
    app.run(winc_editor::Command::Insert("x".to_owned()));
    assert!(app.run_plugin_command(0));
    assert!(!app.editor.active().unwrap().is_dirty());
    assert_eq!(app.plugin_runtime.command_runs.background.len(), 1);
    finish(&mut app, "");
    assert!(app.plugin_runtime.command_runs.background.is_empty());
    delete_for_test(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn background_commands_use_posix_quoting_whatever_the_terminal_shell() {
    let dir = search_folder("plugin-background-shell");
    let path = dir.join("it's.txt");
    winc_backend::fs::write(&path, "x").unwrap();
    let mut app = app_with(&path, false);
    app.config.terminal_shell = Some("/usr/local/bin/fish".into());
    enable(
        &mut app,
        &dir,
        r#"[{"id":"show","title":"Show","command":"tool ${file:name}","in":"background"}]"#,
    );
    assert!(app.run_plugin_command(0));
    assert_eq!(
        app.plugin_runtime.command_runs.background[0]
            .entry
            .config
            .command,
        r"tool 'it'\''s.txt'"
    );
    delete_for_test(&dir).unwrap();
}

#[test]
fn nearest_markers_are_looked_up_above_the_file_before_the_command_runs() {
    let dir = search_folder("plugin-nearest-marker");
    let nested = dir.join("pkg").join("src");
    winc_backend::fs::create_dir_all(&nested).unwrap();
    winc_backend::fs::write(dir.join("pkg").join("package.json"), "{}").unwrap();
    let file = nested.join("a.ts");
    winc_backend::fs::write(&file, "x").unwrap();
    let mut app = app_with(&dir, false);
    app.open_path(&file);
    enable(
        &mut app,
        &dir,
        r#"[{"id":"run","title":"Run","command":"tool","args":["${file:nearest:package.json}"],
            "cwd":"${file:nearest:Cargo.toml}","shell":false,"in":"background"},
            {"id":"miss","title":"Miss","command":"tool ${file:nearest:deno.json}",
            "in":"background"}]"#,
    );
    assert!(app.run_plugin_command(0));
    let config = &app.plugin_runtime.command_runs.background[0].entry.config;
    assert_eq!(config.args, [dir.join("pkg").to_str().unwrap()]);
    assert_eq!(config.cwd.as_deref(), dir.to_str());
    assert!(!app.run_plugin_command(1));
    assert!(app.notices.take_text().unwrap().contains("deno.json"));
    assert_eq!(app.plugin_runtime.command_runs.background.len(), 1);
    delete_for_test(&dir).unwrap();
}

#[test]
fn queued_terminal_runs_survive_setting_changes_and_report_removal() {
    let dir = search_folder("plugin-queued-run");
    let path = dir.join("main.txt");
    winc_backend::fs::write(&path, "x").unwrap();
    let mut app = app_with(&path, false);
    app.config.terminal_enabled = Some(true);
    let root = dir.join("plugins");
    manifest(
        &root,
        "commands",
        r#"{
            "id":"commands","name":"Commands","version":"1.0.0","winc":">=0.2.0",
            "permissions":["process"],"contributes":{
                "settings":[{"key":"flag","title":"Flag","type":"string","default":"a"}],
                "commands":[{"id":"show","title":"Show","command":"tool ${setting:flag}",
                    "in":"terminal"}]
            }
        }"#,
    );
    app.config.plugins_enabled = Some(true);
    app.config.plugins_active.insert("commands".into(), true);
    app.state
        .approve_plugin("commands", "1.0.0", &[Permission::Process]);
    app.receive_plugins(Some(Arc::new(PluginCatalog::load(root, &[], || true))));

    assert!(app.run_plugin_command(0));
    assert_eq!(app.terminal.queued_run_configs().len(), 1);
    let settings = app.config.plugins_settings.entry("commands".into());
    settings
        .or_default()
        .insert("flag".into(), Json::String("b".into()));
    app.refresh_plugins();
    assert!(
        app.terminal.queued_run_configs()[0]
            .command
            .ends_with("'a'")
    );
    assert!(app.notices.take_text().is_none());

    app.config.plugins_active.insert("commands".into(), false);
    app.refresh_plugins();
    assert!(app.terminal.queued_run_configs().is_empty());
    assert!(app.notices.take_text().unwrap().contains("Show"));
    delete_for_test(&dir).unwrap();
}

#[test]
fn a_printed_folder_opens_here_or_in_a_new_window_and_only_inside_the_working_directory() {
    use crate::winc::{Request, Winc};
    use winc_layout::PluginInputPart;

    let dir = search_folder("plugin-open-folder");
    let parent = dir.join("clones");
    winc_backend::fs::create_dir_all(parent.join("repo")).unwrap();
    winc_backend::fs::write(parent.join("notes.txt"), "").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&dir, parent.join("up")).unwrap();
    let mut winc = Winc::new(None, None);
    let key = winc.add_detached(blank_app(false));
    enable_with(
        winc.app(key),
        &dir,
        r#"{
            "inputs":[{"key":"parent","title":"Parent","type":"folder"}],
            "commands":[{"id":"clone","title":"Clone","command":"tool","cwd":"${input:parent}",
                         "in":"background","output":"openFolder"}]
        }"#,
    );
    let run = |winc: &mut Winc, stdout: &str| {
        let app = winc.app(key);
        assert!(app.run_plugin_command(0));
        if let Some(dialog) = app.overlays.plugin_input.as_mut() {
            dialog.focus = PluginInputPart::Field(0);
            dialog.fields[0].text.set_text(parent.to_str().unwrap());
            app.plugin_input_field_changed();
            app.submit_plugin_input();
        }
        let cwd = &app.plugin_runtime.command_runs.background[0]
            .entry
            .config
            .cwd;
        assert_eq!(cwd.as_deref(), parent.to_str());
        app.notices.take_text();
        finish(app, stdout);
        let notice = app.notices.take_text();
        (notice, winc.settle_for_test().0)
    };

    // 没有打开文件夹：在本窗口打开最后一个非空行所指的文件夹。
    let printed = format!(
        "Cloning into 'repo'...\n{}\n\n",
        parent.join("repo").display()
    );
    assert_eq!(run(&mut winc, &printed), (None, Vec::new()));
    let repo = winc_config::files::canonicalize(parent.join("repo")).unwrap();
    assert_eq!(winc.app(key).editor.root(), Some(repo.as_path()));

    // 已经打开了文件夹：相对于工作目录的路径在新窗口中打开，本窗口不变。
    let opened = (None, vec![Request::NewWindow(Some(parent.join("repo")))]);
    assert_eq!(run(&mut winc, "repo"), opened);
    assert_eq!(winc.app(key).editor.root(), Some(repo.as_path()));

    let outside = |path: &str| t!("settings-plugin-command-output-folder-outside", path = path);
    let missing = |path: &str| t!("settings-plugin-command-output-folder-missing", path = path);
    let empty = t!("settings-plugin-command-output-folder-empty").to_owned();
    let mut refused = vec![
        ("..", outside("..")),
        (dir.to_str().unwrap(), outside(dir.to_str().unwrap())),
        ("notes.txt", missing("notes.txt")),
        ("missing", missing("missing")),
        (" \n", empty),
    ];
    if cfg!(unix) {
        refused.push(("up", outside("up")));
    }
    for (printed, message) in refused {
        assert_eq!(
            run(&mut winc, printed),
            (Some(message), Vec::new()),
            "{printed}"
        );
    }
    assert_eq!(winc.app(key).editor.root(), Some(repo.as_path()));
    delete_for_test(&dir).unwrap();
}
