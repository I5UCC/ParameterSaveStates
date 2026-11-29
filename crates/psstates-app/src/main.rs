#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod cli;
mod desktop;
mod instance;
mod logging;
mod tray;
mod vr;
mod window;

use std::sync::Arc;

use anyhow::{Context, Result};
use psstates_core::{paths, Store};

pub const APP_TITLE: &str = "Parameter Save States";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppCommand {
    Show,
    Exit,
    /// SteamVR is shutting down.
    VrQuit,
}

type Sender = Arc<dyn Fn(AppCommand) + Send + Sync>;

fn main() {
    logging::init();
    if let Err(e) = cli::run() {
        tracing::error!("{e:#}");
        show_error(&format!("{e:#}"));
        std::process::exit(1);
    }
}

fn show_error(text: &str) {
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title(APP_TITLE)
        .set_description(text)
        .show();
}

fn open_store() -> Result<Store> {
    let dir = paths::default_data_dir().context("Could not determine the data directory")?;
    Store::open(&dir).with_context(|| format!("Could not open data directory {}", dir.display()))
}
