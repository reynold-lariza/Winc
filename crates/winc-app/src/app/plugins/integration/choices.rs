//! Session choices use the same popup and keyboard navigation as other Winc controls.

use winc_config::Json;
use winc_editor::DocumentId;

use super::{App, AssistantAction};
use crate::app::input::context_menu::{MenuEntry, MenuLabel, MenuTarget};
use crate::app::{MenuButton, MenuCommand, UserEvent};

const CHOICE_GROUPS: &[(&str, &str)] = &[
    ("tiers", "Service tier"),
    ("summaries", "Reasoning summary"),
    ("approvals", "Approvals"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AssistantChoice {
    pub(crate) title: String,
    pub(crate) detail: Option<String>,
    pub(crate) selected: bool,
    action: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AssistantMenu {
    document: DocumentId,
    kind: &'static str,
    pub(crate) rows: Vec<AssistantChoice>,
    pub(crate) entries: Vec<MenuEntry>,
}

pub(super) fn parse_choices(value: &Json) -> Vec<AssistantChoice> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .take(40)
        .filter_map(|row| {
            let action = row.get("action")?.as_str()?;
            let title = row.get("title")?.as_str()?;
            if title.is_empty()
                || action.len() > 110
                || !action.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b':' | b'-' | b'_' | b'.')
                })
            {
                return None;
            }
            Some(AssistantChoice {
                title: title.chars().filter(|c| !c.is_control()).take(70).collect(),
                detail: row
                    .get("detail")
                    .and_then(Json::as_str)
                    .map(|detail| {
                        detail
                            .chars()
                            .filter(|c| !c.is_control())
                            .take(100)
                            .collect::<String>()
                    })
                    .filter(|detail| !detail.is_empty()),
                selected: row.get("selected").and_then(Json::as_bool).unwrap_or(false),
                action: action.into(),
            })
        })
        .collect()
}

impl AssistantChoice {
    pub(crate) fn label(&self) -> MenuLabel {
        MenuLabel {
            title: self.title.clone(),
            subtitle: self.detail.clone(),
            tooltip: None,
        }
    }
}

impl App {
    pub(super) fn show_assistant_choices(
        &mut self,
        kind: &'static str,
        control: AssistantAction,
    ) -> bool {
        let Some((_, session)) = self.active_assistant() else {
            return false;
        };
        let chat = session.assistant.as_ref().unwrap();
        let control = if self.assistant_control_rect(control).is_some() {
            control
        } else {
            AssistantAction::Options
        };
        let Some(anchor) = self.assistant_control_rect(control) else {
            return false;
        };
        let mut menu = AssistantMenu {
            document: session.document,
            kind,
            rows: Vec::new(),
            entries: Vec::new(),
        };
        let mut add = |group| {
            let choices = chat.choices.get(group).into_iter().flatten();
            let start = menu.rows.len();
            menu.rows.extend(choices.cloned());
            (start..menu.rows.len())
                .map(|index| MenuEntry::Item(MenuCommand::AssistantChoice(index), !chat.busy))
                .collect::<Vec<_>>()
        };
        menu.entries = if kind == "options" {
            CHOICE_GROUPS
                .iter()
                .filter_map(|(group, title)| {
                    let items = add(*group);
                    (!items.is_empty()).then(|| MenuEntry::Submenu((*title).into(), items))
                })
                .collect()
        } else {
            add(kind)
        };
        if menu.rows.is_empty() {
            return false;
        }
        self.open_button_menu(
            MenuButton::Assistant(control),
            MenuTarget::Assistant(menu),
            (anchor.x, anchor.y),
        );
        true
    }

    pub(crate) fn assistant_menu_anchor(&self) -> Option<cpui_render::Rect> {
        let Some(MenuButton::Assistant(control)) = self.overlays.menu_button else {
            return None;
        };
        self.assistant_control_rect(control)
    }

    fn assistant_control_rect(&self, control: AssistantAction) -> Option<cpui_render::Rect> {
        self.assistant_layout()?
            .controls
            .into_iter()
            .find_map(|(action, rect, _)| (action == control).then_some(rect))
    }

    pub(in crate::app) fn choose_assistant_option(&mut self, menu: AssistantMenu, index: usize) {
        let Some((plugin, session)) = self.active_assistant() else {
            return;
        };
        let chat = session.assistant.as_ref().unwrap();
        if session.document != menu.document || chat.busy {
            return;
        }
        let Some(row) = menu.rows.get(index) else {
            return;
        };
        let current = if menu.kind == "options" {
            chat.choices
                .values()
                .flatten()
                .any(|item| item.action == row.action)
        } else {
            chat.choices
                .get(menu.kind)
                .into_iter()
                .flatten()
                .any(|item| item.action == row.action)
        };
        if current {
            let plugin = plugin.to_owned();
            if row.action == "approvals:full-access" {
                self.confirm_assistant_full_access(&plugin);
            } else {
                self.send_integration_action(&plugin, &row.action);
            }
        }
    }

    pub(super) fn confirm_assistant_full_access(&mut self, plugin: &str) {
        let plugin = plugin.to_owned();
        self.show_confirm(
            "Enable full access for ChatGPT edits?",
            "Edit commands will run without sandbox limits or approval prompts in this window. They can access and change files outside the edit snapshot. Ask, Plan, and Review stay sandboxed.",
            "Enable Full Access",
            move |accepted| accepted.then(|| UserEvent::IntegrationAction(plugin.clone(), "confirmed:full-access".into())),
        );
    }
}
