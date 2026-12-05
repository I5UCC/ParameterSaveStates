use std::time::{Duration, Instant};

use egui::{Event, Modifiers, MouseWheelUnit, PointerButton, Pos2, Rect, ViewportId};
use psstates_ui::MainUi;

use super::keyboard::{self, Probe};
use super::{HEIGHT, PIXELS_PER_POINT, WIDTH};
use crate::ffi::{self, OverlayHandle, Session};
use crate::raster::SoftwareRenderer;

/// How far (in points) the laser may wander while the trigger is held before
/// the press turns into a drag. egui's own limit (6 points) is meant for a
/// mouse; a laser pointer shakes more than that when the trigger is pulled.
const CLICK_DEAD_ZONE: f32 = 20.0;

/// A held trigger.
struct Press {
    origin: Pos2,
    /// Left the dead zone: forward the pointer as it really moves.
    dragging: bool,
}

/// The UI as SteamVR sees it: overlay events in, rendered pixels out.
pub(super) struct Frontend {
    ui: MainUi,
    pub(super) ctx: egui::Context,
    renderer: SoftwareRenderer,
    start: Instant,
    events: Vec<Event>,
    pointer: Pos2,
    press: Option<Press>,
    next_repaint: Option<Instant>,
    pub(super) keyboard_open: bool,
    pub(super) keyboard_target: Option<egui::Id>,
    pub(super) pending_text: Option<String>,
    /// Reading the focused field's text so the keyboard can start with it.
    pub(super) probe: Probe,
    /// The image SteamVR currently shows (empty = unknown, upload next frame).
    last_upload: Vec<u8>,
    /// Fixed clock for tests; `None` uses real time.
    time_override: Option<f64>,
}

impl Frontend {
    pub(super) fn new(ui: MainUi) -> Self {
        Self {
            ui,
            ctx: egui::Context::default(),
            renderer: SoftwareRenderer::new(WIDTH as usize, HEIGHT as usize),
            start: Instant::now(),
            events: Vec::new(),
            pointer: Pos2::ZERO,
            press: None,
            next_repaint: None,
            keyboard_open: false,
            keyboard_target: None,
            pending_text: None,
            probe: Probe::Idle,
            last_upload: Vec::new(),
            time_override: None,
        }
    }

    /// The next frame must be uploaded even if it equals the previous one.
    pub(super) fn forget_upload(&mut self) {
        self.last_upload.clear();
    }

    /// The rendered image, if it differs from what SteamVR currently shows.
    pub(super) fn changed_pixels(&mut self) -> Option<&mut [u8]> {
        let pixels = self.renderer.pixels_mut();
        if self.last_upload == *pixels {
            return None;
        }
        self.last_upload.clear();
        self.last_upload.extend_from_slice(pixels);
        Some(pixels)
    }

    pub(super) fn needs_frame(&self) -> bool {
        !self.events.is_empty()
            || self.pending_text.is_some()
            || self.next_repaint.is_some_and(|t| Instant::now() >= t)
    }

    pub(super) fn request_repaint(&mut self) {
        self.next_repaint = Some(Instant::now());
    }

    /// Overlay mouse coordinates (pixels, origin bottom-left) to egui points.
    fn to_points(x: f32, y: f32) -> Pos2 {
        Pos2::new(x / PIXELS_PER_POINT, (HEIGHT as f32 - y) / PIXELS_PER_POINT)
    }

    pub(super) fn handle_event(&mut self, session: &Session<'_>, ev: &ffi::VrEvent) {
        match ev.event_type {
            ffi::EVENT_MOUSE_MOVE => {
                let (x, y, _) = ev.mouse();
                self.pointer_moved(Self::to_points(x, y));
            }
            ffi::EVENT_MOUSE_BUTTON_DOWN | ffi::EVENT_MOUSE_BUTTON_UP => {
                let (x, y, button) = ev.mouse();
                let button = match button {
                    ffi::MOUSE_RIGHT => PointerButton::Secondary,
                    ffi::MOUSE_MIDDLE => PointerButton::Middle,
                    ffi::MOUSE_LEFT => PointerButton::Primary,
                    _ => PointerButton::Primary,
                };
                let pressed = ev.event_type == ffi::EVENT_MOUSE_BUTTON_DOWN;
                self.pointer_button(Self::to_points(x, y), button, pressed);
            }
            ffi::EVENT_SCROLL_SMOOTH => {
                let (dx, dy) = ev.scroll();
                self.events.push(Event::MouseWheel {
                    unit: MouseWheelUnit::Line,
                    delta: egui::vec2(dx, dy),
                    modifiers: Modifiers::default(),
                });
            }
            ffi::EVENT_FOCUS_LEAVE => {
                self.press = None;
                self.events.push(Event::PointerGone);
            }
            ffi::EVENT_OVERLAY_SHOWN => self.request_repaint(),
            ffi::EVENT_KEYBOARD_DONE => self.on_keyboard_done(session),
            ffi::EVENT_KEYBOARD_CLOSED => self.on_keyboard_closed(),
            _ => {}
        }
    }

    /// A laser pointer shakes while the trigger is pulled. Until the pointer
    /// leaves [`CLICK_DEAD_ZONE`] around the press, it stays pinned to the
    /// press position, so egui sees a clean click instead of a short drag
    /// (which cancels the click and scrolls the list under the button).
    fn pointer_moved(&mut self, pos: Pos2) {
        if let Some(press) = &mut self.press {
            if !press.dragging {
                if pos.distance(press.origin) <= CLICK_DEAD_ZONE {
                    return;
                }
                press.dragging = true;
            }
        }
        self.pointer = pos;
        self.events.push(Event::PointerMoved(pos));
    }

    fn pointer_button(&mut self, pos: Pos2, button: PointerButton, pressed: bool) {
        let pos = if pressed {
            self.press = Some(Press {
                origin: pos,
                dragging: false,
            });
            pos
        } else {
            match self.press.take() {
                Some(press) if !press.dragging => press.origin,
                _ => pos,
            }
        };
        self.pointer = pos;
        self.events.push(Event::PointerMoved(pos));
        self.events.push(Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Modifiers::default(),
        });
    }

    pub(super) fn hidden(&mut self, session: &Session<'_>) {
        self.hide_keyboard(session);
        self.release_focus();
        self.press = None;
        self.events.push(Event::PointerGone);
    }

    pub(super) fn frame(&mut self, session: &Session<'_>, overlay: OverlayHandle) {
        if self.render() {
            // Keyboard text was typed into the focused field.
            self.release_focus();
            return;
        }
        self.sync_keyboard(session, overlay);
    }

    /// Runs egui and rasterises into the CPU buffer. Returns whether text from
    /// the SteamVR keyboard was injected.
    fn render(&mut self) -> bool {
        let mut events = std::mem::take(&mut self.events);
        let injected = self.pending_text.take();
        if let Some(text) = &injected {
            keyboard::replace_focused_text(&mut events, text);
        }
        let probing = matches!(self.probe, Probe::Requested);
        if probing {
            keyboard::copy_focused_text(&mut events);
        }

        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                egui::vec2(
                    WIDTH as f32 / PIXELS_PER_POINT,
                    HEIGHT as f32 / PIXELS_PER_POINT,
                ),
            )),
            time: Some(
                self.time_override
                    .unwrap_or_else(|| self.start.elapsed().as_secs_f64()),
            ),
            focused: true,
            max_texture_side: Some(4096),
            events,
            ..Default::default()
        };
        input
            .viewports
            .entry(ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(PIXELS_PER_POINT);

        let ui = &mut self.ui;
        let output = self.ctx.run(input, |ctx| ui.show(ctx));
        if probing {
            self.probe = Probe::Ready(keyboard::copied_text(&output));
        }
        self.renderer.update_textures(&output.textures_delta);
        let primitives = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        self.renderer.render(&primitives, output.pixels_per_point);

        self.next_repaint = output
            .viewport_output
            .get(&ViewportId::ROOT)
            .map(|v| v.repaint_delay)
            .filter(|d| *d < Duration::from_secs(60))
            .map(|d| Instant::now() + d);

        injected.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use psstates_core::Store;
    use psstates_service::Service;

    struct Fixture {
        _rt: tokio::runtime::Runtime,
        _dir: tempfile::TempDir,
        frontend: Frontend,
        clock: f64,
    }

    impl Fixture {
        fn new() -> Self {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .build()
                .unwrap();
            let dir = tempfile::tempdir().unwrap();
            let store = Store::open(dir.path()).unwrap();
            let service = Service::start_with(rt.handle().clone(), store.clone(), false).unwrap();
            store
                .update_avatar("avtr_demo", |a| {
                    for name in ["Casual", "Winter outfit", "Dance floor", "Gym"] {
                        a.add_profile(Some(name), Default::default())?;
                    }
                    Ok(())
                })
                .unwrap();
            service.preview("VRChat-Client-TEST", "avtr_demo", "Demo Avatar");
            Self {
                _rt: rt,
                _dir: dir,
                frontend: Frontend::new(MainUi::new(service).overlay_mode()),
                clock: 0.0,
            }
        }

        /// Renders one frame, advancing the clock like a 30 fps overlay would.
        fn frame(&mut self) -> Vec<u8> {
            self.clock += 0.033;
            self.frontend.time_override = Some(self.clock);
            self.frontend.render();
            self.frontend.renderer.pixels_mut().to_vec()
        }

        fn move_pointer(&mut self, x: f32, y: f32) {
            self.frontend
                .events
                .push(Event::PointerMoved(Pos2::new(x, y)));
        }
    }

    /// Hovering anything must settle in a single frame (no animation), because
    /// each changed frame is a texture upload that SteamVR shows as flicker.
    #[test]
    fn pointer_hover_settles_immediately() {
        let mut f = Fixture::new();
        for _ in 0..8 {
            f.frame();
        }
        let width = WIDTH as f32 / PIXELS_PER_POINT;
        let height = HEIGHT as f32 / PIXELS_PER_POINT;
        let mut positions = 0;
        let mut y = 12.0;
        while y < height {
            let mut x = 12.0;
            while x < width {
                f.move_pointer(x, y);
                let after_move = f.frame();
                let next = f.frame();
                assert!(
                    after_move == next,
                    "frame still changing after moving the pointer to ({x}, {y})"
                );
                positions += 1;
                x += 97.0;
            }
            y += 53.0;
        }
        assert!(positions > 80);
    }

    /// A resting laser pointer must never make a tooltip appear: it is never
    /// perfectly still, so tooltips would pop in and out (each a changed frame).
    #[test]
    fn tooltips_never_appear() {
        let mut f = Fixture::new();
        for _ in 0..8 {
            f.frame();
        }
        let mut checked = 0;
        // Sweep the area where the status bar, buttons and profile names are.
        let mut y = 40.0;
        while y < 360.0 {
            for x in [60.0, 480.0, 800.0] {
                f.move_pointer(x, y);
                f.frame();
                let settled = f.frame();
                // Longer than egui's default 0.5 s tooltip delay.
                for _ in 0..20 {
                    assert!(
                        f.frame() == settled,
                        "something appeared while the pointer rested at ({x}, {y})"
                    );
                }
                checked += 1;
            }
            y += 60.0;
        }
        assert!(checked >= 15);
    }

    fn pointer_positions(events: &[Event]) -> Vec<Pos2> {
        events
            .iter()
            .filter_map(|e| match e {
                Event::PointerMoved(p) => Some(*p),
                Event::PointerButton { pos, .. } => Some(*pos),
                _ => None,
            })
            .collect()
    }

    /// Laser shake while the trigger is held must not turn a click into a drag.
    #[test]
    fn trigger_shake_stays_a_click() {
        let mut f = Fixture::new();
        let origin = Pos2::new(300.0, 200.0);
        let fe = &mut f.frontend;
        fe.pointer_button(origin, PointerButton::Primary, true);
        for (dx, dy) in [(4.0, -3.0), (-9.0, 7.0), (12.0, 10.0), (-15.0, -5.0)] {
            fe.pointer_moved(origin + egui::vec2(dx, dy));
        }
        fe.pointer_button(
            origin + egui::vec2(11.0, 8.0),
            PointerButton::Primary,
            false,
        );
        let positions = pointer_positions(&fe.events);
        assert!(!positions.is_empty());
        assert!(
            positions.iter().all(|p| *p == origin),
            "pointer left the press position: {positions:?}"
        );
    }

    /// Moving past the dead zone is a real drag (scrollbars, drag-to-scroll).
    #[test]
    fn large_moves_while_held_are_drags() {
        let mut f = Fixture::new();
        let origin = Pos2::new(300.0, 200.0);
        let far = origin + egui::vec2(0.0, CLICK_DEAD_ZONE + 5.0);
        let fe = &mut f.frontend;
        fe.pointer_button(origin, PointerButton::Primary, true);
        fe.pointer_moved(far);
        // Once dragging, even small moves are forwarded.
        fe.pointer_moved(far + egui::vec2(1.0, 0.0));
        fe.pointer_button(far + egui::vec2(2.0, 0.0), PointerButton::Primary, false);
        let positions = pointer_positions(&fe.events);
        assert_eq!(positions.last(), Some(&(far + egui::vec2(2.0, 0.0))));
        assert!(positions.contains(&(far + egui::vec2(1.0, 0.0))));

        // Without the trigger held, every move is forwarded.
        fe.events.clear();
        fe.pointer_moved(far + egui::vec2(3.0, 0.0));
        assert_eq!(pointer_positions(&fe.events), [far + egui::vec2(3.0, 0.0)]);
    }

    /// A pointer that jitters without crossing anything must not cause uploads.
    #[test]
    fn identical_frames_are_not_uploaded() {
        let mut f = Fixture::new();
        for _ in 0..8 {
            f.frame();
        }
        // Park the pointer on empty background in the bottom right corner.
        f.move_pointer(940.0, 590.0);
        f.frame();
        f.frame();
        assert!(f.frontend.changed_pixels().is_some(), "first upload");
        let mut uploads = 0;
        for i in 0..60 {
            f.move_pointer(940.0 + (i % 3) as f32, 590.0);
            f.frame();
            if f.frontend.changed_pixels().is_some() {
                uploads += 1;
            }
        }
        assert_eq!(uploads, 0, "pointer jitter caused re-uploads");

        // A new overlay (or re-shown dashboard) needs the image again.
        f.frontend.forget_upload();
        f.frame();
        assert!(f.frontend.changed_pixels().is_some());
    }
}
