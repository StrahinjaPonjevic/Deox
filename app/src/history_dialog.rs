//! The window that shows what was done with the Recycle Bin, as the action log records it.

use crate::ui::{cell, dialog_width, human, items, SIZE_W};
use deox_core::delete::{read_log, ActionLog, Outcome};
use eframe::egui::{self, RichText};
use std::path::{Path, PathBuf};

const TIME_W: f32 = 150.0;
const RESULT_W: f32 = 150.0;

/// What the window shows, read when it opens.
pub(crate) struct HistoryDialog {
    log: ActionLog,
    file: PathBuf,
    /// There is no log until something has been moved.
    written: bool,
}

/// What the user did in the window.
pub(crate) enum HistoryChoice {
    ShowLog(PathBuf),
    EmptyBin,
    Close,
}

impl HistoryDialog {
    pub(crate) fn open(file: &Path) -> anyhow::Result<HistoryDialog> {
        Ok(HistoryDialog { log: read_log(file)?, file: file.into(), written: file.is_file() })
    }

    pub(crate) fn show(&self, ctx: &egui::Context) -> Option<HistoryChoice> {
        let mut choice = None;
        let window = egui::Window::new("History").collapsible(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]);
        window.show(ctx, |ui| {
            ui.set_width(dialog_width(ctx, 820.0));
            ui.label("Items moved to the Recycle Bin or skipped, and each time it was emptied, newest first.");
            ui.label(RichText::new("Previews are not recorded. Moved items stay in the Recycle Bin until it is emptied.").weak());
            ui.add_space(6.0);
            if self.log.entries.is_empty() {
                ui.label("Nothing has been recorded yet.");
            } else {
                self.list(ui);
                ui.label(RichText::new(items(self.log.entries.len())).weak());
            }
            if self.log.unreadable > 0 {
                let lines = if self.log.unreadable == 1 { "1 line".into() } else { format!("{} lines", self.log.unreadable) };
                ui.label(format!("{lines} of the log couldn't be read."));
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(self.written, egui::Button::new("Show log file")).clicked() {
                    choice = Some(HistoryChoice::ShowLog(self.file.clone()));
                }
                if ui.button("Close").clicked() {
                    choice = Some(HistoryChoice::Close);
                }
                // Apart from the other two, so that it is not reached for by mistake.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Empty Recycle Bin…").clicked() {
                        choice = Some(HistoryChoice::EmptyBin);
                    }
                });
            });
        });
        choice
    }

    fn list(&self, ui: &mut egui::Ui) {
        let left = egui::Layout::left_to_right(egui::Align::Center);
        let right = egui::Layout::right_to_left(egui::Align::Center);
        ui.horizontal(|ui| {
            for (title, width, layout) in [("Time (UTC)", TIME_W, left), ("Result", RESULT_W, left), ("Size", SIZE_W, right)] {
                cell(ui, width, layout, |ui| {
                    ui.label(RichText::new(title).strong());
                });
            }
            ui.label(RichText::new("Path").strong());
        });
        let row_height = ui.spacing().interact_size.y;
        // The height of the list leaves room for the text and the buttons in the smallest window.
        let area = egui::ScrollArea::vertical().max_height(240.0).auto_shrink([false, true]);
        area.show_rows(ui, row_height, self.log.entries.len(), |ui, range| {
            for entry in &self.log.entries[range] {
                ui.horizontal(|ui| {
                    cell(ui, TIME_W, left, |ui| {
                        let time = entry.time.trim_end_matches('Z').replace('T', " ");
                        ui.add(egui::Label::new(RichText::new(time).monospace()).truncate());
                    });
                    let (result, meaning) = describe(entry.outcome.as_ref());
                    cell(ui, RESULT_W, left, |ui| {
                        ui.label(result).on_hover_text(meaning);
                    });
                    cell(ui, SIZE_W, right, |ui| {
                        ui.label(RichText::new(human(entry.size)).monospace());
                    });
                    // A truncated label shows the whole path on hover.
                    ui.add(egui::Label::new(entry.path.display().to_string()).truncate());
                });
            }
        });
    }
}

/// A few words for the row and a sentence for its tooltip.
fn describe(outcome: Option<&Outcome>) -> (&'static str, &str) {
    match outcome {
        Some(Outcome::Deleted) => ("Moved", "Moved to the Recycle Bin."),
        Some(Outcome::WouldDelete) => ("Checked", "Only checked. Nothing was moved."),
        Some(Outcome::Protected) => ("Skipped: protected", "A protected location, left alone."),
        Some(Outcome::NotDeletable) => ("Skipped: not removable", "Deox never removes this."),
        Some(Outcome::Missing) => ("Skipped: missing", "It was already gone."),
        Some(Outcome::Changed) => ("Skipped: changed", "It changed after the scan, so it was left alone."),
        Some(Outcome::KeptCopy) => {
            ("Skipped: kept copy", "The copy to keep was gone, changed or also being removed, so this one stayed.")
        }
        Some(Outcome::Failed(why)) => ("Failed", why),
        Some(Outcome::Emptied) => ("Emptied", "Deleted for good."),
        None => ("No result", "It was started, but no result was recorded. Look in the Recycle Bin to see how far it got."),
    }
}
