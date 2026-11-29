use std::sync::Arc;
use std::time::Duration;

use psstates_core::model::parameter_names::AVATAR_PARAMETERS_PREFIX;
use psstates_vrchat::osc::IncomingMessage;

use crate::state::{lock, AvatarRef, Inner};

const AVATAR_CHANGE: &str = "/avatar/change";

impl Inner {
    pub(crate) fn handle_osc(self: &Arc<Self>, msg: IncomingMessage) {
        if msg.addr == AVATAR_CHANGE {
            if let Some(id) = msg.first_string().filter(|s| !s.is_empty()) {
                self.on_avatar_change(id.to_string(), false);
            }
        } else if msg.addr.starts_with(AVATAR_PARAMETERS_PREFIX) {
            if let Some(v) = msg.param_value() {
                lock(&self.cache).current.insert(msg.addr, v);
            }
        }
    }

    /// With `force`, fixed parameters are re-applied even if the avatar did not
    /// change (e.g. after reconnecting).
    pub(crate) fn on_avatar_change(self: &Arc<Self>, id: String, force: bool) {
        let changed = self.update_status(|st| {
            if st.current_avatar.as_ref().is_some_and(|a| a.id == id) {
                return false;
            }
            let name = self.store.avatar(&id).ok().and_then(|a| a.name);
            st.previous_avatar = st.current_avatar.replace(AvatarRef {
                id: id.clone(),
                name,
            });
            true
        });
        if !changed && !force {
            return;
        }
        tracing::info!("Avatar changed to {id}");

        if changed {
            let mut cache = lock(&self.cache);
            // Keep the older snapshot if nothing was received for the avatar
            // in between (rapid switching).
            if !cache.current.is_empty() {
                cache.previous = std::mem::take(&mut cache.current);
            }
        }
        if changed {
            self.apply_auto_sync(&id);
        }
        self.apply_fixed(&id);

        let me = self.clone();
        self.rt
            .spawn(async move { me.resolve_avatar_name(id).await });
    }

    async fn resolve_avatar_name(self: Arc<Self>, id: String) {
        // Give VRChat a moment to update its OSCQuery tree.
        tokio::time::sleep(Duration::from_millis(300)).await;
        let Some(client) = self.client() else { return };
        // Only accepts the name while `id` is still the loaded avatar, so a
        // quick second switch can't store another avatar's name under `id`.
        let name = match client.avatar_name_for(&id).await {
            Ok(Some(name)) => name,
            Ok(None) => return,
            Err(e) => {
                tracing::debug!("Could not read avatar name: {e:#}");
                return;
            }
        };
        let (stored_id, stored_name) = (id.clone(), name.clone());
        let stored = self
            .with_store(move |store| store.set_avatar_name(&stored_id, &stored_name))
            .await;
        if let Err(e) = stored {
            tracing::warn!("Failed to store avatar name: {e}");
        }
        self.update_status(|st| match st.current_avatar.as_mut() {
            Some(a) if a.id == id => {
                a.name = Some(name);
                true
            }
            _ => false,
        });
    }
}
