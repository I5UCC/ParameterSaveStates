use egui::{Color32, RichText, Ui};

mod avatar_picker;
mod fixed_editor;
mod list_editor;

pub use avatar_picker::AvatarPicker;
pub use fixed_editor::FixedEditor;
pub use list_editor::ListEditor;

pub const GREEN: Color32 = Color32::from_rgb(34, 197, 94);
pub const AMBER: Color32 = Color32::from_rgb(245, 158, 11);
pub const RED: Color32 = Color32::from_rgb(244, 63, 94);

pub fn card<R>(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::group(ui.style())
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).strong().size(16.0));
            ui.add_space(6.0);
            add(ui)
        })
        .inner
}

pub fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).weak().small());
}
