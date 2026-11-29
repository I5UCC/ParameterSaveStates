use egui::{RichText, Ui};
use psstates_core::AvatarSummary;

/// Searchable avatar selection combo box.
#[derive(Default)]
pub struct AvatarPicker {
    pub selected: Option<String>,
    filter: String,
}

impl AvatarPicker {
    /// Returns `true` if the selection changed.
    pub fn ui(&mut self, ui: &mut Ui, id_salt: &str, avatars: &[AvatarSummary]) -> bool {
        let mut changed = false;
        if let Some(sel) = &self.selected {
            if !avatars.iter().any(|a| &a.id == sel) {
                self.selected = None;
                changed = true;
            }
        }
        let selected_text = self
            .selected
            .as_ref()
            .and_then(|id| avatars.iter().find(|a| &a.id == id))
            .map(AvatarSummary::display)
            .unwrap_or_else(|| "Select avatar...".to_string());

        egui::ComboBox::from_id_salt(id_salt)
            .width(ui.available_width().min(460.0))
            .selected_text(selected_text)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.filter)
                        .hint_text("Search name or id...")
                        .desired_width(f32::INFINITY),
                );
                let needle = self.filter.trim().to_lowercase();
                egui::ScrollArea::vertical()
                    .max_height(260.0)
                    .show(ui, |ui| {
                        let mut any = false;
                        for a in avatars {
                            let label = a.display();
                            if !needle.is_empty() && !label.to_lowercase().contains(&needle) {
                                continue;
                            }
                            any = true;
                            let text = format!("{label}  [{}]", a.profile_count);
                            let is_sel = self.selected.as_deref() == Some(a.id.as_str());
                            if ui.selectable_label(is_sel, text).clicked() {
                                self.selected = Some(a.id.clone());
                                changed = true;
                                ui.memory_mut(|m| m.close_popup());
                            }
                        }
                        if !any {
                            ui.label(RichText::new("No avatars").weak());
                        }
                    });
            });
        changed
    }
}
