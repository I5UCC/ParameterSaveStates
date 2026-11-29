use psstates_core::backup::default_backup_file_name;

use super::*;

impl MainUi {
    pub(super) fn handle(&mut self, action: Action) {
        if !matches!(action, Action::Open(_)) {
            self.dialog = None;
        }
        match action {
            Action::Open(d) => {
                self.dialog = Some(d);
                self.dialog_opened = true;
            }
            Action::CloseDialog => {}
            Action::SaveNew => {
                let name = std::mem::take(&mut self.new_profile_name);
                let name = Some(name.trim().to_string()).filter(|n| !n.is_empty());
                self.service.save_profile(name);
            }
            Action::Apply(name) => self.service.apply_profile(name),
            Action::Override(name) => self.service.override_profile(name),
            Action::Delete(name) => self.service.delete_profile(name),
            Action::Rename(name, new_name) => self.service.rename_profile(name, new_name),
            Action::Move(name, direction) => self.service.move_profile(name, direction),
            Action::CopyPrevious => self.service.copy_from_previous(),
            Action::CopyFromAvatar(id) => self.service.copy_from_avatar(id),
            Action::DeleteAvatar(id) => self.service.delete_avatar_data(id),
            Action::Export => {
                let path = self.file_dialog("Export backup", |d| {
                    d.set_file_name(default_backup_file_name())
                        .add_filter("Zip archive", &["zip"])
                        .save_file()
                });
                if let Some(path) = path {
                    self.service.export_backup(path);
                }
            }
            Action::PickImport => {
                let path = self.file_dialog("Import backup", |d| {
                    d.add_filter("Zip archive", &["zip"]).pick_file()
                });
                if let Some(path) = path {
                    self.dialog = Some(Dialog::Import(path));
                }
            }
            Action::Import(path) => {
                self.reset_editors();
                self.service.import_backup(path);
            }
            Action::PickLegacyDir => {
                let path =
                    self.file_dialog("Select the old 'Profiles' folder", |d| d.pick_folder());
                if let Some(path) = path {
                    self.handle(Action::MigrateLegacy(path));
                }
            }
            Action::MigrateLegacy(path) => {
                self.reset_editors();
                self.service.import_legacy_data(path);
            }
            Action::DeleteLegacy(path) => self.service.delete_legacy_folder(path),
            Action::SkipLegacy => self.service.skip_legacy_import(),
            Action::SetTheme(theme) => self.service.set_theme(theme),
            Action::Reconnect => self.service.reconnect(),
            Action::SaveList { kind, scope, items } => match kind {
                ListKind::Excluded => self.service.save_excluded_parameters(scope, items),
                ListKind::AutoSync => self.service.save_auto_sync_parameters(scope, items),
            },
            Action::SaveFixed { scope, items } => self.service.save_fixed_parameters(scope, items),
        }
    }

    /// rfd needs a tokio runtime context for its portal backend on Linux.
    fn file_dialog<T>(
        &self,
        title: &str,
        show: impl FnOnce(rfd::FileDialog) -> Option<T>,
    ) -> Option<T> {
        let _rt = self.service.runtime().enter();
        show(rfd::FileDialog::new().set_title(title))
    }

    pub(super) fn reset_editors(&mut self) {
        self.filters = ScopedLists::default();
        self.auto_sync = ScopedLists::default();
        self.fixed = ScopedFixed::default();
    }
}
