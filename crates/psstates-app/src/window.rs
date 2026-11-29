use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex};

use anyhow::{anyhow, Result};
use psstates_ui::MainUi;

use crate::{AppCommand, APP_TITLE};

/// The open window's egui context, so other threads can wake it up.
pub type ContextSlot = Arc<Mutex<Option<egui::Context>>>;

pub fn request_repaint(slot: &ContextSlot) {
    if let Some(ctx) = slot.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        ctx.request_repaint();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowOutcome {
    Closed,
    Exit,
}

/// Opens the window and blocks until it is closed. Can be called repeatedly
/// (eframe reuses its event loop).
pub fn run(
    ui: &Rc<RefCell<MainUi>>,
    rx: &Rc<mpsc::Receiver<AppCommand>>,
    ctx_slot: &ContextSlot,
    icon: Option<Arc<egui::IconData>>,
) -> Result<WindowOutcome> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(APP_TITLE)
        .with_app_id("parametersavestates")
        .with_inner_size([1100.0, 720.0])
        .with_min_inner_size([640.0, 480.0]);
    if let Some(icon) = icon {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        persist_window: true,
        run_and_return: true,
        ..Default::default()
    };

    let exit = Rc::new(Cell::new(false));
    let app = App {
        ui: ui.clone(),
        rx: rx.clone(),
        exit: exit.clone(),
    };
    let slot = ctx_slot.clone();
    let result = eframe::run_native(
        APP_TITLE,
        options,
        Box::new(move |cc| {
            *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(cc.egui_ctx.clone());
            app.ui.borrow_mut().context_changed();
            Ok(Box::new(app))
        }),
    );
    *ctx_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
    result.map_err(|e| anyhow!("UI error: {e}"))?;
    Ok(if exit.get() {
        WindowOutcome::Exit
    } else {
        WindowOutcome::Closed
    })
}

/// winit destroys its window asynchronously: dropping it only posts a message
/// to the thread's queue. Because the main thread then blocks on the command
/// channel instead of pumping messages, the (already closed) window would stay
/// on screen, frozen. Drain the queue so the window really goes away.
#[cfg(windows)]
pub fn finish_teardown() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
    };
    for _ in 0..30 {
        // SAFETY: plain Win32 message pump on the thread that owns the window.
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[cfg(not(windows))]
pub fn finish_teardown() {}

struct App {
    ui: Rc<RefCell<MainUi>>,
    rx: Rc<mpsc::Receiver<AppCommand>>,
    exit: Rc<Cell<bool>>,
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(cmd) = self.rx.try_recv() {
            match cmd {
                AppCommand::Show => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                AppCommand::Exit => {
                    self.exit.set(true);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                // The window is open, keep running.
                AppCommand::VrQuit => {}
            }
        }
        self.ui.borrow_mut().show(ctx);
    }
}
