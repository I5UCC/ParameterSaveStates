use psstates_core::NameSet;

use super::Scope;
use crate::state::{lock, Inner};
use crate::Service;

impl Service {
    /// Parameters whose values are carried over from the previous avatar.
    pub fn save_auto_sync_parameters(&self, scope: Scope, names: Vec<String>) {
        self.spawn_blocking(move |inner| {
            match scope {
                Scope::AllAvatars => inner.store.update_settings(|s| {
                    s.auto_sync_parameters = names;
                    Ok(())
                }),
                Scope::Avatar(id) => inner.store.update_avatar(&id, |a| {
                    a.auto_sync_parameters = names;
                    Ok(())
                }),
            }?;
            Ok("Saved auto sync parameters".to_string())
        });
    }
}

impl Inner {
    pub(crate) fn apply_auto_sync(&self, avatar_id: &str) {
        let (Ok(settings), Ok(avatar)) = (self.store.settings(), self.store.avatar(avatar_id))
        else {
            return;
        };
        let names = NameSet::new(
            settings
                .auto_sync_parameters
                .iter()
                .chain(&avatar.auto_sync_parameters),
        );
        if names.is_empty() {
            return;
        }
        let msgs = names.matching_values(&lock(&self.cache).previous);
        let sent = self.sender.send_all(&msgs);
        tracing::info!(
            "Auto-sync for avatar '{avatar_id}': {} configured name(s), {} matched, {sent} sent",
            names.len(),
            msgs.len()
        );
    }
}
