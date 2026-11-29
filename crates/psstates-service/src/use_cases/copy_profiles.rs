use anyhow::{anyhow, bail, Result};

use crate::state::{read, Inner};
use crate::Service;

impl Service {
    pub fn copy_from_previous(&self) {
        self.spawn_blocking(Inner::copy_from_previous);
    }

    pub fn copy_from_avatar(&self, source_avatar: String) {
        self.spawn_blocking(move |inner| inner.copy_from_avatar(&source_avatar));
    }
}

impl Inner {
    fn copy_from_previous(&self) -> Result<String> {
        let current = self.require_current_avatar()?;
        let previous = read(&self.status)
            .previous_avatar
            .clone()
            .ok_or_else(|| anyhow!("There is no previous avatar"))?;
        self.copy_profiles(&previous.id, &current)
    }

    fn copy_from_avatar(&self, source_avatar: &str) -> Result<String> {
        let current = self.require_current_avatar()?;
        self.copy_profiles(source_avatar, &current)
    }

    fn copy_profiles(&self, from: &str, to: &str) -> Result<String> {
        if from == to {
            bail!("Source and target avatar are the same");
        }
        let source = self.store.avatar(from)?;
        if source.profiles.is_empty() {
            bail!("Selected avatar has no saved profiles");
        }
        let copied = self
            .store
            .update_avatar(to, |a| Ok(a.copy_profiles_from(&source)))?;
        Ok(format!(
            "Copied {copied} profile(s) from {}",
            source.display()
        ))
    }
}
