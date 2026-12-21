//! Conversation chrome and multiline prompt input beside the source pane.

use super::*;
use crate::app::Focus;
use crate::app::plugins::integration::{AssistantAction, AssistantLayout};

pub(super) fn draw(app: &mut App, frame: &mut Frame<'_>, layout: &AssistantLayout) {
    let palette = std::sync::Arc::clone(&app.palette);
    let p = &*palette;
    let Some((status, attachment, signed_in, busy)) = app.assistant_text() else {
        return;
    };
    let status = status.to_owned();
    let attachment = attachment.map(str::to_owned);
    let header = layout.header;
    let footer = layout.footer;
    frame.surface(header, p.editor_bg);
    frame.surface(footer, p.editor_bg);
    for y in [header.bottom() - 1.0, footer.y] {
        frame.rect(Rect::new(header.x, y, header.w, 1.0), p.text.alpha(0.14));
    }
    if header.w >= 270.0 {
        let title = Rect::new(header.x + 12.0, header.y, header.w - 191.0, header.h);
        ui_text(frame, app, title.x, title, "ChatGPT", p.text, title);
    }
    let line = Rect::new(footer.x + 13.0, footer.y + 5.0, footer.w - 93.0, 23.0);
    if layout.input.w > 0.0
        && !layout
            .controls
            .iter()
            .any(|(action, _, _)| matches!(action, AssistantAction::Review))
    {
        if let Some(name) = attachment {
            ui_text(
                frame,
                app,
                line.x,
                line,
                &format!("Selection · {name}"),
                p.accent,
                line,
            );
        } else {
            ui_text(frame, app, line.x, line, &status, p.text_muted, line);
        }
    }
    if layout.input.w > 0.0 {
        let focused = app.focus == Focus::IntegrationComposer;
        let box_rect = layout.input.inset(-6.0, -4.0);
        frame.rect_clipped(
            box_rect,
            6.0,
            if focused {
                p.accent.alpha(0.6)
            } else {
                p.text.alpha(0.22)
            },
            footer,
        );
        frame.rect_clipped(box_rect.inset(1.0, 1.0), 5.0, p.editor_bg, footer);
        let mut field = app
            .assistant_field()
            .map(std::mem::take)
            .unwrap_or_default();
        if !field.is_multiline() {
            field = TextField::multiline();
        }
        let wrap = wrap_area_field(app, frame, layout.input.w, &mut field, focused);
        let placeholder = if signed_in {
            "Ask about your code…"
        } else {
            "Sign in to ask about your code"
        };
        let caret = draw_area_field(
            app,
            frame,
            layout.input,
            &mut field,
            wrap,
            placeholder,
            focused,
        );
        if let Some(slot) = app.assistant_field() {
            *slot = field;
        }
        if let Some(caret) = caret {
            app.ime.cursor = Some(caret);
        }
    }
    for &(action, rect, label) in &layout.controls {
        let primary = matches!(
            action,
            AssistantAction::Send | AssistantAction::Review | AssistantAction::Apply
        );
        let bg = if primary {
            p.accent.alpha(0.18)
        } else {
            p.text.alpha(0.065)
        };
        frame.rect_clipped(rect, 5.0, bg, rect);
        let color = if primary && !busy { p.accent } else { p.text };
        let width = frame.measure(Font::ui(app.fonts.ui), label);
        ui_text(
            frame,
            app,
            rect.x + ((rect.w - width) / 2.0).max(3.0),
            rect,
            label,
            color,
            rect,
        );
    }
}
