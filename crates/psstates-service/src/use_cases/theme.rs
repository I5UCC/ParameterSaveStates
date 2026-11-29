use psstates_core::Theme;

use crate::Service;

impl Service {
    pub fn set_theme(&self, theme: Theme) {
        self.spawn_blocking_quietly(move |inner| {
            inner.store.update_settings(|s| {
                s.theme = theme;
                Ok(())
            })?;
            Ok(())
        });
    }
}
