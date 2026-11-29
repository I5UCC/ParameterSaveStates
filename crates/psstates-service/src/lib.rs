//! The application service ties VRChat to the profile store. It is UI
//! agnostic: the desktop UI and the VR overlay drive the same [`Service`].
//!
//! Everything a user can do lives in `use_cases/`, one file per use case,
//! with its [`Service`] entry point next to its logic. Use cases run in the
//! background and report their outcome as [`Notice`]s. Read state via
//! [`Service::status`] and stored data via [`Service::store`], which is read-only.

mod notices;
mod service;
mod state;
mod use_cases;
mod vrchat_connection;

#[cfg(test)]
mod tests;

pub use notices::{Notice, NoticeCursor, NoticeLevel};
pub use service::Service;
pub use state::{AvatarRef, Status};
pub use use_cases::{migrate_legacy_data, Scope};

pub const VERSION: &str = match option_env!("PSSTATES_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};
