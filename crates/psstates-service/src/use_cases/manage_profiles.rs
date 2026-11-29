use anyhow::Result;
use psstates_core::{AvatarData, MoveDirection};

use crate::state::Inner;
use crate::Service;

impl Service {
    pub fn rename_profile(&self, name: String, new_name: String) {
        self.spawn_blocking(move |inner| {
            let new_name = inner.update_current_avatar(|a| a.rename_profile(&name, &new_name))?;
            Ok(format!("Renamed to '{new_name}'"))
        });
    }

    pub fn delete_profile(&self, name: String) {
        self.spawn_blocking(move |inner| {
            let deleted = inner.update_current_avatar(|a| a.delete_profile(&name))?;
            Ok(format!("Deleted profile '{}'", deleted.name))
        });
    }

    pub fn move_profile(&self, name: String, direction: MoveDirection) {
        self.spawn_blocking_quietly(move |inner| {
            inner.update_current_avatar(|a| a.move_profile(&name, direction))
        });
    }
}

impl Inner {
    fn update_current_avatar<R>(
        &self,
        f: impl FnOnce(&mut AvatarData) -> psstates_core::Result<R>,
    ) -> Result<R> {
        let avatar_id = self.require_current_avatar()?;
        Ok(self.store.update_avatar(&avatar_id, f)?)
    }
}
