//! Persistent, local plugin services displayed as native Markdown tabs.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use cpui_render::Rect;
use winc_config::Json;
use winc_editor::{DocumentId, Reading};
use winc_plugin_host::{Event, Session};

use super::background::BackgroundCommand;
use crate::app::terminal::run::{RunEntry, background_process};
use crate::app::{App, Focus, NoticeKind, UserEvent};

mod choices;
mod composer;
mod dock;
mod proposal;
pub(crate) use choices::AssistantMenu;
pub(crate) use composer::{AssistantAction, AssistantLayout};
use proposal::Proposal;

static PROPOSAL_REVISION: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
pub(crate) struct Integrations {
    sessions: BTreeMap<String, Integration>,
    dock: Option<String>,
    area: Rect,
}

struct Integration {
    process: Session,
    document: DocumentId,
    root: Option<PathBuf>,
    markdown: String,
    mask: Vec<String>,
    proposal: Option<Proposal>,
    proposal_revision: u64,
    settings: Option<BTreeMap<String, Json>>,
    assistant: Option<composer::Composer>,
}

impl Integration {
    fn update_reading(&mut self, editor: &mut winc_editor::Editor, markdown: String) {
        let reading = Reading::Ready(markdown.into());
        if let Some(chat) = &mut self.assistant {
            chat.set_reading(reading);
        } else {
            editor.update_reading(self.document, reading);
        }
    }
}

fn text(value: impl Into<String>) -> Json {
    Json::String(value.into())
}

impl App {
    pub(in crate::app::plugins) fn assistant_toggle_active(&self, command: &str) -> bool {
        self.assistant_area().w > 0.0
            && command
                .strip_suffix(".toggle")
                .is_some_and(|id| self.plugin_runtime.integrations.dock.as_deref() == Some(id))
    }

    pub(in crate::app) fn reconcile_integrations(&mut self) {
        let enabled: Vec<_> = self
            .plugin_commands()
            .iter()
            .map(|command| command.plugin_id.clone())
            .collect();
        let root = self.editor.root();
        self.plugin_runtime
            .integrations
            .sessions
            .retain(|plugin, session| {
                enabled.contains(plugin)
                    && session.root.as_deref() == root
                    && session.settings.as_ref() == self.config.plugins_settings.get(plugin)
                    && (session.assistant.is_some()
                        || self.editor.document(session.document).is_some())
            });
    }

    pub(in crate::app) fn stop_integration(&mut self, plugin: &str) {
        self.plugin_runtime.integrations.sessions.remove(plugin);
    }

    pub(in crate::app) fn close_integration_document(&mut self, document: DocumentId) {
        self.plugin_runtime
            .integrations
            .sessions
            .retain(|_, session| session.document != document);
    }

    pub(in crate::app) fn run_integration(
        &mut self,
        entry: RunEntry,
        command: BackgroundCommand,
    ) -> bool {
        let Some(plugin) = entry.plugin.as_deref() else {
            return false;
        };
        if command.program.is_none() || winc_backend::is_remote(&entry.folder) {
            self.notify(
                NoticeKind::Error,
                "Native integrations require a local direct program.",
            );
            return false;
        }
        let plugin_id = plugin.plugin_id.clone();
        let assistant = entry
            .config
            .env
            .iter()
            .any(|(key, value)| key == "INTEGRATION_VIEW" && value == "assistant");
        let attach = assistant
            && entry
                .config
                .env
                .iter()
                .any(|(key, value)| key == "PLUGIN_ACTION" && value == "attach");
        let root = self.editor.root().map(std::path::Path::to_path_buf);
        let toggle = assistant
            && entry
                .config
                .env
                .iter()
                .any(|(key, value)| key == "PLUGIN_ACTION" && value == "toggle");
        if toggle
            && self
                .active_assistant()
                .is_some_and(|(id, session)| id == plugin_id && session.root == root)
        {
            self.assistant_action(AssistantAction::Close);
            return true;
        }
        let context = self.integration_context();
        let fields = Json::object(
            entry
                .config
                .env
                .iter()
                .map(|(key, value)| (key, text(value))),
        );
        let message = Json::object([
            ("method", text("integration/action")),
            ("protocol", Json::Number(1.0)),
            (
                "fields",
                if attach {
                    Json::object(entry.config.env.iter().map(|(key, value)| {
                        (
                            key,
                            text(if key == "PLUGIN_ACTION" {
                                "open"
                            } else {
                                value
                            }),
                        )
                    }))
                } else {
                    fields
                },
            ),
            ("context", context.clone()),
            (
                "text",
                if attach {
                    text("")
                } else {
                    text(String::from_utf8_lossy(&command.input))
                },
            ),
        ]);
        let usable = self
            .plugin_runtime
            .integrations
            .sessions
            .get(&plugin_id)
            .is_some_and(|session| {
                session.root == root
                    && session.process.is_running()
                    && (session.assistant.is_some()
                        || self.editor.document(session.document).is_some())
            });
        if !usable {
            self.plugin_runtime.integrations.sessions.remove(&plugin_id);
            let proxy = self.link.proxy.clone();
            let tools = self.format.formatter.shell().clone();
            let (process, _) = background_process(&tools, &entry, command.program, Vec::new());
            let notify_id = plugin_id.clone();
            let process = match Session::spawn(process, move || {
                if let Some(proxy) = &proxy {
                    let _ = proxy.send_event(UserEvent::Integration(notify_id.clone()));
                }
            }) {
                Ok(process) => process,
                Err(_) => {
                    self.notify(
                        NoticeKind::Error,
                        "The integration could not start. Check its runtime setting.",
                    );
                    return false;
                }
            };
            let document = if assistant {
                self.editor.allocate_id()
            } else {
                let index = self.editor.show_reading(&plugin_id, Reading::Loading);
                self.editor.documents[index].id
            };
            self.plugin_runtime.integrations.sessions.insert(
                plugin_id.clone(),
                Integration {
                    process,
                    document,
                    root,
                    markdown: String::new(),
                    mask: command.mask.clone(),
                    proposal: None,
                    proposal_revision: 0,
                    settings: self.config.plugins_settings.get(&plugin_id).cloned(),
                    assistant: assistant.then(|| composer::Composer::new(document)),
                },
            );
        }
        let session = self
            .plugin_runtime
            .integrations
            .sessions
            .get_mut(&plugin_id)
            .unwrap();
        session.mask.extend(command.mask);
        session.mask.sort();
        session.mask.dedup();
        if session.mask.len() > 128 || session.mask.iter().map(String::len).sum::<usize>() > 2 << 20
        {
            self.plugin_runtime.integrations.sessions.remove(&plugin_id);
            self.notify(
                NoticeKind::Error,
                "Integration secret history reached its limit. Open it again.",
            );
            return false;
        }
        if session.process.send(message).is_err() {
            self.notify(
                NoticeKind::Error,
                "The integration is busy or has stopped. Open it again to retry.",
            );
            return false;
        }
        let document = session.document;
        if attach
            && let Some(chat) = &mut session.assistant
            && !command.input.is_empty()
        {
            chat.attach(
                &context,
                String::from_utf8_lossy(&command.input).into_owned(),
            );
        }
        if assistant {
            self.plugin_runtime.integrations.dock = Some(plugin_id);
            self.set_focus(Focus::IntegrationComposer);
        } else if let Some(index) = self.editor.index_of(document) {
            self.activate_tab(index);
        }
        self.relayout();
        self.request_redraw();
        true
    }

    fn integration_context(&self) -> Json {
        let source = self
            .editor
            .active()
            .filter(|document| document.reading.is_none());
        self.integration_context_for(source)
    }

    fn integration_context_for(&self, source: Option<&winc_editor::Document>) -> Json {
        let file = source
            .and_then(|document| document.path.as_deref())
            .map_or(Json::Null, |path| text(path.to_string_lossy()));
        let dirty = self
            .editor
            .documents
            .iter()
            .filter(|document| document.is_dirty())
            .filter_map(|document| document.path.as_deref())
            .map(|path| text(path.to_string_lossy()))
            .collect();
        Json::object([
            (
                "root",
                self.editor
                    .root()
                    .map_or(Json::Null, |path| text(path.to_string_lossy())),
            ),
            ("file", file),
            ("hasDocument", Json::Bool(source.is_some())),
            ("dirtyPaths", Json::Array(dirty)),
        ])
    }

    pub(in crate::app) fn poll_integration(&mut self, plugin: &str) {
        let available = self
            .plugin_commands()
            .iter()
            .any(|command| command.plugin_id == plugin);
        if !available {
            self.plugin_runtime.integrations.sessions.remove(plugin);
            return;
        }
        let Some(session) = self.plugin_runtime.integrations.sessions.get_mut(plugin) else {
            return;
        };
        if session.assistant.is_none() && self.editor.document(session.document).is_none() {
            self.plugin_runtime.integrations.sessions.remove(plugin);
            return;
        }
        let mut changed = false;
        let near_end = session
            .assistant
            .as_ref()
            .is_none_or(|chat| chat.near_end());
        while let Some(event) = session.process.poll() {
            match event {
                Event::Message(message) => {
                    let kind = message.get("type").and_then(Json::as_str);
                    match kind {
                        Some("view") => {
                            if let Some(chat) = &mut session.assistant {
                                chat.update(&message);
                                if chat.scroll.is_none()
                                    && near_end
                                    && message
                                        .get("assistant")
                                        .and_then(|state| state.get("follow"))
                                        .and_then(Json::as_bool)
                                        == Some(true)
                                {
                                    chat.scroll = Some(true);
                                }
                            }
                            if let Some(markdown) = message.get("markdown").and_then(Json::as_str) {
                                session.markdown = markdown.to_owned();
                                changed = true;
                            }
                        }
                        Some("append") => {
                            if let Some(more) = message.get("text").and_then(Json::as_str)
                                && session.markdown.len() + more.len()
                                    <= winc_plugin_host::MAX_MESSAGE
                            {
                                session.markdown.push_str(more);
                                changed = true;
                            }
                        }
                        Some("proposal") => {
                            session.proposal_revision =
                                PROPOSAL_REVISION.fetch_add(1, Ordering::Relaxed);
                            session.proposal = Proposal::parse(&message);
                            changed = true;
                        }
                        Some("clear-proposal") => {
                            if let Some(chat) = &mut session.assistant {
                                chat.reviewing = false;
                            }
                            session.proposal_revision =
                                PROPOSAL_REVISION.fetch_add(1, Ordering::Relaxed);
                            session.proposal = None;
                            changed = true;
                        }
                        _ => {}
                    }
                }
                Event::Closed(reason) => {
                    if let Some(chat) = &mut session.assistant {
                        chat.busy = false;
                        chat.status = "Disconnected".into();
                    }
                    if !session.markdown.ends_with("\n\nIntegration stopped.\n") {
                        session.markdown.push_str(&format!("\n\n{reason}.\n"));
                        changed = true;
                    }
                }
            }
        }
        if changed {
            super::secrets::mask(&mut session.markdown, &session.mask, false);
            let mut markdown = session.markdown.clone();
            if session.proposal.is_some() && session.assistant.is_none() {
                markdown.push_str(&format!(
                    "\n\n---\n\n[Review pending edits](winc-integration:{plugin}/host-review)\n"
                ));
            }
            if session
                .assistant
                .as_ref()
                .is_none_or(|chat| !chat.reviewing)
            {
                session.update_reading(&mut self.editor, markdown);
            }
            self.relayout();
            self.request_redraw();
        }
    }

    pub(in crate::app) fn open_integration_link(&mut self, url: &str) -> bool {
        self.route_integration_link(url, false)
    }

    fn open_assistant_link(&mut self, url: &str) -> bool {
        self.route_integration_link(url, true)
    }

    fn route_integration_link(&mut self, url: &str, from_dock: bool) -> bool {
        let Some(rest) = url.strip_prefix("winc-integration:") else {
            return false;
        };
        let Some((plugin, action)) = rest.split_once('/') else {
            return true;
        };
        let Some(session) = self.plugin_runtime.integrations.sessions.get(plugin) else {
            return true;
        };
        let authorized = if session.assistant.is_some() {
            from_dock && self.plugin_runtime.integrations.dock.as_deref() == Some(plugin)
        } else {
            self.editor
                .active()
                .is_some_and(|doc| doc.id == session.document)
        };
        if !authorized {
            return true;
        }
        if action == "host-review" || action == "host-back" {
            let reviewing = action == "host-review";
            let session = self
                .plugin_runtime
                .integrations
                .sessions
                .get_mut(plugin)
                .unwrap();
            let markdown = if reviewing {
                let Some(proposal) = &session.proposal else {
                    return true;
                };
                proposal.markdown(session.assistant.is_none().then_some(plugin))
            } else {
                session.markdown.clone()
            };
            session.update_reading(&mut self.editor, markdown);
            if let Some(chat) = &mut session.assistant {
                chat.reviewing = reviewing;
                chat.scroll = Some(!reviewing);
            }
            self.relayout();
            self.request_redraw();
            return true;
        }
        if action == "host-apply" {
            if session.proposal.is_none() {
                return true;
            }
            let revision = session.proposal_revision;
            let plugin = plugin.to_owned();
            self.show_confirm("Apply proposed editor changes", "Apply the reviewed changes only if every destination still matches its captured base? Files remain unsaved for your review.", "Apply", move |accepted| {
                accepted.then(|| UserEvent::IntegrationApply(plugin.clone(), revision))
            });
            return true;
        }
        if let Some(local) = action.strip_prefix("command:") {
            let id = format!("{plugin}.{local}");
            if let Some(index) = self
                .plugin_commands()
                .iter()
                .position(|command| command.id == id)
            {
                self.run_plugin_command(index);
            }
            return true;
        }
        if let Some(identifier) = action.strip_prefix("confirm:") {
            if identifier.len() > 80
                || !identifier
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            {
                return true;
            }
            let plugin = plugin.to_owned();
            let action = format!("confirmed:{identifier}");
            self.show_confirm(
                "Confirm integration action",
                "Run the exact action previewed in this integration tab?",
                "Confirm",
                move |accepted| {
                    accepted.then(|| UserEvent::IntegrationAction(plugin.clone(), action.clone()))
                },
            );
            return true;
        }
        self.send_integration_action(plugin, action);
        true
    }

    pub(in crate::app) fn send_integration_action(&mut self, plugin: &str, action: &str) {
        if action.len() > 4096 {
            return;
        }
        let context = self.integration_context();
        let Some(session) = self.plugin_runtime.integrations.sessions.get(plugin) else {
            return;
        };
        if self.editor.root() != session.root.as_deref() || !session.process.is_running() {
            return;
        }
        let message = Json::object([
            ("method", text("integration/action")),
            ("protocol", Json::Number(1.0)),
            ("action", text(action)),
            ("context", context),
        ]);
        if session.process.send(message).is_err() {
            self.notify(
                NoticeKind::Error,
                "The integration could not receive this action.",
            );
        }
    }
}
