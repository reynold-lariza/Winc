//! Native composer and controls for a coding session.

use cpui_render::Rect;
use std::collections::BTreeMap;
use std::sync::Arc;
use winc_config::Json;

use winc_editor::{Document, DocumentId, Reading};

use super::choices::{AssistantChoice, parse_choices};
use super::{App, NoticeKind, text};
use crate::app::hits::MarkdownLinkHit;
use crate::app::preview::markdown::MarkdownPreview;
use crate::app::{Focus, TextField};

pub(super) struct Composer {
    pub(super) field: TextField,
    pub(super) document: Option<Document>,
    pub(super) preview: Option<MarkdownPreview>,
    pub(super) links: Vec<MarkdownLinkHit>,
    pub(super) copy: Option<Arc<str>>,
    model: String,
    effort: String,
    pub(super) choices: BTreeMap<String, Vec<AssistantChoice>>,
    permission: String,
    empty: bool,
    commands: Vec<(String, String)>,
    command_at: usize,
    dismissed_menu: Option<String>,
    pub(super) busy: bool,
    pub(super) status: String,
    signed_in: bool,
    edit: bool,
    attachment: Option<(String, String)>,
    pub(super) scroll: Option<bool>,
    pub(super) reviewing: bool,
}

impl Composer {
    pub(super) fn new(id: DocumentId) -> Self {
        Self {
            field: TextField::multiline(),
            document: Some(Document::reading(id, "ChatGPT", Reading::Loading)),
            preview: Some(MarkdownPreview::default()),
            links: Vec::new(),
            copy: None,
            model: "Model".into(),
            effort: "Reasoning".into(),
            choices: BTreeMap::new(),
            permission: String::new(),
            empty: false,
            commands: Vec::new(),
            command_at: 0,
            dismissed_menu: None,
            busy: false,
            status: "Connecting…".into(),
            signed_in: false,
            edit: false,
            attachment: None,
            scroll: Some(false),
            reviewing: false,
        }
    }

    pub(super) fn near_end(&self) -> bool {
        self.preview
            .as_ref()
            .is_none_or(|preview| preview.max_scroll() - preview.scroll() < 72.0)
    }

    pub(super) fn set_reading(&mut self, reading: Reading) {
        if let Some(document) = &mut self.document {
            document.reading = Some(reading);
            document.revision = document.revision.wrapping_add(1);
            self.links.clear();
        }
    }

    pub(super) fn attach(&mut self, context: &Json, selection: String) {
        let name = context
            .get("file")
            .and_then(Json::as_str)
            .and_then(|path| std::path::Path::new(path).file_name())
            .map_or_else(
                || "Selected code".into(),
                |name| name.to_string_lossy().into_owned(),
            );
        self.attachment = Some((name, selection));
        self.edit = false;
    }

    pub(super) fn update(&mut self, message: &Json) {
        if let Some(state) = message.get("assistant") {
            if let Some(commands) = state.get("commands").and_then(Json::as_array) {
                self.commands = commands
                    .iter()
                    .take(40)
                    .filter_map(|entry| {
                        let name = entry.get("name")?.as_str()?;
                        let description = entry.get("description")?.as_str()?;
                        (name.len() <= 24
                            && !name.is_empty()
                            && name
                                .bytes()
                                .all(|byte| byte.is_ascii_lowercase() || byte == b'-'))
                        .then(|| (name.to_owned(), description.chars().take(90).collect()))
                    })
                    .collect();
                self.commands.extend([
                    ("diff".into(), "Review the current edit proposal".into()),
                    ("close".into(), "Hide the assistant dock".into()),
                ]);
            }
            self.model = state
                .get("model")
                .and_then(Json::as_str)
                .unwrap_or("Model")
                .chars()
                .take(50)
                .collect();
            self.effort = state
                .get("effort")
                .and_then(Json::as_str)
                .unwrap_or("Reasoning")
                .chars()
                .take(24)
                .collect();
            self.choices = state
                .get("choices")
                .and_then(Json::as_object)
                .into_iter()
                .flat_map(|groups| groups.iter().take(5))
                .map(|(name, rows)| (name.to_owned(), parse_choices(rows)))
                .collect();
            self.permission = state
                .get("permission")
                .and_then(Json::as_str)
                .unwrap_or("")
                .chars()
                .take(24)
                .collect();
            self.empty = state.get("empty").and_then(Json::as_bool).unwrap_or(false);
            self.status = state
                .get("status")
                .and_then(Json::as_str)
                .unwrap_or("")
                .chars()
                .take(130)
                .collect();
            self.busy = state.get("busy").and_then(Json::as_bool).unwrap_or(false);
            self.signed_in = state
                .get("signedIn")
                .and_then(Json::as_bool)
                .unwrap_or(false);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AssistantAction {
    Close,
    Model,
    Effort,
    Options,
    Permissions,
    New,
    History,
    Account,
    Mode,
    Remove,
    Send,
    Review,
    Back,
    Discard,
    Apply,
}

pub(crate) struct AssistantLayout {
    pub(crate) transcript: Rect,
    pub(crate) header: Rect,
    pub(crate) footer: Rect,
    pub(crate) input: Rect,
    pub(crate) controls: Vec<(AssistantAction, Rect, &'static str)>,
    pub(crate) menu: Vec<CommandRow>,
}

pub(crate) struct CommandRow {
    pub(crate) rect: Rect,
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) selected: bool,
}

impl Composer {
    fn command_matches(&self) -> Vec<&(String, String)> {
        let text = self.field.text();
        let Some(query) = text
            .strip_prefix('/')
            .filter(|query| !query.contains(char::is_whitespace))
        else {
            return Vec::new();
        };
        if self.dismissed_menu.as_deref() == Some(text) || self.reviewing {
            return Vec::new();
        }
        self.commands
            .iter()
            .filter(|(name, _)| name.starts_with(query))
            .collect()
    }

    fn selected_command(&self) -> Option<String> {
        let commands = self.command_matches();
        commands
            .get(self.command_at.min(commands.len().saturating_sub(1)))
            .map(|(name, _)| format!("/{name}"))
    }
}

impl App {
    pub(crate) fn assistant_layout(&self) -> Option<AssistantLayout> {
        let (_, session) = self.active_assistant()?;
        let chat = session.assistant.as_ref()?;
        let area = self.assistant_area();
        if area.w < 200.0 || area.h < 160.0 {
            return None;
        }
        let header = Rect::new(area.x, area.y, area.w, 42.0);
        if chat.reviewing {
            let footer = Rect::new(area.x, area.bottom() - 48.0, area.w, 48.0);
            return Some(AssistantLayout {
                transcript: Rect::new(area.x, header.bottom(), area.w, footer.y - header.bottom()),
                header,
                footer,
                input: Rect::default(),
                menu: Vec::new(),
                controls: vec![
                    (
                        AssistantAction::Close,
                        Rect::new(header.right() - 30.0, header.y + 6.0, 24.0, 25.0),
                        "×",
                    ),
                    (
                        AssistantAction::Back,
                        Rect::new(footer.x + 12.0, footer.y + 10.0, 55.0, 28.0),
                        "Back",
                    ),
                    (
                        AssistantAction::Discard,
                        Rect::new(footer.right() - 145.0, footer.y + 10.0, 56.0, 28.0),
                        "Discard",
                    ),
                    (
                        AssistantAction::Apply,
                        Rect::new(footer.right() - 83.0, footer.y + 10.0, 71.0, 28.0),
                        "Apply",
                    ),
                ],
            });
        }
        let narrow = area.w < 365.0;
        let height = if narrow { 152.0 } else { 126.0 };
        let footer = Rect::new(area.x, area.bottom() - height, area.w, height);
        let input = Rect::new(footer.x + 22.0, footer.y + 37.0, footer.w - 44.0, 43.0);
        let transcript = Rect::new(area.x, header.bottom(), area.w, footer.y - header.bottom());
        let y = footer.bottom() - 37.0;
        let choice_y = if narrow { y - 25.0 } else { y };
        let model_x = footer.x + if narrow { 17.0 } else { 73.0 };
        let model_width = if narrow {
            (area.w - 157.0).min(190.0)
        } else {
            (area.w - 253.0).min(178.0)
        };
        let effort_x = model_x + model_width + 3.0;
        let options_x = effort_x + 94.0;
        let mut controls = vec![
            (
                AssistantAction::Close,
                Rect::new(header.right() - 30.0, header.y + 6.0, 24.0, 25.0),
                "×",
            ),
            (
                AssistantAction::Options,
                Rect::new(options_x, choice_y, 25.0, 24.0),
                "Options",
            ),
            (
                AssistantAction::Model,
                Rect::new(model_x, choice_y, model_width, 24.0),
                "Model",
            ),
            (
                AssistantAction::Effort,
                Rect::new(effort_x, choice_y, 91.0, 24.0),
                "Reasoning",
            ),
            (
                AssistantAction::New,
                Rect::new(header.right() - 70.0, header.y + 9.0, 38.0, 24.0),
                "New",
            ),
            (
                AssistantAction::History,
                Rect::new(header.right() - 128.0, header.y + 9.0, 54.0, 24.0),
                "History",
            ),
            (
                AssistantAction::Account,
                Rect::new(header.right() - 192.0, header.y + 9.0, 60.0, 24.0),
                "Account",
            ),
            (
                AssistantAction::Mode,
                Rect::new(footer.x + 17.0, y, 50.0, 24.0),
                if chat.edit { "Edit" } else { "Ask" },
            ),
            (
                AssistantAction::Send,
                Rect::new(footer.right() - 47.0, y, 29.0, 24.0),
                if chat.busy { "Stop" } else { "Send" },
            ),
        ];
        if session.proposal.is_some() {
            controls.push((
                AssistantAction::Review,
                Rect::new(footer.x + 12.0, footer.y + 5.0, 104.0, 23.0),
                "Review edits",
            ));
        } else if chat.attachment.is_some() {
            controls.push((
                AssistantAction::Remove,
                Rect::new(footer.right() - 78.0, footer.y + 5.0, 66.0, 23.0),
                "Remove",
            ));
        } else if !chat.permission.is_empty() {
            controls.push((
                AssistantAction::Permissions,
                Rect::new(footer.right() - 118.0, footer.y + 5.0, 106.0, 22.0),
                "Approvals",
            ));
        }
        let menu = if self.focus == Focus::IntegrationComposer {
            let matches = chat.command_matches();
            let selected = chat.command_at.min(matches.len().saturating_sub(1));
            let max_rows = ((transcript.h - 8.0) / 27.0).floor().clamp(1.0, 7.0) as usize;
            let start = selected.saturating_sub(max_rows - 1);
            let shown = matches.iter().skip(start).take(max_rows);
            let top = footer.y - 4.0 - 27.0 * shown.len() as f32;
            shown
                .enumerate()
                .map(|(index, (name, description))| CommandRow {
                    rect: Rect::new(
                        footer.x + 10.0,
                        top + 27.0 * index as f32,
                        footer.w - 20.0,
                        27.0,
                    ),
                    name: name.clone(),
                    description: description.clone(),
                    selected: index + start == selected,
                })
                .collect()
        } else {
            Vec::new()
        };
        Some(AssistantLayout {
            transcript,
            header,
            footer,
            input,
            controls,
            menu,
        })
    }

    pub(super) fn active_assistant(&self) -> Option<(&str, &super::Integration)> {
        let integrations = &self.plugin_runtime.integrations;
        let plugin = integrations.dock.as_deref()?;
        let session = integrations.sessions.get(plugin)?;
        session.assistant.as_ref()?;
        Some((plugin, session))
    }

    pub(super) fn assistant_mut(&mut self) -> Option<&mut Composer> {
        let integrations = &mut self.plugin_runtime.integrations;
        let plugin = integrations.dock.as_deref()?;
        integrations.sessions.get_mut(plugin)?.assistant.as_mut()
    }

    pub(crate) fn assistant_options(&self) -> Option<(&str, &str)> {
        let chat = self.active_assistant()?.1.assistant.as_ref()?;
        Some((&chat.model, &chat.effort))
    }

    pub(crate) fn assistant_presence(&self) -> Option<(bool, &str)> {
        let chat = self.active_assistant()?.1.assistant.as_ref()?;
        Some((chat.empty && !chat.reviewing, &chat.permission))
    }

    pub(crate) fn assistant_field(&mut self) -> Option<&mut TextField> {
        Some(&mut self.assistant_mut()?.field)
    }

    pub(in crate::app) fn assistant_control_at(&self, x: f32, y: f32) -> Option<AssistantAction> {
        if !self.assistant_area().contains(x, y) {
            return None;
        }
        self.assistant_layout()?
            .controls
            .into_iter()
            .find_map(|(action, rect, _)| rect.contains(x, y).then_some(action))
    }

    pub(crate) fn assistant_control_tip(&self, action: AssistantAction) -> Option<(Rect, String)> {
        let (_, rect, label) = self
            .assistant_layout()?
            .controls
            .into_iter()
            .find(|(control, _, _)| *control == action)?;
        let title = match action {
            AssistantAction::Close => "Hide ChatGPT",
            AssistantAction::Options => "Session options",
            AssistantAction::Permissions => "Change approvals",
            AssistantAction::Model => "Choose model",
            AssistantAction::Effort => "Choose reasoning effort",
            AssistantAction::Mode => "Switch between Ask and Edit",
            AssistantAction::New => "New conversation",
            AssistantAction::Send if label == "Send" => "Send message · Enter",
            _ => label,
        };
        Some((rect, title.to_owned()))
    }

    pub(crate) fn assistant_scroll_target(&mut self) -> Option<bool> {
        self.assistant_mut()?.scroll.take()
    }

    pub(crate) fn assistant_text(&self) -> Option<(&str, Option<&str>, bool, bool)> {
        let (_, session) = self.active_assistant()?;
        let chat = session.assistant.as_ref()?;
        Some((
            &chat.status,
            chat.attachment.as_ref().map(|(name, _)| name.as_str()),
            chat.signed_in,
            chat.busy,
        ))
    }

    pub(in crate::app) fn press_assistant(&mut self, x: f32, y: f32) -> bool {
        let Some(layout) = self.assistant_layout() else {
            return false;
        };
        if let Some(row) = layout.menu.iter().find(|row| row.rect.contains(x, y))
            && let Some(chat) = self.assistant_mut()
        {
            chat.field.set_text(&format!("/{} ", row.name));
            chat.command_at = 0;
            self.request_redraw();
            return true;
        }
        if let Some((action, _, _)) = layout
            .controls
            .iter()
            .find(|(_, rect, _)| rect.contains(x, y))
        {
            self.assistant_action(*action);
        } else if layout.input.w > 0.0 && layout.input.inset(-6.0, -6.0).contains(x, y) {
            self.set_focus(Focus::IntegrationComposer);
            self.click_field(x, y);
        } else if self.assistant_area().contains(x, y) {
            self.press_assistant_transcript(x, y);
        } else {
            return false;
        }
        self.request_redraw();
        true
    }

    pub(in crate::app) fn assistant_action(&mut self, action: AssistantAction) {
        let Some((plugin, _)) = self.active_assistant() else {
            return;
        };
        let plugin = plugin.to_owned();
        if matches!(
            action,
            AssistantAction::Account | AssistantAction::History | AssistantAction::New
        ) && let Some(chat) = self.assistant_mut()
        {
            chat.reviewing = false;
            chat.scroll = Some(false);
        }
        self.set_focus(Focus::IntegrationComposer);
        match action {
            AssistantAction::Close => {
                self.plugin_runtime.integrations.dock = None;
                self.set_focus(Focus::Editor);
                self.relayout();
            }
            AssistantAction::Model
            | AssistantAction::Effort
            | AssistantAction::Options
            | AssistantAction::Permissions => {
                let kind = match action {
                    AssistantAction::Model => "models",
                    AssistantAction::Effort => "efforts",
                    AssistantAction::Permissions => "approvals",
                    _ => "options",
                };
                if !self.show_assistant_choices(kind, action) {
                    self.send_integration_action(&plugin, kind);
                }
            }
            AssistantAction::New => self.send_integration_action(&plugin, "new"),
            AssistantAction::History => self.send_integration_action(&plugin, "history"),
            AssistantAction::Account => self.send_integration_action(&plugin, "account"),
            AssistantAction::Mode => {
                if let Some(chat) = self.assistant_mut()
                    && !chat.busy
                {
                    chat.edit = !chat.edit;
                }
            }
            AssistantAction::Remove => {
                if let Some(chat) = self.assistant_mut() {
                    chat.attachment = None;
                }
            }
            AssistantAction::Send => self.submit_assistant(&plugin),
            AssistantAction::Back => {
                let _ = self.open_assistant_link(&format!("winc-integration:{plugin}/host-back"));
            }
            AssistantAction::Discard => self.send_integration_action(&plugin, "discard"),
            AssistantAction::Apply => {
                let _ = self.open_assistant_link(&format!("winc-integration:{plugin}/host-apply"));
            }
            AssistantAction::Review => {
                let _ = self.open_assistant_link(&format!("winc-integration:{plugin}/host-review"));
            }
        }
        self.request_redraw();
    }

    pub(in crate::app) fn assistant_key(
        &mut self,
        key: &winit::keyboard::Key,
        shift: bool,
    ) -> bool {
        use winit::keyboard::{Key, NamedKey};
        let Some(chat) = self.assistant_mut() else {
            return false;
        };
        let action = match key {
            Key::Named(NamedKey::Escape) if chat.reviewing => Some(AssistantAction::Back),
            Key::Named(NamedKey::Enter) if chat.reviewing => Some(AssistantAction::Apply),
            Key::Named(NamedKey::Escape) if !chat.command_matches().is_empty() => {
                chat.dismissed_menu = Some(chat.field.text().to_owned());
                None
            }
            Key::Named(NamedKey::Escape) => {
                self.set_focus(Focus::Editor);
                None
            }
            Key::Named(NamedKey::Enter) if !shift => Some(AssistantAction::Send),
            Key::Named(NamedKey::Tab) if !shift && let Some(command) = chat.selected_command() => {
                chat.field.set_text(&format!("{command} "));
                chat.command_at = 0;
                None
            }
            Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown)
                if !chat.command_matches().is_empty() =>
            {
                let count = chat.command_matches().len();
                chat.command_at = if *key == Key::Named(NamedKey::ArrowDown) {
                    (chat.command_at + 1) % count
                } else {
                    (chat.command_at.min(count - 1) + count - 1) % count
                };
                None
            }
            _ => return false,
        };
        if let Some(action) = action {
            self.assistant_action(action);
        }
        self.request_redraw();
        true
    }

    fn submit_assistant(&mut self, plugin: &str) {
        let proposal = self
            .active_assistant()
            .is_some_and(|(_, session)| session.proposal.is_some());
        let Some(chat) = self.assistant_mut() else {
            return;
        };
        let draft = chat.field.text().trim();
        let mut prompt = draft.to_owned();
        if draft.starts_with('/')
            && !draft.contains(char::is_whitespace)
            && !chat
                .commands
                .iter()
                .any(|(name, _)| draft.strip_prefix('/') == Some(name))
            && let Some(choice) = chat.selected_command()
        {
            prompt = choice;
        }
        if prompt == "/diff" || (prompt.is_empty() && !chat.busy && proposal) {
            chat.field.set_text("");
            self.assistant_action(AssistantAction::Review);
            return;
        }
        if prompt == "/stop" {
            chat.field.set_text("");
            self.send_integration_action(plugin, "stop");
            return;
        }
        if prompt == "/close" {
            chat.field.set_text("");
            self.assistant_action(AssistantAction::Close);
            return;
        }
        let choice = match prompt.as_str() {
            "/model" => Some(("models", AssistantAction::Model)),
            "/reasoning" => Some(("efforts", AssistantAction::Effort)),
            "/config" => Some(("options", AssistantAction::Options)),
            "/tier" => Some(("tiers", AssistantAction::Options)),
            "/summary" => Some(("summaries", AssistantAction::Options)),
            "/permissions" => Some(("approvals", AssistantAction::Permissions)),
            _ => None,
        };
        if let Some((kind, control)) = choice
            && !chat.choices.is_empty()
        {
            chat.field.set_text("");
            if !self.show_assistant_choices(kind, control) {
                self.send_integration_action(plugin, kind);
            }
            return;
        }
        if matches!(
            prompt.as_str(),
            "/permissions full-access" | "/permissions yolo"
        ) && chat.choices.contains_key("approvals")
            && !chat.busy
        {
            chat.field.set_text("");
            self.confirm_assistant_full_access(plugin);
            return;
        }
        let Some(chat) = self.assistant_mut() else {
            return;
        };
        let slash = prompt.starts_with('/');
        if chat.busy && !slash {
            self.send_integration_action(plugin, "stop");
            return;
        }
        if !chat.signed_in && !slash {
            self.send_integration_action(plugin, "account");
            return;
        }
        if prompt.is_empty() {
            return;
        }
        let edit = chat.edit;
        let uses_selection = !slash || prompt.starts_with("/plan ");
        let attachment = uses_selection
            .then(|| chat.attachment.as_ref().map(|(_, text)| text.clone()))
            .flatten();
        let mut context = self.integration_context();
        let attachment = if edit && !slash {
            context = self.integration_context_for(None);
            let source = self
                .editor
                .active()
                .filter(|doc| doc.is_dirty() && doc.path.is_some() && doc.reading.is_none());
            if let Some(doc) = source {
                if let Some(rope) = doc.text().rope().filter(|rope| rope.len_bytes() <= 1 << 20) {
                    context = self.integration_context_for(Some(doc));
                    Some(rope.to_string())
                } else {
                    self.notify(
                        NoticeKind::Error,
                        "Save the large file before asking for edits.",
                    );
                    return;
                }
            } else {
                None
            }
        } else {
            attachment
        };
        let message = Json::object([
            ("method", text("integration/action")),
            ("protocol", Json::Number(1.0)),
            (
                "action",
                text(if slash {
                    "slash"
                } else if edit {
                    "edit"
                } else {
                    "ask"
                }),
            ),
            ("context", context),
            ("fields", Json::object([("PLUGIN_PROMPT", text(prompt))])),
            ("text", text(attachment.unwrap_or_default())),
        ]);
        let Some(session) = self.plugin_runtime.integrations.sessions.get_mut(plugin) else {
            return;
        };
        if session.process.send(message).is_err() {
            self.notify(
                NoticeKind::Error,
                "The assistant is unavailable. Open it again to reconnect.",
            );
            return;
        }
        if let Some(chat) = &mut session.assistant {
            chat.field.set_text("");
            chat.command_at = 0;
            chat.dismissed_menu = None;
            if uses_selection {
                chat.attachment = None;
            }
            if !slash {
                chat.status = "Starting…".into();
                chat.busy = true;
                chat.reviewing = false;
                chat.scroll = Some(true);
            }
        }
        self.set_focus(Focus::IntegrationComposer);
    }
}
