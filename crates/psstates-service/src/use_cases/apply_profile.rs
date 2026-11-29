use anyhow::{anyhow, Result};
use psstates_core::NameSet;

use crate::state::{read, Inner};
use crate::Service;

impl Service {
    /// Also sends the fixed parameters.
    pub fn apply_profile(&self, name: String) {
        self.spawn_blocking(move |inner| inner.apply_profile(&name));
    }
}

impl Inner {
    fn apply_profile(&self, name: &str) -> Result<String> {
        let avatar_id = self.require_current_avatar()?;
        let settings = self.store.settings()?;
        let avatar = self.store.avatar(&avatar_id)?;
        let profile = avatar
            .find_profile(name)
            .ok_or_else(|| anyhow!("Profile '{name}' not found"))?;
        let excluded = NameSet::new(
            settings
                .excluded_parameters
                .iter()
                .chain(&avatar.excluded_parameters),
        );
        let msgs = profile.values_except(&excluded);
        let sent = self.sender.send_all(&msgs);
        let skipped = profile.parameters.len() - msgs.len();
        let fixed = self.apply_fixed(&avatar_id);

        let mut text = format!("Applied '{name}': {sent} parameter(s)");
        if skipped > 0 {
            text.push_str(&format!(", {skipped} excluded"));
        }
        if fixed > 0 {
            text.push_str(&format!(", {fixed} fixed"));
        }
        if !read(&self.status).connected() {
            text.push_str(" (VRChat not connected)");
        }
        Ok(text)
    }
}
