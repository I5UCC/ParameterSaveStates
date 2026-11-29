use crate::Service;

impl Service {
    /// Deletes all profiles and settings stored for the avatar.
    pub fn delete_avatar_data(&self, avatar_id: String) {
        self.spawn_blocking(move |inner| {
            inner.store.delete_avatar(&avatar_id)?;
            Ok("Deleted avatar data".to_string())
        });
    }
}
