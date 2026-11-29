//! The window that lists the cleanup rules, each of which can be switched off.

use crate::ui::{category_name, dialog_width};
use deox_core::report::Category;
use deox_core::rules::Rules;
use deox_core::switches::SwitchedOff;
use eframe::egui::{self, RichText};
use std::path::Path;

struct Entry {
    name: String,
    category: Category,
    reason: String,
}

/// What the window shows, read when it opens.
pub(crate) struct RulesDialog {
    entries: Vec<Entry>,
    /// Files with the user's own rules that were left out, each with the reason.
    skipped: Vec<String>,
    pub(crate) off: SwitchedOff,
}

/// What the user did in the window.
pub(crate) enum Choice {
    /// Switch the rule of this name off (`true`) or back on.
    Switch(String, bool),
    Close,
}

impl RulesDialog {
    pub(crate) fn open(own_folder: Option<&Path>, list: &Path) -> anyhow::Result<RulesDialog> {
        let off = SwitchedOff::load(list)?;
        let builtin = Rules::builtin()?;
        let (own, skipped) = own_folder.map(Rules::from_user_folder).map_or((None, Vec::new()), |(r, s)| (Some(r), s));
        let entries = builtin
            .list()
            .chain(own.iter().flat_map(Rules::list))
            .map(|(name, category, reason)| Entry { name: name.into(), category, reason: reason.into() })
            .collect();
        Ok(RulesDialog { entries, skipped, off })
    }

    pub(crate) fn show(&self, ctx: &egui::Context) -> Option<Choice> {
        let mut choice = None;
        let window = egui::Window::new("Cleanup rules").collapsible(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]);
        window.show(ctx, |ui| {
            ui.set_width(dialog_width(ctx, 640.0));
            ui.label("A rule that is switched off suggests nothing. Scan again after switching one back on.");
            let others = "Duplicates, orphaned app data and installed programs are not found by rules.";
            ui.label(RichText::new(others).weak());
            ui.add_space(6.0);
            // The height of the list leaves room for the text and the button in the smallest window.
            egui::ScrollArea::vertical().max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
                for entry in &self.entries {
                    ui.horizontal(|ui| {
                        let mut on = !self.off.contains(&entry.name);
                        if ui.checkbox(&mut on, &entry.name).on_hover_text(&entry.reason).changed() {
                            choice = Some(Choice::Switch(entry.name.clone(), !on));
                        }
                        ui.label(RichText::new(category_name(entry.category)).weak());
                    });
                }
                for problem in &self.skipped {
                    ui.add_space(6.0);
                    ui.label(format!("Skipped: {problem}"));
                }
            });
            ui.add_space(6.0);
            if ui.button("Close").clicked() {
                choice = Some(Choice::Close);
            }
        });
        choice
    }
}
