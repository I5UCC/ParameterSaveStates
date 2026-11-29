//! The application service ties VRChat (OSC / OSCQuery / mDNS) to the profile
//! store. It is UI agnostic: the desktop UI, the VR overlay and a possible
//! HTTP API all drive the same [`Service`].
//!
//! * Read state via [`Service::status`] (cheap clone).
//! * Fire-and-forget operations (`save_profile`, `apply_profile`, ...) run on
//!   the tokio runtime and report results as [`Notice`]s.
//! * Pure storage operations go directly through [`Service::store`].

mod modules;
mod notices;
mod service;
mod state;
mod vrchat_connection;

#[cfg(test)]
mod tests;

pub use notices::{Notice, NoticeCursor, NoticeLevel};
pub use service::Service;
pub use state::{AvatarRef, Status};

pub const VERSION: &str = match option_env!("PSSTATES_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};
