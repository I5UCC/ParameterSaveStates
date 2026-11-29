use egui::{RichText, Ui};
use psstates_core::model::fixed_parameter;
use psstates_core::model::FixedParam;
use psstates_core::{AvatarSummary, ParamType, ParamValue, StoreReader};

use super::{hint, AvatarPicker, AMBER, GREEN, RED};

struct FixedRow {
    name: String,
    ty: ParamType,
    value: String,
}

impl FixedRow {
    fn from_param(p: &FixedParam) -> Self {
        Self {
            name: p.name.clone(),
            ty: p.value.param_type(),
            value: p.value.to_text(),
        }
    }

    fn parse(&self) -> Result<FixedParam, String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("Name is required".into());
        }
        ParamValue::parse(self.ty, &self.value)
            .map(|v| FixedParam::new(name, v))
            .map_err(|e| format!("{e} for '{name}'"))
    }
}

/// Editor for fixed parameters, with "fill values from profile".
#[derive(Default)]
pub struct FixedEditor {
    rows: Vec<FixedRow>,
    dirty: bool,
    loaded_key: Option<String>,
    fill_avatar: AvatarPicker,
    fill_profile: Option<String>,
    info: Option<(bool, String)>,
}

impl FixedEditor {
    pub fn sync(&mut self, key: &str, source: &[FixedParam]) {
        if self.loaded_key.as_deref() == Some(key) && self.dirty {
            return;
        }
        if self.loaded_key.as_deref() != Some(key) {
            self.info = None;
        }
        self.loaded_key = Some(key.to_string());
        self.rows = source.iter().map(FixedRow::from_param).collect();
        self.dirty = false;
    }

    pub fn mark_saved(&mut self) {
        self.dirty = false;
    }

    /// Returns the parameters when the user clicked save and all rows are valid.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        id_salt: &str,
        avatars: &[AvatarSummary],
        store: &StoreReader,
    ) -> Option<Vec<FixedParam>> {
        let mut remove = None;
        ui.push_id(id_salt, |ui| {
            if self.rows.is_empty() {
                ui.label(RichText::new("No fixed parameters configured").weak());
            }
            // The name field takes what the type, value and remove columns leave.
            let row_h = ui.spacing().interact_size.y;
            let value_width = 110.0;
            let type_width = 90.0;
            let name_width = (ui.available_width() - value_width - type_width - row_h * 2.0 - 40.0)
                .clamp(200.0, 700.0);
            egui::Grid::new("fixed_rows")
                .num_columns(4)
                .spacing([10.0, 8.0])
                .show(ui, |ui| {
                    for (i, row) in self.rows.iter_mut().enumerate() {
                        if ui
                            .add_sized(
                                [name_width, row_h],
                                egui::TextEdit::singleline(&mut row.name)
                                    .hint_text("Parameter name")
                                    .margin(egui::vec2(6.0, 4.0)),
                            )
                            .changed()
                        {
                            self.dirty = true;
                        }
                        let before = row.ty;
                        egui::ComboBox::from_id_salt(("ty", i))
                            .width(type_width)
                            .selected_text(row.ty.label())
                            .show_ui(ui, |ui| {
                                for ty in ParamType::ALL {
                                    ui.selectable_value(&mut row.ty, ty, ty.label());
                                }
                            });
                        if row.ty != before {
                            self.dirty = true;
                            if ParamValue::parse(row.ty, &row.value).is_err() {
                                row.value = row.ty.default_value().to_text();
                            }
                        }
                        let valid = ParamValue::parse(row.ty, &row.value).is_ok();
                        if row.ty == ParamType::Bool {
                            let mut b = row.value.trim().eq_ignore_ascii_case("true");
                            if ui.checkbox(&mut b, "").changed() {
                                row.value = b.to_string();
                                self.dirty = true;
                            }
                        } else {
                            let mut edit = egui::TextEdit::singleline(&mut row.value)
                                .margin(egui::vec2(6.0, 4.0));
                            if !valid {
                                edit = edit.text_color(RED);
                            }
                            if ui.add_sized([value_width, row_h], edit).changed() {
                                self.dirty = true;
                            }
                        }
                        if ui.small_button("🗑").on_hover_text("Remove").clicked() {
                            remove = Some(i);
                        }
                        ui.end_row();
                    }
                });
        });
        if let Some(i) = remove {
            self.rows.remove(i);
            self.dirty = true;
        }

        ui.add_space(4.0);
        if ui.button("➕ Add parameter").clicked() {
            self.rows.push(FixedRow {
                name: String::new(),
                ty: ParamType::Bool,
                value: "true".into(),
            });
            self.dirty = true;
        }

        ui.add_space(6.0);
        egui::CollapsingHeader::new("Fill values from a saved profile")
            .id_salt(format!("{id_salt}_fill_header"))
            .show(ui, |ui| {
                hint(
                    ui,
                    "Looks up the parameter names above in a saved profile and copies its values.",
                );
                let with_profiles: Vec<AvatarSummary> = avatars
                    .iter()
                    .filter(|a| a.profile_count > 0)
                    .cloned()
                    .collect();
                if self
                    .fill_avatar
                    .ui(ui, &format!("{id_salt}_fill_avatar"), &with_profiles)
                {
                    self.fill_profile = None;
                }
                let profiles = self
                    .fill_avatar
                    .selected
                    .as_ref()
                    .and_then(|id| store.avatar(id).ok())
                    .map(|a| a.profile_names())
                    .unwrap_or_default();
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt(format!("{id_salt}_fill_profile"))
                        .width(240.0)
                        .selected_text(self.fill_profile.as_deref().unwrap_or("Select profile..."))
                        .show_ui(ui, |ui| {
                            for p in &profiles {
                                ui.selectable_value(&mut self.fill_profile, Some(p.clone()), p);
                            }
                        });
                    let can_fill = self.fill_profile.is_some() && !self.rows.is_empty();
                    if ui
                        .add_enabled(can_fill, egui::Button::new("Fill values"))
                        .clicked()
                    {
                        self.fill_from_profile(store);
                    }
                });
            });

        if let Some((ok, text)) = &self.info {
            ui.colored_label(if *ok { GREEN } else { RED }, text);
        }

        let mut save = None;
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.dirty, egui::Button::new("💾 Save"))
                .clicked()
            {
                match self
                    .rows
                    .iter()
                    .map(FixedRow::parse)
                    .collect::<Result<Vec<_>, _>>()
                {
                    Ok(params) => {
                        self.info = None;
                        save = Some(params);
                    }
                    Err(e) => self.info = Some((false, e)),
                }
            }
            if ui
                .add_enabled(self.dirty, egui::Button::new("Revert"))
                .clicked()
            {
                self.loaded_key = None;
                self.dirty = false;
                self.info = None;
            }
            if self.dirty {
                ui.colored_label(AMBER, "Unsaved changes");
            }
        });
        save
    }

    fn fill_from_profile(&mut self, store: &StoreReader) {
        let (Some(avatar_id), Some(profile_name)) =
            (self.fill_avatar.selected.clone(), self.fill_profile.clone())
        else {
            return;
        };
        let avatar = match store.avatar(&avatar_id) {
            Ok(a) => a,
            Err(e) => {
                self.info = Some((false, e.to_string()));
                return;
            }
        };
        let Some(profile) = avatar.find_profile(&profile_name) else {
            self.info = Some((false, format!("Profile '{profile_name}' not found")));
            return;
        };
        let names: Vec<String> = self.rows.iter().map(|r| r.name.clone()).collect();
        let resolved = fixed_parameter::resolve_from_profile(profile, &names);
        let mut filled = 0;
        for row in &mut self.rows {
            if let Some(p) = resolved
                .iter()
                .find(|p| p.name.to_lowercase() == row.name.trim().to_lowercase())
            {
                row.ty = p.value.param_type();
                row.value = p.value.to_text();
                filled += 1;
            }
        }
        if filled > 0 {
            self.dirty = true;
        }
        self.info = Some((
            filled > 0,
            format!(
                "Filled {filled} of {} value(s) from '{profile_name}'",
                self.rows.len()
            ),
        ));
    }
}
