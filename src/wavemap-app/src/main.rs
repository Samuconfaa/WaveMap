//! WaveMap RF desktop entry point.
#![forbid(unsafe_code)]

mod app;
mod calib;
mod export;
mod i18n;
mod jobs;
mod results;
mod state;
mod ui;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title(i18n::t("app.title"))
            .with_inner_size([1200.0, 800.0])
            .with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        &i18n::t("app.title"),
        options,
        Box::new(|_cc| Ok(Box::new(app::WaveMapApp::default()))),
    )
}
