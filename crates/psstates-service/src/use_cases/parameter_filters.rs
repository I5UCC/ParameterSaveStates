use super::Scope;
use crate::Service;

impl Service {
    /// Parameters that are never applied from a profile.
    pub fn save_excluded_parameters(&self, scope: Scope, names: Vec<String>) {
        self.spawn_blocking(move |inner| {
            match scope {
                Scope::AllAvatars => inner.store.update_settings(|s| {
                    s.excluded_parameters = names;
                    Ok(())
                }),
                Scope::Avatar(id) => inner.store.update_avatar(&id, |a| {
                    a.excluded_parameters = names;
                    Ok(())
                }),
            }?;
            Ok("Saved profile filters".to_string())
        });
    }
}
