use std::path::PathBuf;

use psstates_core::backup;

use crate::Service;

impl Service {
    pub fn export_backup(&self, path: PathBuf) {
        self.spawn_blocking(move |inner| {
            let files = backup::export_backup(&inner.store, &path)?;
            Ok(format!("Exported {files} file(s) to {}", path.display()))
        });
    }

    /// Accepts backups of this version and of the old Unity version. Existing
    /// data is overwritten by the backup's files.
    pub fn import_backup(&self, path: PathBuf) {
        self.spawn_blocking(move |inner| Ok(backup::import_backup(&inner.store, &path)?.summary()));
    }
}
