use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{mpsc, Arc};
use std::time::Duration;

use anyhow::{Context, Result};
use psstates_service::Service;
use psstates_ui::MainUi;

use crate::vr::VrIntegration;
use crate::window::{self, ContextSlot, WindowOutcome};
use crate::{instance, open_store, show_error, tray, AppCommand, Sender};

const ICON_PNG: &[u8] = include_bytes!("../../../assets/icon.png");

/// Runs the app until the user exits: the window comes and goes, while the
/// tray, the SteamVR overlay and the connection to VRChat keep running.
pub fn run(minimized: bool) -> Result<()> {
    let listener = match instance::acquire() {
        instance::Instance::Primary(listener) => listener,
        instance::Instance::Signalled => {
            tracing::info!("Already running; asked the other instance to show its window");
            return Ok(());
        }
        instance::Instance::Blocked => {
            show_error(&format!(
                "Port {} is in use. Is the old version of Parameter Save States still running?",
                instance::PORT
            ));
            return Ok(());
        }
    };

    let store = open_store()?;
    tracing::info!("Data directory: {}", store.root().display());

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .thread_name("psstates-rt")
        .build()
        .context("Failed to start async runtime")?;
    let service = Service::start(rt.handle().clone(), store)?;

    // Commands from other threads; wakes the window (if open) on every send.
    let ctx_slot: ContextSlot = Arc::default();
    let (tx, rx) = mpsc::channel::<AppCommand>();
    let send: Sender = {
        let slot = ctx_slot.clone();
        Arc::new(move |cmd| {
            let _ = tx.send(cmd);
            window::request_repaint(&slot);
        })
    };
    {
        let slot = ctx_slot.clone();
        service.add_on_change(move || window::request_repaint(&slot));
    }
    instance::serve(listener, send.clone());

    let icon = decode_icon();
    let tray = match icon.clone() {
        Some(icon) => match tray::Tray::spawn(icon, send.clone()) {
            Ok(tray) => Some(tray),
            Err(e) => {
                tracing::warn!("No tray icon: {e:#}");
                None
            }
        },
        None => None,
    };

    let mut ui = MainUi::new(service.clone());
    let vr = VrIntegration::start(&service, &send);
    if let Some(control) = vr.control() {
        ui = ui.with_vr(control);
    }
    // Like the old version: open the window unless we run inside SteamVR.
    let in_vr = !minimized && vr.connected_at_startup();
    let start_hidden = minimized || in_vr;
    // Started for SteamVR: exit together with it (unless the window is open).
    let exit_with_vr = start_hidden;
    tracing::info!(
        "Starting {} (tray: {}, SteamVR: {})",
        if start_hidden {
            "in the background"
        } else {
            "with window"
        },
        tray.is_some(),
        vr.connected()
    );

    let ui = Rc::new(RefCell::new(ui));
    let rx = Rc::new(rx);
    let window_icon = icon.map(|(rgba, width, height)| {
        Arc::new(egui::IconData {
            rgba,
            width,
            height,
        })
    });

    let mut show = !start_hidden;
    loop {
        if show {
            show = false;
            tracing::info!("Opening window");
            let outcome = window::run(&ui, &rx, &ctx_slot, window_icon.clone())?;
            if outcome == WindowOutcome::Exit {
                break;
            }
            if tray.is_none() && !vr.connected() {
                break;
            }
            tracing::info!("Window closed; still running in the background");
            window::finish_teardown();
        }
        match rx.recv() {
            Ok(AppCommand::Show) => show = true,
            Ok(AppCommand::Exit) | Err(_) => break,
            Ok(AppCommand::VrQuit) if exit_with_vr => break,
            Ok(AppCommand::VrQuit) => {}
        }
    }

    tracing::info!("Exiting");
    vr.shutdown();
    drop(tray);
    service.shutdown();
    rt.shutdown_timeout(Duration::from_secs(1));
    Ok(())
}

fn decode_icon() -> Option<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory_with_format(ICON_PNG, image::ImageFormat::Png)
        .ok()?
        .resize(64, 64, image::imageops::FilterType::Triangle)
        .into_rgba8();
    let (w, h) = img.dimensions();
    Some((img.into_raw(), w, h))
}
