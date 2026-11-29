use psstates_core::model::fixed_parameter::{self, FixedParam};

use super::Scope;
use crate::state::Inner;
use crate::Service;

impl Service {
    /// Parameters sent with a fixed value after applying a profile and after
    /// every avatar change.
    pub fn save_fixed_parameters(&self, scope: Scope, params: Vec<FixedParam>) {
        self.spawn_blocking(move |inner| {
            let params = fixed_parameter::normalize(params)?;
            match scope {
                Scope::AllAvatars => inner.store.update_settings(|s| {
                    s.fixed_parameters = params;
                    Ok(())
                }),
                Scope::Avatar(id) => inner.store.update_avatar(&id, |a| {
                    a.fixed_parameters = params;
                    Ok(())
                }),
            }?;
            Ok("Saved fixed parameters".to_string())
        });
    }
}

impl Inner {
    /// Returns how many were sent.
    pub(crate) fn apply_fixed(&self, avatar_id: &str) -> usize {
        let (Ok(settings), Ok(avatar)) = (self.store.settings(), self.store.avatar(avatar_id))
        else {
            return 0;
        };
        let fixed =
            fixed_parameter::effective(&settings.fixed_parameters, &avatar.fixed_parameters);
        if fixed.is_empty() {
            return 0;
        }
        let sent = self.sender.send_all(&fixed_parameter::messages(&fixed));
        tracing::info!(
            "Fixed parameters for avatar '{avatar_id}': {sent}/{} sent",
            fixed.len()
        );
        sent
    }
}
