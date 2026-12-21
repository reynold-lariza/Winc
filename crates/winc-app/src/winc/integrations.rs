//! Cross-window ownership checks for local integration edits.

use std::path::Path;

use super::{Shared, WindowKey};

impl Shared {
    /// Check ownership across alternate spellings of the same local destination.
    pub(crate) fn integration_opened_elsewhere(
        &self,
        path: &Path,
        except: Option<WindowKey>,
    ) -> bool {
        let real = winc_editor::canonical_path(path);
        self.documents
            .borrow()
            .iter()
            .any(|(key, open)| Some(*key) != except && winc_editor::canonical_path(open) == real)
    }
}
