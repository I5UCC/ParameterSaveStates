use egui::{RichText, Ui};
use psstates_core::model::parameter_names;

use super::AMBER;

/// Editor for a list of parameter names with explicit save.
#[derive(Default)]
pub struct ListEditor {
    items: Vec<String>,
    input: String,
    dirty: bool,
    loaded_key: Option<String>,
}

impl ListEditor {
    /// Syncs with the stored list unless there are unsaved edits for the same key.
    pub fn sync(&mut self, key: &str, source: &[String]) {
        if self.loaded_key.as_deref() == Some(key) && self.dirty {
            return;
        }
        if self.loaded_key.as_deref() != Some(key) {
            self.input.clear();
        }
        self.loaded_key = Some(key.to_string());
        self.items = source.to_vec();
        self.dirty = false;
    }

    pub fn mark_saved(&mut self) {
        self.dirty = false;
    }

    /// Returns the normalised list when the user clicked save.
    pub fn ui(&mut self, ui: &mut Ui, id_salt: &str) -> Option<Vec<String>> {
        let mut remove = None;
        ui.push_id(id_salt, |ui| {
            if self.items.is_empty() {
                ui.label(RichText::new("No parameters configured").weak());
            }
            for (i, item) in self.items.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    // Button first (right aligned), the field takes the rest. Measuring
                    // the button by hand overflowed and made the page grow wider.
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("🗑").on_hover_text("Remove").clicked() {
                            remove = Some(i);
                        }
                        if ui
                            .add(egui::TextEdit::singleline(item).desired_width(f32::INFINITY))
                            .changed()
                        {
                            self.dirty = true;
                        }
                    });
                });
            }
        });
        if let Some(i) = remove {
            self.items.remove(i);
            self.dirty = true;
        }

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(!self.input.trim().is_empty(), egui::Button::new("Add"))
                    .clicked()
                {
                    self.items.extend(
                        self.input
                            .split(['\n', ','])
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                    );
                    self.input.clear();
                    self.dirty = true;
                }
                ui.add(
                    egui::TextEdit::multiline(&mut self.input)
                        .desired_rows(1)
                        .desired_width(f32::INFINITY)
                        .hint_text("Add names (one per line or comma separated)"),
                );
            });
        });

        let mut save = None;
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.dirty, egui::Button::new("💾 Save"))
                .clicked()
            {
                self.items = parameter_names::normalize(&self.items);
                save = Some(self.items.clone());
            }
            if ui
                .add_enabled(self.dirty, egui::Button::new("Revert"))
                .clicked()
            {
                self.loaded_key = None;
                self.dirty = false;
            }
            if self.dirty {
                ui.colored_label(AMBER, "Unsaved changes");
            }
        });
        save
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::card;

    /// Rows must fill the container exactly; overflowing grows the page wider every frame.
    #[test]
    fn list_editor_stays_within_container() {
        let ctx = egui::Context::default();
        let mut editor = ListEditor::default();
        editor.sync("k", &["A".into(), "B".into(), "C".into(), "D".into()]);
        let mut widths = Vec::new();
        for _ in 0..4 {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let avail = ui.available_width();
                        card(ui, "t", |ui| {
                            editor.ui(ui, "x");
                        });
                        widths.push((avail, ui.min_rect().width()));
                    });
                },
            );
        }
        for (avail, used) in widths {
            assert!(used <= avail + 0.5, "content {used} wider than {avail}");
        }
    }
}
