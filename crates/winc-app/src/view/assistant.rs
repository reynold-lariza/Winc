//! Conversation chrome and multiline prompt input beside the source pane.

use super::*;
use crate::app::Focus;
use crate::app::plugins::integration::{AssistantAction, AssistantLayout};

pub(super) fn draw_dock(app: &mut App, frame: &mut Frame<'_>) {
    let Some(layout) = app.assistant_layout() else {
        return;
    };
    if app.assistant_presence().is_some_and(|(empty, _)| empty) {
        draw_empty(app, frame, layout.transcript);
    } else {
        app.with_assistant_preview(|app| {
            app.poll_markdown();
            app.advance_markdown();
            frame.within(layout.transcript, |frame| {
                super::preview::markdown::draw(app, frame, layout.transcript);
            });
        });
    }
    draw(app, frame, &layout);
}

fn draw_empty(app: &App, frame: &mut Frame<'_>, area: Rect) {
    if area.h < 94.0 {
        return;
    }
    let p = &app.palette;
    let y = area.y + (area.h * 0.18).clamp(12.0, 100.0);
    let x = area.x + area.w / 2.0;
    let badge = Rect::new(x - 19.0, y, 38.0, 38.0);
    frame.rect_clipped(badge, 10.0, p.accent.alpha(0.16), area);
    icons::sparkle(frame, center(badge), p.accent, area);
    let title = Rect::new(area.x + 14.0, badge.bottom() + 8.0, area.w - 28.0, 26.0);
    let width = frame.measure(Font::ui(app.fonts.ui), "Chat with your project");
    ui_text(
        frame,
        app,
        x - width / 2.0,
        title,
        "Chat with your project",
        p.text,
        area,
    );
    let message = "Ask a question or attach selected code.";
    let hint = Rect::new(title.x, title.bottom(), title.w, 19.0);
    let width = frame.measure(Font::ui(app.fonts.ui_small), message);
    ui_text_small(
        frame,
        app,
        x - width.min(hint.w) / 2.0,
        hint,
        message,
        p.text_muted,
        hint,
    );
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
    frame.rect(
        Rect::new(header.x, header.bottom() - 1.0, header.w, 1.0),
        p.separator,
    );

    let left = header.x + if header.w >= 288.0 { 33.0 } else { 12.0 };
    let title = Rect::new(left, header.y, header.right() - 195.0 - left, header.h);
    if header.w >= 288.0 {
        icons::sparkle(
            frame,
            (header.x + 19.0, header.y + header.h / 2.0),
            p.accent,
            header,
        );
    }
    ui_text(frame, app, title.x, title, "ChatGPT", p.text, title);

    if layout.input.w > 0.0 {
        let reserved = layout
            .controls
            .iter()
            .find_map(|(action, rect, _)| {
                matches!(
                    action,
                    AssistantAction::Remove | AssistantAction::Permissions
                )
                .then_some(rect.x)
            })
            .unwrap_or(footer.right() - 2.0);
        if !layout
            .controls
            .iter()
            .any(|(action, _, _)| *action == AssistantAction::Review)
        {
            let x = footer.x + 14.0;
            let row = Rect::new(x, footer.y + 2.0, reserved - x - 10.0, 30.0);
            if let Some(name) = attachment {
                draw_status(app, frame, row, &format!("Selection · {name}"), p.accent);
            } else {
                draw_status(app, frame, row, &status, p.text_muted);
            }
        }
        draw_composer(app, frame, layout, signed_in);
    }
    let options = app.assistant_options();
    let (_, permission) = app.assistant_presence().unwrap_or_default();
    for &(action, rect, label) in &layout.controls {
        let label = match (action, options) {
            (AssistantAction::Model, Some((model, _))) => model,
            (AssistantAction::Effort, Some((_, effort))) => effort,
            (AssistantAction::Permissions, _) => permission,
            _ => label,
        };
        draw_control(app, frame, action, rect, label, busy);
    }
    draw_slash(app, frame, layout);
}

fn draw_status(app: &App, frame: &mut Frame<'_>, rect: Rect, text: &str, color: Color) {
    let lines = winc_layout::wrap_text(text, rect.w, |s| {
        frame.measure(Font::ui(app.fonts.ui_small), s)
    });
    let height = if lines.len() > 1 {
        rect.h / 2.0
    } else {
        rect.h
    };
    for (index, line) in lines.iter().take(2).enumerate() {
        let row = Rect::new(rect.x, rect.y + index as f32 * height, rect.w, height);
        if index == 1 && lines.len() > 2 {
            let last = format!("{line}…");
            let line = truncate_end(frame, &last, app.fonts.ui_small, row.w);
            ui_text_small(frame, app, row.x, row, &line, color, row);
        } else {
            ui_text_small(frame, app, row.x, row, line, color, row);
        }
    }
}

fn draw_composer(app: &mut App, frame: &mut Frame<'_>, layout: &AssistantLayout, signed_in: bool) {
    let p = std::sync::Arc::clone(&app.palette);
    let focused = app.focus == Focus::IntegrationComposer;
    let footer = layout.footer;
    let card = Rect::new(
        footer.x + 11.0,
        footer.y + 30.0,
        footer.w - 22.0,
        footer.h - 38.0,
    );
    let border = if focused {
        p.accent.alpha(0.46)
    } else {
        p.text.alpha(0.17)
    };
    frame.rect_clipped(card, 9.0, border, footer);
    frame.rect_clipped(card.inset(1.0, 1.0), 8.0, p.group_bg, footer);

    let mut field = app
        .assistant_field()
        .map(std::mem::take)
        .unwrap_or_default();
    if !field.is_multiline() {
        field = TextField::multiline();
    }
    let wrap = wrap_area_field(app, frame, layout.input.w, &mut field, focused);
    let placeholder = if signed_in {
        "Message ChatGPT…  / for commands"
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

fn draw_control(
    app: &App,
    frame: &mut Frame<'_>,
    action: AssistantAction,
    rect: Rect,
    label: &str,
    busy: bool,
) {
    let p = &app.palette;
    let (x, y) = app.mouse();
    let active = app.overlays.menu_button == Some(MenuButton::Assistant(action));
    let hovering = rect.contains(x, y);
    let primary = matches!(
        action,
        AssistantAction::Send | AssistantAction::Review | AssistantAction::Apply
    );
    let highlighted = action == AssistantAction::Permissions && label == "Full access";
    let tinted = if highlighted { p.warning } else { p.accent };
    if active || hovering || primary || highlighted {
        let bg = if active || hovering {
            p.hover
        } else {
            tinted.alpha(0.17)
        };
        frame.rect_clipped(rect, 5.0, bg, rect);
    }
    let color = if highlighted {
        tinted
    } else if primary && !busy {
        p.accent
    } else if hovering {
        p.text
    } else {
        p.text_muted
    };
    match action {
        AssistantAction::Close => icons::close(frame, center(rect), 9.5, color, rect),
        AssistantAction::Options => icons::gear(frame, center(rect), color, rect),
        AssistantAction::Send if busy => icons::stop(frame, center(rect), color, rect),
        AssistantAction::Send => icons::stroke(frame, icons::Icon::Send, center(rect), color, rect),
        AssistantAction::Model | AssistantAction::Effort | AssistantAction::Permissions => {
            let label = truncate_end(frame, label, app.fonts.ui_small, (rect.w - 23.0).max(0.0));
            ui_text_small(frame, app, rect.x + 5.0, rect, &label, color, rect);
            icons::chevron(
                frame,
                (rect.right() - 8.0, center(rect).1),
                6.0,
                icons::Direction::Down,
                color,
                rect,
            );
        }
        _ => {
            let width = frame.measure(Font::ui(app.fonts.ui_small), label);
            ui_text_small(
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
}

fn draw_slash(app: &App, frame: &mut Frame<'_>, layout: &AssistantLayout) {
    let p = &app.palette;
    let (Some(first), Some(last)) = (layout.menu.first(), layout.menu.last()) else {
        return;
    };
    let list = Rect::new(
        first.rect.x,
        first.rect.y,
        first.rect.w,
        last.rect.bottom() - first.rect.y,
    );
    frame.rect_clipped(list.inset(-2.0, -3.0), 8.0, p.separator, layout.transcript);
    frame.rect_clipped(list.inset(-1.0, -2.0), 7.0, p.group_bg, layout.transcript);
    let (x, y) = app.mouse();
    for row in &layout.menu {
        if row.selected || row.rect.contains(x, y) {
            frame.rect_clipped(row.rect, 4.0, p.hover, row.rect);
        }
        let name_width = 105.0_f32.min(row.rect.w * 0.46);
        let name = Rect::new(row.rect.x + 8.0, row.rect.y, name_width, row.rect.h);
        ui_text_small(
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
        let text = truncate_end(frame, &row.description, app.fonts.ui_small, details.w);
        ui_text_small(frame, app, details.x, details, &text, p.text_muted, details);
    }
}
