use egui::{Event, Key, Modifiers};

use super::frontend::Frontend;
use crate::ffi::{OverlayHandle, Session};

/// egui cannot be asked for a field's text directly, so the focused field is
/// select-all + copied and the copied text is read from the frame output.
pub(super) enum Probe {
    Idle,
    /// Select-all + copy events are queued for the next frame.
    Requested,
    Ready(String),
}

/// Events that replace the focused text field's content with `text`.
pub(super) fn replace_focused_text(events: &mut Vec<Event>, text: &str) {
    select_all(events);
    events.push(Event::Text(text.to_string()));
}

/// Events that make egui copy the focused text field's content.
pub(super) fn copy_focused_text(events: &mut Vec<Event>) {
    select_all(events);
    events.push(Event::Copy);
}

pub(super) fn copied_text(output: &egui::FullOutput) -> String {
    output
        .platform_output
        .commands
        .iter()
        .find_map(|c| match c {
            egui::OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

fn select_all(events: &mut Vec<Event>) {
    for pressed in [true, false] {
        events.push(Event::Key {
            key: Key::A,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        });
    }
}

impl Frontend {
    pub(super) fn on_keyboard_done(&mut self, session: &Session<'_>) {
        self.keyboard_open = false;
        self.pending_text = Some(session.get_keyboard_text());
    }

    pub(super) fn on_keyboard_closed(&mut self) {
        self.keyboard_open = false;
        if self.pending_text.is_none() {
            self.release_focus();
        }
    }

    pub(super) fn hide_keyboard(&mut self, session: &Session<'_>) {
        if self.keyboard_open {
            session.hide_keyboard();
            self.keyboard_open = false;
        }
    }

    pub(super) fn release_focus(&mut self) {
        if let Some(id) = self.keyboard_target.take() {
            self.ctx.memory_mut(|m| m.surrender_focus(id));
            self.request_repaint();
        }
    }

    /// The SteamVR keyboard follows egui's text focus.
    pub(super) fn sync_keyboard(&mut self, session: &Session<'_>, overlay: OverlayHandle) {
        let wants_keyboard = self.ctx.wants_keyboard_input();
        let focused = self.ctx.memory(|m| m.focused());
        if wants_keyboard && !self.keyboard_open && focused.is_some() {
            let existing = match std::mem::replace(&mut self.probe, Probe::Idle) {
                Probe::Ready(text) => text,
                _ => {
                    self.probe = Probe::Requested;
                    self.request_repaint();
                    return;
                }
            };
            match session.show_keyboard_for_overlay(overlay, "Enter text", &existing, 256) {
                Ok(()) => {
                    self.keyboard_open = true;
                    self.keyboard_target = focused;
                }
                Err(e) => {
                    tracing::warn!("{e:#}");
                    // Avoid retrying every frame.
                    self.keyboard_target = focused;
                    self.release_focus();
                }
            }
        } else if !wants_keyboard {
            self.probe = Probe::Idle;
            if self.keyboard_open {
                session.hide_keyboard();
                self.keyboard_open = false;
                self.keyboard_target = None;
            }
        }
    }
}
