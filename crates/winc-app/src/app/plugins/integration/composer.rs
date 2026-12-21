//! Native composer and controls for a coding session.

use cpui_render::Rect;
use winc_config::Json;
use winc_editor::DocumentId;

use super::{App, NoticeKind, text};
use crate::app::{Focus, TextField};

pub(super) struct Composer {
    pub(super) field: TextField,
    pub(super) busy: bool,
    pub(super) status: String,
    signed_in: bool,
    edit: bool,
    attachment: Option<(String, String)>,
    pub(super) scroll: Option<bool>,
    pub(super) reviewing: bool,
}

impl Composer {
    pub(super) fn new() -> Self {
        Self {
            field: TextField::multiline(),
            busy: false,
            status: "Connecting…".into(),
            signed_in: false,
            edit: false,
            attachment: None,
            scroll: Some(false),
            reviewing: false,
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AssistantAction {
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
}

impl App {
    pub(super) fn show_integration_document(&mut self, document: DocumentId, assistant: bool) {
        if let Some(pane) = self
            .editor
            .panes
            .tree
            .panes()
            .into_iter()
            .find(|pane| self.editor.pane_tabs(*pane).0.contains(&document))
        {
            self.focus_pane(pane);
        }
        if let Some(index) = self.editor.index_of(document) {
            self.activate_tab(index);
            if assistant {
                self.set_focus(Focus::IntegrationComposer);
            }
        }
    }

    pub(crate) fn assistant_layout(&self) -> Option<AssistantLayout> {
        let (_, session) = self.active_assistant()?;
        let chat = session.assistant.as_ref()?;
        let area = self.layout.editor;
        if area.w < 200.0 || area.h < 160.0 {
            return None;
        }
        let header = Rect::new(area.x, area.y, area.w, 38.0);
        if chat.reviewing {
            let footer = Rect::new(area.x, area.bottom() - 48.0, area.w, 48.0);
            return Some(AssistantLayout {
                transcript: Rect::new(area.x, header.bottom(), area.w, footer.y - header.bottom()),
                header,
                footer,
                input: Rect::default(),
                controls: vec![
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
        let footer = Rect::new(area.x, area.bottom() - 110.0, area.w, 110.0);
        let input = Rect::new(footer.x + 18.0, footer.y + 32.0, footer.w - 36.0, 40.0);
        let transcript = Rect::new(area.x, header.bottom(), area.w, footer.y - header.bottom());
        let mut controls = vec![
            (
                AssistantAction::New,
                Rect::new(header.right() - 46.0, header.y + 6.0, 38.0, 25.0),
                "New",
            ),
            (
                AssistantAction::History,
                Rect::new(header.right() - 108.0, header.y + 6.0, 58.0, 25.0),
                "History",
            ),
            (
                AssistantAction::Account,
                Rect::new(header.right() - 177.0, header.y + 6.0, 65.0, 25.0),
                "Account",
            ),
            (
                AssistantAction::Mode,
                Rect::new(footer.x + 12.0, footer.bottom() - 32.0, 94.0, 24.0),
                if chat.edit {
                    "Edit snapshot"
                } else {
                    "Ask  ▾"
                },
            ),
            (
                AssistantAction::Send,
                Rect::new(footer.right() - 70.0, footer.bottom() - 34.0, 58.0, 28.0),
                if chat.busy { "Stop" } else { "Send" },
            ),
        ];
        if session.proposal.is_some() {
            controls.push((
                AssistantAction::Review,
                Rect::new(footer.x + 12.0, footer.y + 6.0, 104.0, 22.0),
                "Review edits",
            ));
        } else if chat.attachment.is_some() {
            controls.push((
                AssistantAction::Remove,
                Rect::new(footer.right() - 78.0, footer.y + 6.0, 66.0, 22.0),
                "Remove",
            ));
        }
        Some(AssistantLayout {
            transcript,
            header,
            footer,
            input,
            controls,
        })
    }

    fn active_assistant(&self) -> Option<(&str, &super::Integration)> {
        let document = self.editor.active()?.id;
        self.plugin_runtime
            .integrations
            .sessions
            .iter()
            .find(|(_, session)| session.document == document && session.assistant.is_some())
            .map(|(plugin, session)| (plugin.as_str(), session))
    }

    fn assistant_mut(&mut self) -> Option<&mut Composer> {
        let document = self.editor.active()?.id;
        self.plugin_runtime
            .integrations
            .sessions
            .values_mut()
            .find(|session| session.document == document)?
            .assistant
            .as_mut()
    }

    pub(crate) fn assistant_field(&mut self) -> Option<&mut TextField> {
        Some(&mut self.assistant_mut()?.field)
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
        if let Some((action, _, _)) = layout
            .controls
            .iter()
            .find(|(_, rect, _)| rect.contains(x, y))
        {
            self.assistant_action(*action);
        } else if layout.input.w > 0.0 && layout.input.inset(-6.0, -6.0).contains(x, y) {
            self.set_focus(Focus::IntegrationComposer);
            self.click_field(x, y);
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
        match action {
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
                let _ = self.open_integration_link(&format!("winc-integration:{plugin}/host-back"));
            }
            AssistantAction::Discard => self.send_integration_action(&plugin, "discard"),
            AssistantAction::Apply => {
                let _ =
                    self.open_integration_link(&format!("winc-integration:{plugin}/host-apply"));
            }
            AssistantAction::Review => {
                let _ =
                    self.open_integration_link(&format!("winc-integration:{plugin}/host-review"));
            }
        }
        self.request_redraw();
    }

    fn submit_assistant(&mut self, plugin: &str) {
        let Some(chat) = self.assistant_mut() else {
            return;
        };
        if chat.busy {
            self.send_integration_action(plugin, "stop");
            return;
        }
        if !chat.signed_in {
            self.send_integration_action(plugin, "account");
            return;
        }
        let prompt = chat.field.text().trim().to_owned();
        if prompt.is_empty() {
            return;
        }
        let edit = chat.edit;
        let attachment = chat.attachment.as_ref().map(|(_, text)| text.clone());
        let mut context = self.integration_context();
        let attachment = if edit {
            let source = self
                .editor
                .panes
                .tree
                .panes()
                .into_iter()
                .filter(|pane| *pane != self.editor.panes.focused)
                .filter_map(|pane| self.editor.pane_tabs(pane).1)
                .filter_map(|id| self.editor.document(id))
                .find(|doc| doc.is_dirty() && doc.path.is_some() && doc.reading.is_none());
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
            ("action", text(if edit { "edit" } else { "ask" })),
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
            chat.attachment = None;
            chat.status = "Starting…".into();
            chat.busy = true;
            chat.reviewing = false;
            chat.scroll = Some(true);
        }
        self.set_focus(Focus::IntegrationComposer);
    }
}
