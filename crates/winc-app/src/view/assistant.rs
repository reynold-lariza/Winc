//! Conversation chrome and multiline prompt input beside the source pane.

use super::*;
use crate::app::Focus;
use crate::app::plugins::integration::{AssistantAction, AssistantLayout};

pub(super) fn draw_dock(app: &mut App, frame: &mut Frame<'_>) {
    let Some(layout) = app.assistant_layout() else {
        return;
    };
    app.with_assistant_preview(|app| {
        app.poll_markdown();
        app.advance_markdown();
        frame.within(layout.transcript, |frame| {
            super::preview::markdown::draw(app, frame, layout.transcript);
        });
    });
    draw(app, frame, &layout);
}

fn draw(app: &mut App, frame: &mut Frame<'_>, layout: &AssistantLayout) {
    let palette = std::sync::Arc::clone(&app.palette);
    let p = &*palette;
    let Some((status, attachment, signed_in, busy)) = app.assistant_text() else {
        return;
    };
    let status = status.to_owned();
    let attachment = attachment.map(str::to_owned);
    let header = layout.header;
    let footer = layout.footer;
    frame.rect(
        Rect::new(header.x - 1.0, header.y, 1.0, footer.bottom() - header.y),
        p.separator,
    );
    frame.surface(header, p.editor_bg);
    frame.surface(footer, p.editor_bg);
    for y in [header.bottom() - 1.0, footer.y] {
        frame.rect(Rect::new(header.x, y, header.w, 1.0), p.text.alpha(0.14));
    }
    if header.w >= 278.0 {
        let title = Rect::new(header.x + 12.0, header.y, header.w - 205.0, header.h);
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
    let options = app.assistant_options();
    for &(action, rect, label) in &layout.controls {
        let label = match (action, options) {
            (AssistantAction::Model, Some((model, _))) => model,
            (AssistantAction::Effort, Some((_, effort))) => effort,
            _ => label,
        };
        let primary = matches!(
            action,
            AssistantAction::Send | AssistantAction::Review | AssistantAction::Apply
        );
        let (x, y) = app.mouse();
        let bg = if rect.contains(x, y) {
            p.hover
        } else if primary {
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

    for row in &layout.menu {
        frame.rect_clipped(
            row.rect,
            3.0,
            if row.selected { p.hover } else { p.group_bg },
            row.rect,
        );
        let name_width = 92.0_f32.min(row.rect.w * 0.48);
        let name = Rect::new(row.rect.x + 8.0, row.rect.y, name_width, row.rect.h);
        ui_text(
            frame,
            app,
            name.x,
            name,
            &format!("/{}", row.name),
            p.accent,
            name,
        );
        let details = Rect::new(
            name.right() + 4.0,
            name.y,
            (row.rect.right() - name.right() - 9.0).max(0.0),
            name.h,
        );
        ui_text_small(
            frame,
            app,
            details.x,
            details,
            &row.description,
            p.text_muted,
            details,
        );
    }
}
