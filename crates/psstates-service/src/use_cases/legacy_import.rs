use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use psstates_core::legacy::{self, MigrationReport};
use psstates_core::{paths, Store};

use crate::Service;

impl Service {
    /// The old Unity version's `Profiles` folder, if it still exists.
    pub fn legacy_folder(&self) -> Option<PathBuf> {
        paths::legacy_profiles_dir()
    }

    /// Existing profiles are kept; clashing names get a ` (legacy)` suffix.
    pub fn import_legacy_data(&self, dir: PathBuf) {
        self.spawn_blocking(move |inner| Ok(migrate_legacy_data(&inner.store, &dir)?.summary()));
    }

    pub fn delete_legacy_folder(&self, dir: PathBuf) {
        self.spawn_blocking(move |_| {
            legacy::delete_legacy_dir(&dir)?;
            Ok("Deleted old folder".to_string())
        });
    }

    /// Stops offering the import on startup.
    pub fn skip_legacy_import(&self) {
        self.spawn_blocking_quietly(|inner| mark_legacy_import_prompted(&inner.store));
    }
}

/// The import behind [`Service::import_legacy_data`], callable without a
/// running service (the `migrate` command uses it).
pub fn migrate_legacy_data(store: &Store, dir: &Path) -> Result<MigrationReport> {
    if !legacy::looks_like_legacy_dir(dir) {
        bail!("The selected folder does not look like an old 'Profiles' folder");
    }
    let report = legacy::migrate_legacy_dir(store, dir);
    mark_legacy_import_prompted(store)?;
    Ok(report?)
}

fn mark_legacy_import_prompted(store: &Store) -> Result<()> {
    store.update_settings(|s| {
        s.legacy_import_prompted = true;
        Ok(())
    })?;
    Ok(())
}
