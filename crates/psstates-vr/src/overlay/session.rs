use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::Result;

use super::frontend::Frontend;
use super::{Notify, HEIGHT, WIDTH};
use crate::ffi::{self, OverlayHandle, Session};
use crate::upload::Uploader;
use crate::{lock, Command, Shared, VrNotification, VrOptions, APP_KEY, OVERLAY_KEY, OVERLAY_NAME};

/// Physical width of the dashboard overlay. 1920 px over 2.6 m is the same
/// pixel density as the previous 1600 px over 2.2 m, so text keeps its
/// physical size and the extra canvas is extra room for content.
const WIDTH_IN_METERS: f32 = 2.6;
const FRAME_INTERVAL: Duration = Duration::from_millis(33);
const IDLE_INTERVAL: Duration = Duration::from_millis(100);

const ICON_PNG: &[u8] = include_bytes!("../../../../assets/icon.png");

pub(super) enum SessionEnd {
    Stopped,
    Quit,
}

/// Runs one SteamVR session: creates the dashboard overlay, then renders it
/// while it is visible until SteamVR quits or the app stops.
pub(super) fn run(
    session: &Session<'_>,
    shared: &Shared,
    frontend: &mut Frontend,
    options: &VrOptions,
    notify: &Notify,
) -> Result<SessionEnd> {
    let (main, thumb) = session.create_dashboard_overlay(OVERLAY_KEY, OVERLAY_NAME)?;
    let _guard = OverlayGuard {
        session,
        handles: [main, thumb],
    };
    warn_on_err(session.set_overlay_width_in_meters(main, WIDTH_IN_METERS));
    warn_on_err(session.set_overlay_input_method(main, ffi::INPUT_METHOD_MOUSE));
    warn_on_err(session.set_overlay_mouse_scale(main, WIDTH as f32, HEIGHT as f32));
    warn_on_err(session.set_overlay_flag(main, ffi::FLAG_SEND_VR_SMOOTH_SCROLL_EVENTS, true));
    // A new overlay starts empty: whatever was uploaded before is gone.
    frontend.forget_upload();
    let mut uploader = Uploader::new(session, WIDTH, HEIGHT);
    set_thumbnail(session, thumb, options);

    let auto_launch = register_app(session, options);
    {
        let mut st = lock(&shared.state);
        st.connected = true;
        st.error = if auto_launch.is_none() {
            Some(format!(
                "{} not registered with SteamVR; automatic start is unavailable",
                crate::MANIFEST_FILE
            ))
        } else {
            None
        };
        st.auto_launch = auto_launch;
        shared.attempted.store(true, Ordering::SeqCst);
    }
    notify(VrNotification::Connected);

    let mut was_visible = false;
    let mut upload_error_logged = false;
    loop {
        if shared.stop.load(Ordering::SeqCst) {
            return Ok(SessionEnd::Stopped);
        }
        while let Some(ev) = session.poll_next_event() {
            if ev.event_type == ffi::EVENT_QUIT {
                session.acknowledge_quit_exiting();
                return Ok(SessionEnd::Quit);
            }
        }
        while let Some(ev) = session.poll_next_overlay_event(main) {
            frontend.handle_event(session, &ev);
        }
        for cmd in std::mem::take(&mut *lock(&shared.commands)) {
            match cmd {
                Command::SetAutoLaunch(enabled) => {
                    warn_on_err(session.set_application_auto_launch(APP_KEY, enabled));
                    lock(&shared.state).auto_launch =
                        Some(session.get_application_auto_launch(APP_KEY));
                    shared.dirty.store(true, Ordering::Relaxed);
                }
            }
        }

        let visible = session.is_overlay_visible(main);
        if visible {
            if !was_visible {
                // Shown again: make sure SteamVR gets a fresh image.
                frontend.forget_upload();
            }
            let dirty = shared.dirty.swap(false, Ordering::Relaxed);
            if !was_visible || dirty || frontend.needs_frame() {
                frontend.frame(session, main);
                // Laser pointers send mouse moves constantly and egui repaints for
                // each, but most frames are pixel-identical. Every upload makes
                // SteamVR rebuild the overlay texture, which shows as flickering,
                // so only upload when the picture actually changed.
                if let Some(pixels) = frontend.changed_pixels() {
                    if let Err(e) = uploader.upload(session, main, pixels, WIDTH, HEIGHT) {
                        if !upload_error_logged {
                            tracing::error!("Overlay upload failed: {e:#}");
                            upload_error_logged = true;
                        }
                    }
                }
            }
        } else if was_visible {
            frontend.hidden(session);
        }
        was_visible = visible;
        std::thread::sleep(if visible {
            FRAME_INTERVAL
        } else {
            IDLE_INTERVAL
        });
    }
}

struct OverlayGuard<'a> {
    session: &'a Session<'a>,
    handles: [OverlayHandle; 2],
}

impl Drop for OverlayGuard<'_> {
    fn drop(&mut self) {
        self.session.hide_keyboard();
        for h in self.handles {
            self.session.destroy_overlay(h);
        }
    }
}

/// Prefers the icon file shipped next to the manifest (SteamVR loads it
/// reliably) and falls back to the embedded copy.
fn set_thumbnail(session: &Session<'_>, thumb: OverlayHandle, options: &VrOptions) {
    let icon_file = options
        .manifest_path
        .as_ref()
        .and_then(|p| p.parent())
        .map(|d| d.join("icon.png"))
        .filter(|p| p.is_file());
    let from_file = icon_file
        .as_ref()
        .map(|p| session.set_overlay_from_file(thumb, p));
    if matches!(from_file, Some(Ok(()))) {
        return;
    }
    if let Some(Err(e)) = from_file {
        tracing::warn!("{e:#}");
    }
    if let Some((mut rgba, w, h)) = thumbnail_rgba() {
        warn_on_err(session.set_overlay_raw(thumb, &mut rgba, w, h));
    }
}

fn thumbnail_rgba() -> Option<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory_with_format(ICON_PNG, image::ImageFormat::Png).ok()?;
    let img = img
        .resize(256, 256, image::imageops::FilterType::Triangle)
        .into_rgba8();
    let (w, h) = img.dimensions();
    Some((img.into_raw(), w, h))
}

/// Returns whether SteamVR starts the app automatically, or `None` if the
/// app is not registered.
fn register_app(session: &Session<'_>, options: &VrOptions) -> Option<bool> {
    if let Some(path) = options.manifest_path.as_ref().filter(|p| p.is_file()) {
        match session.add_application_manifest(path, false) {
            Ok(()) => tracing::info!("Registered SteamVR manifest {}", path.display()),
            Err(e) => tracing::warn!("Could not register {}: {e:#}", path.display()),
        }
    }
    if !session.is_application_installed(APP_KEY) {
        return None;
    }
    if let Err(e) = session.identify_application(std::process::id(), APP_KEY) {
        // Expected when SteamVR launched us itself.
        tracing::debug!("{e:#}");
    }
    Some(session.get_application_auto_launch(APP_KEY))
}

fn warn_on_err(r: Result<()>) {
    if let Err(e) = r {
        tracing::warn!("{e:#}");
    }
}
