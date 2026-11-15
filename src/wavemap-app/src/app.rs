//! Application shell: empty menu bar and central area. No domain logic here.

use crate::i18n::t;

/// Top-level eframe application.
#[derive(Default)]
pub struct WaveMapApp;

impl eframe::App for WaveMapApp {
    fn ui(&mut self, ui: &mut eframe::egui::Ui, _frame: &mut eframe::Frame) {
        eframe::egui::Panel::top("menu_bar").show(ui, |ui| {
            eframe::egui::MenuBar::new().ui(ui, |_ui| {});
        });
        eframe::egui::CentralPanel::default().show(ui, |ui| {
            ui.centered_and_justified(|ui| {
                ui.label(t("app.placeholder"));
            });
        });
    }
}
