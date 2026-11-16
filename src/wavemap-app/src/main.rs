//! WaveMap RF desktop entry point.
#![forbid(unsafe_code)]

mod app;
mod calib;
mod export;
mod i18n;
mod icon;
mod jobs;
mod results;
mod state;
mod ui;

fn main() -> eframe::Result {
    // Preferences first: the language decides the window title.
    let (prefs, prefs_path, prefs_error) = app::load_prefs();
    if let Some(lang) = prefs.lang.as_deref().and_then(i18n::Lang::from_locale) {
        i18n::set_lang(lang);
    }
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title(i18n::t("app.title"))
        .with_inner_size([1200.0, 800.0])
        .with_min_inner_size([900.0, 600.0]);
    if let Some(icon) = icon::app_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        &i18n::t("app.title"),
        options,
        Box::new(move |cc| {
            Ok(Box::new(app::WaveMapApp::with_prefs(
                &cc.egui_ctx,
                prefs,
                prefs_path,
                prefs_error,
            )))
        }),
    )
}
