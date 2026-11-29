mod frontend;
mod keyboard;
mod session;

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use psstates_service::Service;
use psstates_ui::{MainUi, VrControl};

use crate::ffi::{self, OpenVrLib};
use crate::{lock, Shared, VrNotification, VrOptions};
use frontend::Frontend;
use session::SessionEnd;

const WIDTH: u32 = 1920;
const HEIGHT: u32 = 1200;
const PIXELS_PER_POINT: f32 = 2.0;
const RECONNECT_INTERVAL: Duration = Duration::from_secs(5);

type Notify = Box<dyn Fn(VrNotification) + Send + Sync>;

/// Waits for SteamVR, runs a session while it is there, and starts over
/// when it goes away, until the app stops.
pub(crate) fn run(shared: Arc<Shared>, service: Service, options: VrOptions, notify: Notify) {
    let lib = match OpenVrLib::load() {
        Ok(lib) => lib,
        Err(e) => {
            tracing::info!("SteamVR overlay disabled: {e:#}");
            lock(&shared.state).error = Some(format!(
                "SteamVR support unavailable: {} was not found next to the application",
                ffi::LIB_NAME
            ));
            shared.attempted.store(true, Ordering::SeqCst);
            return;
        }
    };
    tracing::info!("Loaded {}", lib.path().display());

    let control: Arc<dyn VrControl> = shared.clone();
    let mut frontend = Frontend::new(MainUi::new(service).overlay_mode().with_vr(control));
    let mut last_error: Option<String> = None;

    while !shared.stop.load(Ordering::SeqCst) {
        match lib.connect() {
            Ok(session) => {
                last_error = None;
                tracing::info!("Connected to SteamVR");
                let end = session::run(&session, &shared, &mut frontend, &options, &notify);
                drop(session);
                {
                    let mut st = lock(&shared.state);
                    st.connected = false;
                    st.auto_launch = None;
                }
                notify(VrNotification::Disconnected);
                match end {
                    Ok(SessionEnd::Stopped) => break,
                    Ok(SessionEnd::Quit) => {
                        tracing::info!("SteamVR is shutting down");
                        notify(VrNotification::Quit);
                    }
                    Err(e) => {
                        tracing::error!("SteamVR overlay error: {e:#}");
                        lock(&shared.state).error = Some(format!("{e:#}"));
                    }
                }
            }
            Err(e) => {
                let msg = format!("{e:#}");
                if last_error.as_deref() != Some(msg.as_str()) {
                    tracing::debug!("SteamVR not available: {msg}");
                    last_error = Some(msg);
                }
            }
        }
        shared.attempted.store(true, Ordering::SeqCst);
        sleep_unless_stopped(&shared, RECONNECT_INTERVAL);
    }
}

fn sleep_unless_stopped(shared: &Shared, total: Duration) {
    let deadline = Instant::now() + total;
    while Instant::now() < deadline && !shared.stop.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(100));
    }
}
