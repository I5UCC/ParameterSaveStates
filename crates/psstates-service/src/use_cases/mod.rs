//! One module per thing a user can do. Each holds the [`crate::Service`]
//! entry point next to the logic behind it.

mod apply_profile;
mod auto_sync;
mod backup;
mod copy_profiles;
mod delete_avatar_data;
mod fixed_parameters;
mod follow_avatar;
mod legacy_import;
mod manage_profiles;
mod parameter_filters;
mod save_profile;
mod theme;

pub use legacy_import::migrate_legacy_data;

/// Which avatars a parameter setting applies to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    AllAvatars,
    Avatar(String),
}
