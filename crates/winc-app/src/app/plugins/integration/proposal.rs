//! Validation and atomic editor-side application of integration text proposals.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use winc_config::Json;
use winc_core::{Lines, Selection};
use winc_editor::Document;

use crate::app::{App, NoticeKind};

pub(super) struct Proposal {
    root: PathBuf,
    files: Vec<File>,
}

struct File {
    path: PathBuf,
    base: Option<String>,
    text: String,
}

impl Proposal {
    pub(super) fn parse(value: &Json) -> Option<Self> {
        let root = PathBuf::from(value.get("root")?.as_str()?);
        if !root.is_absolute() || winc_backend::is_remote(&root) {
            return None;
        }
        let values = value.get("files")?.as_array()?;
        if values.is_empty() || values.len() > 100 {
            return None;
        }
        let mut seen = HashSet::new();
        let files = values
            .iter()
            .map(|value| {
                let path = PathBuf::from(value.get("path")?.as_str()?);
                if path.as_os_str().is_empty()
                    || !path
                        .components()
                        .all(|part| matches!(part, Component::Normal(_)))
                    || path.to_string_lossy().contains('\\')
                    || !seen.insert(path.clone())
                {
                    return None;
                }
                let text = value.get("text")?.as_str()?.to_owned();
                let base = match value.get("base")? {
                    Json::Null => None,
                    Json::String(text) => Some(text.clone()),
                    _ => return None,
                };
                (text.len() <= 1 << 20 && base.as_ref().is_none_or(|base| base.len() <= 1 << 20))
                    .then_some(File { path, base, text })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self { root, files })
    }

    pub(super) fn markdown(&self, link_plugin: Option<&str>) -> String {
        let mut out = String::from("## Review changes\n\n");
        if let Some(plugin) = link_plugin {
            out.push_str(&format!(
                "[Back to chat](winc-integration:{plugin}/host-back) · [Apply to editor](winc-integration:{plugin}/host-apply) · [Discard](winc-integration:{plugin}/discard)\n\n"
            ));
        }
        for file in &self.files {
            let name: String = file
                .path
                .to_string_lossy()
                .chars()
                .flat_map(|character| {
                    let escaped = "\\`*_{}[]()<>#!|".contains(character);
                    escaped
                        .then_some('\\')
                        .into_iter()
                        .chain(std::iter::once(character))
                })
                .collect();
            out.push_str(&format!("### {name}\n"));
            let base = file.base.as_deref().unwrap_or("");
            let old = winc_core::diff::lines(base);
            let new = winc_core::diff::lines(&file.text);
            let mut changes = String::new();
            for hunk in winc_core::diff::line_hunks(base, &file.text) {
                changes.push_str(&format!(
                    "@@ -{},{} +{},{} @@\n",
                    hunk.old.start + 1,
                    hunk.old.len(),
                    hunk.new.start + 1,
                    hunk.new.len()
                ));
                for (prefix, lines) in [("-", &old[hunk.old]), ("+", &new[hunk.new])] {
                    for line in lines {
                        changes.push_str(prefix);
                        changes.push_str(line.trim_end_matches(['\r', '\n']));
                        changes.push('\n');
                    }
                }
            }
            if changes.is_empty() && file.base.is_none() {
                changes.push_str("+ (empty file)\n");
            }
            fenced(&mut out, &changes);
        }
        out
    }
}

fn fenced(output: &mut String, text: &str) {
    let longest = text
        .split(|character| character != '`')
        .map(str::len)
        .max()
        .unwrap_or(0);
    let fence = "`".repeat((longest + 1).max(3));
    output.push_str(&format!("\n{fence}diff\n{text}\n{fence}\n"));
}

fn destination(root: &Path, relative: &Path) -> Result<PathBuf, String> {
    let path = root.join(relative);
    let mut ancestor = path.as_path();
    loop {
        if winc_backend::fs::symlink_metadata(ancestor).is_ok() {
            let real = winc_config::files::canonicalize(ancestor)
                .map_err(|_| "Cannot resolve an edit destination.")?;
            if real != ancestor || !real.starts_with(root) {
                return Err(
                    "An edit destination follows a symbolic link or leaves the workspace.".into(),
                );
            }
            break;
        }
        ancestor = ancestor
            .parent()
            .ok_or("Cannot resolve an edit destination.")?;
    }
    Ok(path)
}

impl App {
    pub(in crate::app) fn apply_integration_proposal(&mut self, plugin: &str, revision: u64) {
        let proposal = self
            .plugin_runtime
            .integrations
            .sessions
            .get_mut(plugin)
            .filter(|session| session.proposal_revision == revision)
            .and_then(|session| session.proposal.take());
        let Some(proposal) = proposal else {
            return;
        };
        match prepare_edits(&mut self.editor, &proposal, |path| {
            self.link
                .shared
                .integration_opened_elsewhere(path, self.link.key)
        }) {
            Ok(jobs) => {
                let _ = self.open_integration_link(&format!("winc-integration:{plugin}/host-back"));
                for (index, content) in jobs {
                    let document = &mut self.editor.documents[index];
                    let end = document.text().end_pos();
                    document.replace_text_range(0..end, content, Selection::point(0));
                }
                self.lsp_documents_changed();
                self.relayout();
                self.request_redraw();
                self.notify(
                    NoticeKind::Info,
                    "Proposed edits applied to editor buffers. Review and save them normally.",
                );
                self.send_integration_action(plugin, "applied");
            }
            Err(message) => {
                if let Some(session) = self.plugin_runtime.integrations.sessions.get_mut(plugin) {
                    session.proposal = Some(proposal);
                }
                self.notify(NoticeKind::Error, message);
            }
        }
    }
}

fn prepare_edits(
    editor: &mut winc_editor::Editor,
    proposal: &Proposal,
    opened_elsewhere: impl Fn(&Path) -> bool,
) -> Result<Vec<(usize, String)>, String> {
    let root = editor.root().ok_or("The workspace was closed.")?;
    let root =
        winc_config::files::canonicalize(root).map_err(|_| "The workspace is unavailable.")?;
    if root != proposal.root || editor.all_locked() {
        return Err("The workspace changed or is read-only. Generate a new proposal.".into());
    }
    let mut prepared = Vec::new();
    for file in &proposal.files {
        let path = editor.document_path(&destination(&root, &file.path)?);
        if opened_elsewhere(&path) {
            return Err("An edit destination is open in another window.".into());
        }
        let index = editor
            .documents
            .iter()
            .position(|document| document.path.as_ref() == Some(&path));
        if let Some(index) = index {
            let document = &mut editor.documents[index];
            if document.readonly_reason().is_some()
                || document.in_provisional()
                || document.check_overwrite()
                || document
                    .text()
                    .rope()
                    .is_none_or(|rope| Some(rope.to_string()) != file.base)
            {
                return Err(format!(
                    "{} changed or is read-only. No edits were applied.",
                    file.path.display()
                ));
            }
            prepared.push((Some(index), path, None, file.text.clone()));
        } else if let Some(base) = &file.base {
            let document = Document::open(editor.allocate_id(), path.clone()).map_err(|_| {
                format!(
                    "Cannot read {}. No edits were applied.",
                    file.path.display()
                )
            })?;
            if document.readonly_reason().is_some()
                || document
                    .text()
                    .rope()
                    .is_none_or(|rope| rope != base.as_str())
            {
                return Err(format!(
                    "{} changed. No edits were applied.",
                    file.path.display()
                ));
            }
            prepared.push((None, path, Some(document), file.text.clone()));
        } else {
            if winc_backend::fs::symlink_metadata(&path).is_ok() {
                return Err(format!(
                    "{} already exists. No edits were applied.",
                    file.path.display()
                ));
            }
            let mut document = Document::from_text(editor.allocate_id(), "");
            document.path = Some(path.clone());
            document.history.mark_unsaved();
            document.choose_language(winc_syntax::detect(&path.to_string_lossy()));
            prepared.push((None, path, Some(document), file.text.clone()));
        }
    }
    Ok(prepared
        .into_iter()
        .map(|(index, _, document, content)| {
            let index = index.unwrap_or_else(|| editor.insert_document(document.unwrap()));
            (index, content)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_multi_file_proposals_leave_every_buffer_unchanged() {
        let root =
            std::env::temp_dir().join(format!("winc-integration-edits-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let root = winc_config::files::canonicalize(root).unwrap();
        std::fs::write(root.join("first.txt"), "first").unwrap();
        std::fs::write(root.join("second.txt"), "changed outside Winc").unwrap();
        let mut editor = winc_editor::Editor::default();
        editor.open_folder(&root).unwrap();
        let index = editor.open(&root.join("first.txt"));
        let proposal = Proposal {
            root: root.clone(),
            files: vec![
                File {
                    path: "first.txt".into(),
                    base: Some("first".into()),
                    text: "updated".into(),
                },
                File {
                    path: "second.txt".into(),
                    base: Some("second".into()),
                    text: "updated".into(),
                },
            ],
        };
        let before = editor.documents.len();
        assert!(prepare_edits(&mut editor, &proposal, |_| false).is_err());
        assert_eq!(editor.documents.len(), before);
        assert_eq!(
            editor.documents[index].text().rope().unwrap().to_string(),
            "first"
        );
        std::fs::write(root.join("second.txt"), "second").unwrap();
        assert!(prepare_edits(&mut editor, &proposal, |_| true).is_err());
        let jobs = prepare_edits(&mut editor, &proposal, |_| false).unwrap();
        for (index, text) in jobs {
            let document = &mut editor.documents[index];
            assert!(document.replace_text_range(
                0..document.text().end_pos(),
                text,
                Selection::point(0)
            ));
            assert!(document.is_dirty());
        }
        assert_eq!(
            std::fs::read_to_string(root.join("first.txt")).unwrap(),
            "first"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("second.txt")).unwrap(),
            "second"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn proposal_destinations_refuse_symlink_ancestors() {
        let root =
            std::env::temp_dir().join(format!("winc-integration-symlink-{}", std::process::id()));
        std::fs::create_dir_all(root.join("real")).unwrap();
        let root = winc_config::files::canonicalize(root).unwrap();
        std::os::unix::fs::symlink(root.join("real"), root.join("link")).unwrap();
        assert!(destination(&root, Path::new("link/new.txt")).is_err());
        assert!(destination(&root, Path::new("real/new.txt")).is_ok());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn proposal_rejects_traversal_and_repeated_targets() {
        for paths in [
            ["../escape", "valid"],
            ["same", "same"],
            ["/absolute", "valid"],
        ] {
            let value = Json::object([
                ("root", Json::String("/workspace".into())),
                (
                    "files",
                    Json::Array(
                        paths
                            .into_iter()
                            .map(|path| {
                                Json::object([
                                    ("path", Json::String(path.into())),
                                    ("base", Json::Null),
                                    ("text", Json::String("new".into())),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ]);
            assert!(Proposal::parse(&value).is_none());
        }
    }
}
