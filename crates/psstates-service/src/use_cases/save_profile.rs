use std::collections::BTreeMap;

use anyhow::{anyhow, bail, Context, Result};
use psstates_core::ParamValue;

use crate::state::Inner;
use crate::Service;

impl Service {
    /// Saves the avatar's current parameter values as a new profile.
    pub fn save_profile(&self, name: Option<String>) {
        self.spawn(|inner| async move { inner.save_profile(name, None).await });
    }

    pub fn override_profile(&self, name: String) {
        self.spawn(|inner| async move { inner.save_profile(None, Some(name)).await });
    }
}

impl Inner {
    async fn save_profile(
        &self,
        name: Option<String>,
        override_name: Option<String>,
    ) -> Result<String> {
        let avatar_id = self.require_current_avatar()?;
        let client = self
            .client()
            .ok_or_else(|| anyhow!("Unable to save profile. Is VRChat connected?"))?;

        self.set_busy(Some("Saving profile..."));
        let params: Result<BTreeMap<String, ParamValue>> = client.avatar_parameters().await;
        self.set_busy(None);
        let params = params.context("Unable to read avatar parameters from VRChat")?;
        if params.is_empty() {
            bail!("VRChat reported no avatar parameters");
        }
        let count = params.len();

        self.with_store(move |store| match override_name {
            Some(target) => {
                store.update_avatar(&avatar_id, |a| a.override_profile(&target, params))?;
                Ok(format!("Overrode profile '{target}' ({count} parameters)"))
            }
            None => {
                let final_name =
                    store.update_avatar(&avatar_id, |a| a.add_profile(name.as_deref(), params))?;
                Ok(format!("Saved profile '{final_name}' ({count} parameters)"))
            }
        })
        .await
    }
}
