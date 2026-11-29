use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use psstates_core::{legacy, paths};

use crate::state::Inner;
use crate::Service;

impl Service {
    /// The old Unity version's `Profiles` folder, if it still exists.
    pub fn legacy_folder(&self) -> Option<PathBuf> {
        paths::legacy_profiles_dir()
    }

    /// Existing profiles are kept; clashing names get a ` (legacy)` suffix.
    pub fn import_legacy_data(&self, dir: PathBuf) {
        self.spawn_blocking(move |inner| inner.import_legacy_data(&dir));
    }

    pub fn delete_legacy_folder(&self, dir: PathBuf) {
        self.spawn_blocking(move |_| {
            legacy::delete_legacy_dir(&dir)?;
            Ok("Deleted old folder".to_string())
        });
    }

    /// Stops offering the import on startup.
    pub fn skip_legacy_import(&self) {
        self.spawn_blocking_quietly(Inner::mark_legacy_import_prompted);
    }
}

impl Inner {
    fn import_legacy_data(&self, dir: &Path) -> Result<String> {
        if !legacy::looks_like_legacy_dir(dir) {
            bail!("The selected folder does not look like an old 'Profiles' folder");
        }
        let report = legacy::migrate_legacy_dir(&self.store, dir);
        self.mark_legacy_import_prompted()?;
        Ok(report?.summary())
    }

    fn mark_legacy_import_prompted(&self) -> Result<()> {
        self.store.update_settings(|s| {
            s.legacy_import_prompted = true;
            Ok(())
        })?;
        Ok(())
    }
}
