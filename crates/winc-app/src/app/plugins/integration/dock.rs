//! A right dock independent of the editor's document and split layout.

use cpui_render::Rect;
use winit::event::MouseScrollDelta;

use super::{App, Focus};

impl App {
    pub(crate) fn assistant_area(&self) -> Rect {
        self.plugin_runtime.integrations.area
    }

    #[cfg(test)]
    pub(in crate::app) fn assistant_reading(&self) -> Option<&str> {
        let reading = self
            .active_assistant()?
            .1
            .assistant
            .as_ref()?
            .document
            .as_ref()?
            .reading
            .as_ref()?;
        match reading {
            winc_editor::Reading::Ready(text) => Some(text),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(in crate::app) fn assistant_markdown_current(&mut self) -> bool {
        let mut current = false;
        self.with_assistant_preview(|app| current = app.markdown_current());
        current
    }

    pub(in crate::app) fn place_assistant_dock(&mut self) {
        self.plugin_runtime.integrations.area = Rect::default();
        let editor = self.layout.editor;
        if self.active_assistant().is_none() || editor.w < 410.0 || editor.h < 230.0 {
            return;
        }
        let width = (editor.w * 0.40).clamp(260.0, 580.0).min(editor.w - 178.0);
        let left = editor.right() - width;
        self.plugin_runtime.integrations.area = Rect::new(left, editor.y, width, editor.h);
        let layout = &mut self.layout;
        layout.editor.w -= width + 1.0;
        for rect in [&mut layout.tabs, &mut layout.text] {
            rect.w = (rect.right().min(left - 1.0) - rect.x).max(0.0);
        }
        if layout.search.h > 0.0 {
            layout.search.w = layout.search.w.min((layout.editor.w - 48.0).max(0.0));
            layout.search.x = left - layout.search.w - 20.0;
        }
    }

    /// Reuse Winc's Markdown renderer with the dock's own reading document and cache.
    /// The temporary document is never registered as an editor tab.
    pub(crate) fn with_assistant_preview(&mut self, f: impl FnOnce(&mut App)) {
        let area = self.assistant_area();
        let Some(chat) = self.assistant_mut().filter(|_| area.w > 0.0) else {
            return;
        };
        let (Some(document), Some(preview)) = (chat.document.take(), chat.preview.take()) else {
            return;
        };
        let saved_preview = std::mem::replace(&mut self.preview.markdown, preview);
        let saved_editor = std::mem::replace(&mut self.layout.editor, area);
        let saved_hits = std::mem::take(&mut self.hits);
        let saved_bars = std::mem::take(&mut self.scroll.bars);
        let saved_background = std::mem::replace(&mut self.panes.drawing_background, true);
        let saved_active = self.editor.active.replace(self.editor.documents.len());
        self.editor.documents.push(document);
        f(self);
        let document = self.editor.documents.pop();
        self.editor.active = saved_active;
        self.panes.drawing_background = saved_background;
        self.layout.editor = saved_editor;
        self.scroll.bars = saved_bars;
        let hits = std::mem::replace(&mut self.hits, saved_hits);
        let preview = std::mem::replace(&mut self.preview.markdown, saved_preview);
        if let Some(chat) = self.assistant_mut() {
            chat.document = document;
            chat.preview = Some(preview);
            chat.links = hits.markdown_links;
            chat.copy = hits.markdown_copy;
        }
    }

    pub(in crate::app) fn scroll_assistant(
        &mut self,
        x: f32,
        y: f32,
        delta: MouseScrollDelta,
    ) -> bool {
        if !self.assistant_area().contains(x, y) {
            return false;
        }
        let scale = self
            .frame
            .renderer
            .as_ref()
            .map_or(1.0, |renderer| renderer.scale());
        let dy = match delta {
            MouseScrollDelta::LineDelta(_, lines) => lines * 48.0,
            MouseScrollDelta::PixelDelta(point) => point.y as f32 / scale,
        };
        if let Some(chat) = self.assistant_mut()
            && let Some(preview) = &mut chat.preview
        {
            chat.scroll = None;
            preview.scroll_to(preview.scroll() - dy);
        }
        self.request_redraw();
        true
    }

    pub(super) fn press_assistant_transcript(&mut self, x: f32, y: f32) {
        self.set_focus(Focus::IntegrationComposer);
        let link = self
            .active_assistant()
            .and_then(|(_, session)| {
                session
                    .assistant
                    .as_ref()?
                    .links
                    .iter()
                    .find(|(rect, ..)| rect.contains(x, y))
            })
            .map(|(_, url, ..)| url.clone());
        let Some(link) = link else { return };
        if link == crate::app::preview::markdown::laid::COPY {
            if let Some(code) = self.assistant_mut().and_then(|chat| chat.copy.clone()) {
                self.set_clipboard(code.to_string(), false);
                self.flash("Code copied.");
            }
        } else if link.starts_with("winc-integration:") {
            self.open_assistant_link(&link);
        } else if link.starts_with("https://") || link.starts_with("http://") {
            self.open_link(&link);
        }
    }
}
