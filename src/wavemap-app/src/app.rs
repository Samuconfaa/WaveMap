//! Application shell: menus, toolbar, panels, shortcuts, file actions and the unsaved-changes
//! confirmation. No domain logic here: everything goes through `AppState` and `wavemap-core`.

use std::path::{Path, PathBuf};

use eframe::egui::{
    self, Align2, Context, Key, KeyboardShortcut, Modifiers, RichText, ViewportCommand,
};
use wavemap_core::measurements::{MAX_BYTES, MeasurementError};
use wavemap_core::preferences::default_prefs_path;
use wavemap_core::router_db::default_user_db_path;
use wavemap_core::{
    Band, PersistError, Preferences, RouterCatalog, Theme, load_project, save_project,
};

use crate::calib::CalibRunner;
use crate::export::{self, PendingShot, ShotPoll};
use crate::i18n::t;
use crate::jobs::{CellInfo, SimRunner, fill};
use crate::results::{ResultView, ScaleMode, format_value};
use crate::state::{AppState, Selection, UserError};
use crate::ui::canvas::{self, Editor};
use crate::ui::colormap::router_color;
use crate::ui::legend::{Legend, LegendBody};
use crate::ui::panels::calibration::{self, CalibAction};
use crate::ui::panels::results::{self, ResultsAction};
use crate::ui::panels::routers::{self, RoutersUi};
use crate::ui::panels::settings::{self, SettingsAction};
use crate::ui::panels::{plan, validation};
use crate::ui::tools::Tool;

/// An action that would discard the current project and therefore needs the confirmation
/// dialog when there are unsaved changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pending {
    New,
    Open,
    Quit,
}

/// Top-level eframe application.
pub struct WaveMapApp {
    state: AppState,
    editor: Editor,
    pending: Option<Pending>,
    allow_close: bool,
    last_title: String,
    show_validation: bool,
    routers_ui: RoutersUi,
    sim: SimRunner,
    calib: CalibRunner,
    band: Band,
    view: ResultView,
    /// Fixed or fitted power colours (view state, not saved in the project).
    scale_mode: ScaleMode,
    shot: Option<PendingShot>,
    /// Last export outcome, shown in the status bar.
    notice: Option<String>,
    /// Values of the result under the pointer (computed while preparing the frame).
    probe: Option<CellInfo>,
    /// Saved preferences (language, theme, advanced mode).
    prefs: Preferences,
    /// Where the preferences are saved; `None` when no configuration folder exists.
    prefs_path: Option<PathBuf>,
}

/// Loads the preferences. A missing file gives the defaults; a damaged one gives the defaults
/// and a message for the status bar (never blocking: the app must start).
pub fn load_prefs() -> (Preferences, Option<PathBuf>, Option<String>) {
    let path = default_prefs_path();
    match path.as_deref().map(Preferences::load) {
        Some(Ok(p)) => (p, path, None),
        Some(Err(e)) => (Preferences::default(), path, Some(e.to_string())),
        None => (Preferences::default(), None, None),
    }
}

/// egui theme of a preference.
fn theme_preference(theme: Theme) -> egui::ThemePreference {
    match theme {
        Theme::System => egui::ThemePreference::System,
        Theme::Light => egui::ThemePreference::Light,
        Theme::Dark => egui::ThemePreference::Dark,
    }
}

/// i18n key of a theme name.
fn theme_key(theme: Theme) -> &'static str {
    match theme {
        Theme::System => "view.theme.system",
        Theme::Light => "view.theme.light",
        Theme::Dark => "view.theme.dark",
    }
}

impl Default for WaveMapApp {
    fn default() -> Self {
        let mut state =
            AppState::new_empty(&t("project.default_name"), &t("floors.default_ground"));
        let (catalog, warnings) = RouterCatalog::load(default_user_db_path());
        state.catalog = catalog;
        if !warnings.is_empty() {
            // Never silent: skipped entries are listed in the error dialog.
            state.error = Some(UserError {
                key: "error.router_db_warning",
                detail: warnings
                    .iter()
                    .map(|w| w.reason.clone())
                    .collect::<Vec<_>>()
                    .join("\n"),
            });
        }
        Self {
            state,
            editor: Editor::default(),
            pending: None,
            allow_close: false,
            last_title: String::new(),
            show_validation: true,
            routers_ui: RoutersUi::default(),
            sim: SimRunner::default(),
            calib: CalibRunner::default(),
            band: Band::Ghz2_4,
            view: ResultView::default(),
            scale_mode: ScaleMode::default(),
            shot: None,
            notice: None,
            probe: None,
            prefs: Preferences::default(),
            prefs_path: None,
        }
    }
}

const JSON_EXT: &str = "json";
const PNG_EXT: &str = "png";
/// Largest share of the window width a side panel may take.
const SIDE_PANEL_MAX_FRACTION: f32 = 0.35;
/// Smallest upper bound of a side panel width (points), for very narrow windows.
const SIDE_PANEL_MIN_MAX: f32 = 220.0;

/// Asks where to save an export with extension `ext`, suggesting `name`.
fn save_dialog(name: &str, ext: &str) -> Option<PathBuf> {
    let mut path = rfd::FileDialog::new()
        .add_filter(ext.to_uppercase(), &[ext])
        .set_file_name(format!("{name}.{ext}"))
        .save_file()?;
    if path.extension().is_none() {
        path.set_extension(ext);
    }
    Some(path)
}

/// Dialog of a simulation error. The technical detail (English, from the error type) is kept
/// only when it says more than the translated message: which parameter, how many cells.
fn sim_error(e: &wavemap_sim::SimError) -> UserError {
    use wavemap_sim::SimError;
    let detail = match e {
        SimError::Invalid(_) | SimError::GridTooLarge { .. } => e.to_string(),
        _ => String::new(),
    };
    UserError {
        key: e.i18n_key(),
        detail,
    }
}

fn export_error(detail: String) -> UserError {
    UserError {
        key: "export.failed",
        detail,
    }
}

fn with_json_ext(mut p: PathBuf) -> PathBuf {
    if p.extension().is_none() {
        p.set_extension(JSON_EXT);
    }
    p
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

fn persist_error(e: &PersistError) -> UserError {
    UserError {
        key: e.i18n_key(),
        detail: e.to_string(),
    }
}

impl WaveMapApp {
    /// App with the saved preferences applied (theme, advanced mode). The language is set by
    /// `main` before the window opens. `prefs_error` is a load problem to show in the status bar.
    pub fn with_prefs(
        ctx: &Context,
        prefs: Preferences,
        prefs_path: Option<PathBuf>,
        prefs_error: Option<String>,
    ) -> Self {
        let mut app = Self::default();
        ctx.set_theme(theme_preference(prefs.theme));
        app.state.advanced = prefs.advanced_mode;
        app.notice = prefs_error.map(|e| fill(&t("prefs.load_error"), &[("detail", e)]));
        app.prefs = prefs;
        app.prefs_path = prefs_path;
        app
    }

    /// Saves the preferences after a change from the menu. A failure is reported in the status
    /// bar; the change stays in effect for this session.
    fn save_prefs(&mut self) {
        self.prefs.lang = Some(crate::i18n::lang().code().to_string());
        self.prefs.advanced_mode = self.state.advanced;
        let Some(path) = &self.prefs_path else {
            return;
        };
        if let Err(e) = self.prefs.save(path) {
            self.notice = Some(fill(&t("prefs.save_error"), &[("detail", e.to_string())]));
        }
    }

    // ---- file actions ------------------------------------------------------------------

    fn do_new(&mut self) {
        let fresh = AppState::new_empty(&t("project.default_name"), &t("floors.default_ground"));
        self.state.replace_project(fresh.project, None);
        self.calib.unload();
        self.sim.reset();
        self.editor.view.needs_fit = true;
        self.editor.tools.cancel();
    }

    fn do_open(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter(t("file.filter"), &[JSON_EXT])
            .pick_file()
        else {
            return;
        };
        match load_project(&path) {
            Ok(project) => {
                self.state.replace_project(project, Some(path));
                self.calib.unload();
                self.sim.reset();
                self.editor.view.needs_fit = true;
                self.editor.tools.cancel();
            }
            // A failed load never touches the project being edited.
            Err(e) => self.state.error = Some(persist_error(&e)),
        }
    }

    /// Saves to the known path, or asks for one. Returns `true` if the project was saved.
    fn do_save(&mut self) -> bool {
        match self.state.path.clone() {
            Some(p) => self.save_to(p),
            None => self.do_save_as(),
        }
    }

    fn do_save_as(&mut self) -> bool {
        let Some(path) = rfd::FileDialog::new()
            .add_filter(t("file.filter"), &[JSON_EXT])
            .set_file_name(format!("{}.{JSON_EXT}", self.state.project.name))
            .save_file()
        else {
            return false;
        };
        self.save_to(with_json_ext(path))
    }

    fn save_to(&mut self, path: PathBuf) -> bool {
        match save_project(&self.state.project, &path) {
            Ok(()) => {
                self.state.mark_saved(path);
                true
            }
            Err(e) => {
                self.state.error = Some(persist_error(&e));
                false
            }
        }
    }

    /// Runs `action`, asking first if there are unsaved changes.
    fn request(&mut self, action: Pending) {
        if self.state.is_dirty() {
            self.pending = Some(action);
        } else {
            self.perform(action);
        }
    }

    fn perform(&mut self, action: Pending) {
        match action {
            Pending::New => self.do_new(),
            Pending::Open => self.do_open(),
            Pending::Quit => self.allow_close = true,
        }
    }

    // ---- editing actions ---------------------------------------------------------------

    fn delete_selection(&mut self) {
        let Some(f) = self.state.floor else { return };
        match self.state.selection {
            Selection::Wall(id) => {
                self.state.edit(|p| p.remove_wall(f, id));
            }
            Selection::Opening(id) => {
                self.state.edit(|p| p.remove_opening(f, id));
            }
            Selection::Room(id) => {
                self.state.edit(|p| p.remove_room(f, id));
            }
            Selection::Router(id) => {
                self.state.edit(|p| p.remove_router(id));
            }
            Selection::None | Selection::UnnamedRoom(_) => {}
        }
    }

    fn handle_shortcuts(&mut self, ctx: &Context) {
        let cmd = Modifiers::COMMAND;
        let redo = KeyboardShortcut::new(cmd | Modifiers::SHIFT, Key::Z);
        let undo = KeyboardShortcut::new(cmd, Key::Z);
        let save = KeyboardShortcut::new(cmd, Key::S);
        let (do_redo, do_undo, do_save, del) = ctx.input_mut(|i| {
            (
                // Redo first: Cmd+Shift+Z also matches the plain undo shortcut.
                i.consume_shortcut(&redo),
                i.consume_shortcut(&undo),
                i.consume_shortcut(&save),
                i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace),
            )
        });
        let typing = ctx.egui_wants_keyboard_input();
        if do_redo {
            self.state.redo();
        } else if do_undo {
            self.state.undo();
        }
        if do_save {
            self.do_save();
        }
        if del && !typing {
            self.delete_selection();
        }
    }

    // ---- UI pieces ---------------------------------------------------------------------

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(t("menu.file"), |ui| {
                if ui.button(t("menu.new")).clicked() {
                    self.request(Pending::New);
                    ui.close();
                }
                if ui.button(t("menu.open")).clicked() {
                    self.request(Pending::Open);
                    ui.close();
                }
                if ui.button(t("menu.save")).clicked() {
                    self.do_save();
                    ui.close();
                }
                if ui.button(t("menu.save_as")).clicked() {
                    self.do_save_as();
                    ui.close();
                }
                ui.separator();
                if ui.button(t("menu.quit")).clicked() {
                    self.request(Pending::Quit);
                    ui.close();
                }
            });
            ui.menu_button(t("menu.edit"), |ui| {
                if ui
                    .add_enabled(self.state.can_undo(), egui::Button::new(t("menu.undo")))
                    .clicked()
                {
                    self.state.undo();
                    ui.close();
                }
                if ui
                    .add_enabled(self.state.can_redo(), egui::Button::new(t("menu.redo")))
                    .clicked()
                {
                    self.state.redo();
                    ui.close();
                }
                let has_sel = self.state.selection != Selection::None;
                if ui
                    .add_enabled(has_sel, egui::Button::new(t("action.delete")))
                    .clicked()
                {
                    self.delete_selection();
                    ui.close();
                }
            });
            ui.menu_button(t("menu.view"), |ui| {
                ui.checkbox(&mut self.editor.show_grid, t("view.grid"));
                ui.checkbox(&mut self.show_validation, t("view.validation"));
                if ui
                    .checkbox(&mut self.state.advanced, t("view.advanced"))
                    .changed()
                {
                    self.save_prefs();
                }
                if ui.button(t("view.fit")).clicked() {
                    self.editor.view.needs_fit = true;
                    ui.close();
                }
                ui.separator();
                ui.menu_button(t("view.language"), |ui| {
                    let current = crate::i18n::lang();
                    for lang in crate::i18n::Lang::ALL {
                        if ui.radio(current == lang, lang.native_name()).clicked() {
                            crate::i18n::set_lang(lang);
                            self.save_prefs();
                            ui.close();
                        }
                    }
                });
                ui.menu_button(t("view.theme"), |ui| {
                    for theme in Theme::ALL {
                        if ui
                            .radio(self.prefs.theme == theme, t(theme_key(theme)))
                            .clicked()
                        {
                            self.prefs.theme = theme;
                            ui.ctx().set_theme(theme_preference(theme));
                            self.save_prefs();
                            ui.close();
                        }
                    }
                });
            });
        });
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for tool in Tool::ALL {
                if ui
                    .selectable_label(self.editor.tools.tool == tool, t(tool.i18n_key()))
                    .clicked()
                {
                    self.editor.tools.set_tool(tool);
                }
            }
            ui.separator();
            ui.checkbox(&mut self.editor.snap.grid, t("snap.grid"));
            ui.checkbox(&mut self.editor.snap.endpoints, t("snap.endpoints"));
            if self.editor.snap.grid {
                egui::ComboBox::from_id_salt("snap_step")
                    .selected_text(format!("{} cm", (self.editor.snap.grid_m * 100.0).round()))
                    .show_ui(ui, |ui| {
                        for step in [0.05, 0.1, 0.25, 0.5, 1.0] {
                            ui.selectable_value(
                                &mut self.editor.snap.grid_m,
                                step,
                                format!("{} cm", (step * 100.0).round()),
                            );
                        }
                    });
            }
            ui.separator();
            if ui.button(t("view.fit")).clicked() {
                self.editor.view.needs_fit = true;
            }
            ui.separator();
            self.simulation_controls(ui);
        });
    }

    /// Band selector, Simulate / Cancel button and progress.
    fn simulation_controls(&mut self, ui: &mut egui::Ui) {
        let running = self.sim.is_running();
        ui.add_enabled_ui(!running, |ui| {
            ui.label(t("sim.band"));
            for (band, key) in [(Band::Ghz2_4, "sim.band.2_4"), (Band::Ghz5, "sim.band.5")] {
                ui.selectable_value(&mut self.band, band, t(key));
            }
        });
        if running {
            if ui.button(t("sim.cancel")).clicked() {
                self.sim.cancel();
            }
            let p = self.sim.progress().unwrap_or(0.0);
            let mut text = format!("{} {:.0}%", t("sim.running"), p * 100.0);
            if let Some((level, restarts)) = self.sim.running_level() {
                if level > 0 {
                    text += &format!(
                        " · {}",
                        fill(&t("sim.running.level"), &[("level", level.to_string())])
                    );
                }
                if restarts > 0 {
                    text += &format!(
                        " · {}",
                        fill(&t("sim.running.restarts"), &[("n", restarts.to_string())])
                    );
                }
            }
            ui.add(egui::ProgressBar::new(p).desired_width(220.0).text(text));
        } else {
            if ui.button(t("sim.run")).clicked() {
                self.start_simulation();
            }
        }
    }

    fn start_simulation(&mut self) {
        if let Err(e) = self.sim.start(&self.state, self.band) {
            self.state.error = Some(sim_error(&e));
        }
    }

    // ---- results -----------------------------------------------------------------------

    /// Base name of exported files: project, floor and band.
    fn export_name(&self) -> String {
        let floor = self
            .state
            .floor
            .and_then(|f| self.state.project.floor(f))
            .map(|f| f.name.clone())
            .unwrap_or_default();
        let band = match self.band {
            Band::Ghz2_4 => "2.4GHz",
            Band::Ghz5 => "5GHz",
        };
        format!("{} - {floor} - {band}", self.state.project.name)
    }

    fn results_action(&mut self, ctx: &Context, action: ResultsAction) {
        match action {
            ResultsAction::Simulate => self.start_simulation(),
            ResultsAction::ExportPng => {
                let (Some(rect), Some(path)) = (
                    self.editor.canvas_rect,
                    save_dialog(&self.export_name(), PNG_EXT),
                ) else {
                    return;
                };
                let (tx, rx) = std::sync::mpsc::channel();
                ctx.request_screenshot(move |img| {
                    let _ = tx.send(img);
                });
                self.shot = Some(PendingShot {
                    path,
                    rect,
                    pixels_per_point: ctx.pixels_per_point(),
                    rx,
                    frames: 0,
                });
            }
            ResultsAction::ExportPngSimple => {
                if let Some(path) = save_dialog(&self.export_name(), PNG_EXT) {
                    self.export_simple_png(&path, false);
                }
            }
            ResultsAction::ExportJson => {
                let Some(path) = save_dialog(&self.export_name(), JSON_EXT) else {
                    return;
                };
                let Some(f) = self.sim.result_mut(self.state.floor, self.band) else {
                    return;
                };
                let v = export::result_json(f, &self.state.project);
                let r = serde_json::to_string_pretty(&v)
                    .map_err(|e| e.to_string())
                    .and_then(|text| std::fs::write(&path, text).map_err(|e| e.to_string()));
                self.finish_export(&path, r);
            }
        }
    }

    fn export_simple_png(&mut self, path: &Path, fallback: bool) {
        let Some(f) = self.sim.result_mut(self.state.floor, self.band) else {
            return;
        };
        let img = export::simple_png_of(f, &self.state.project, self.view, self.scale_mode);
        let r = export::write_png(path, &img);
        self.finish_export(path, r);
        if fallback && self.notice.is_some() {
            self.notice = Some(format!("{} {}", t("export.fallback"), file_name(path)));
        }
    }

    fn finish_export(&mut self, path: &Path, r: Result<(), String>) {
        match r {
            Ok(()) => {
                self.notice = Some(fill(&t("export.saved"), &[("file", file_name(path))]));
            }
            Err(e) => self.state.error = Some(export_error(e)),
        }
    }

    /// Completes a pending PNG screenshot (or falls back to the CPU export).
    fn poll_screenshot(&mut self, ctx: &Context) {
        let Some(shot) = &mut self.shot else { return };
        match shot.poll() {
            ShotPoll::Waiting => ctx.request_repaint(),
            ShotPoll::Ready(img) => {
                let path = shot.path.clone();
                self.shot = None;
                let r = export::write_png(&path, &img);
                self.finish_export(&path, r);
            }
            ShotPoll::Unavailable => {
                let path = shot.path.clone();
                self.shot = None;
                self.export_simple_png(&path, true);
            }
        }
    }

    fn settings_action(&mut self, action: SettingsAction) {
        match action {
            SettingsAction::ImportTable => {
                let Some(path) = rfd::FileDialog::new()
                    .add_filter("JSON", &[JSON_EXT])
                    .pick_file()
                else {
                    return;
                };
                match settings::read_table(&path) {
                    Ok(table) => {
                        self.state.edit(|p| p.throughput = table);
                    }
                    Err(e) => self.state.error = Some(e),
                }
            }
            SettingsAction::ExportTable => {
                let Some(path) = save_dialog("throughput-table", JSON_EXT) else {
                    return;
                };
                match settings::write_table(&path, &self.state.project.throughput) {
                    Ok(()) => self.finish_export(&path, Ok(())),
                    Err(e) => self.state.error = Some(e),
                }
            }
        }
    }

    fn calib_action(&mut self, action: CalibAction) {
        // Only the OS and CSV reader messages add something to the translated text.
        let measurement_error = |e: MeasurementError| UserError {
            key: e.i18n_key(),
            detail: match &e {
                MeasurementError::Io(d) | MeasurementError::Malformed(d) => d.clone(),
                _ => String::new(),
            },
        };
        match action {
            CalibAction::Import => {
                let Some(path) = rfd::FileDialog::new()
                    .add_filter("CSV", &["csv"])
                    .pick_file()
                else {
                    return;
                };
                // The size is checked before reading the whole file (E05).
                let data = match std::fs::metadata(&path) {
                    Ok(m) if m.len() > MAX_BYTES as u64 => Err(MeasurementError::TooLarge {
                        bytes: usize::try_from(m.len()).unwrap_or(usize::MAX),
                    }),
                    _ => std::fs::read(&path).map_err(|e| MeasurementError::Io(e.to_string())),
                };
                let loaded = data.and_then(|d| self.calib.load(&path, d, &self.state.project));
                if let Err(e) = loaded {
                    self.state.error = Some(measurement_error(e));
                }
            }
            CalibAction::Remove => self.calib.unload(),
            CalibAction::Start => {
                if let Err(e) = self.calib.start(&self.state) {
                    self.state.error = Some(measurement_error(e));
                }
            }
            CalibAction::Cancel => self.calib.cancel(),
            CalibAction::Apply => match self.calib.apply(&mut self.state) {
                Ok(()) => self.notice = Some(t("calib.applied")),
                Err(e) => {
                    self.state.error = Some(UserError {
                        key: "calib.err.apply",
                        detail: e.to_string(),
                    })
                }
            },
            CalibAction::Discard => self.calib.discard(),
        }
    }

    /// Legend of the shown result, or `None` without a result.
    fn legend(&mut self) -> Option<Legend> {
        let project = &self.state.project;
        let floor_name = self
            .state
            .floor
            .and_then(|f| project.floor(f))
            .map(|f| f.name.clone())
            .unwrap_or_default();
        let f = self.sim.result_mut(self.state.floor, self.band)?;
        let band = t(match self.band {
            Band::Ghz2_4 => "sim.band.2_4",
            Band::Ghz5 => "sim.band.5",
        });
        let body = match self.view {
            ResultView::Router => LegendBody::Routers(
                f.router_ids
                    .iter()
                    .enumerate()
                    .filter_map(|(i, id)| {
                        let r = project.router(*id)?;
                        // Routers of other floors are listed only if they serve something.
                        let serves = f.result.best_router.iter().any(|&b| usize::from(b) == i);
                        (r.floor == f.result.floor || serves)
                            .then(|| (r.name.clone(), router_color(i)))
                    })
                    .collect(),
            ),
            view => LegendBody::Gradient {
                scale: f.scale(project, view, self.scale_mode),
                view,
            },
        };
        let title = t(match self.view {
            ResultView::Power => "legend.power",
            ResultView::Throughput => "legend.throughput",
            ResultView::Router => "legend.router",
        });
        let mut notes = vec![(format!("{floor_name} · {band}"), false)];
        if f.quality.is_degraded() {
            notes.push((
                fill(
                    &t("legend.degraded"),
                    &[("level", f.quality.level.index().to_string())],
                ),
                true,
            ));
        }
        if self.view == ResultView::Power && self.scale_mode == ScaleMode::Fitted {
            notes.push((t("legend.fitted"), false));
        }
        if f.is_stale() {
            notes.push((t("legend.stale"), true));
        }
        notes.push((t("legend.accuracy"), false));
        Some(Legend {
            title,
            body,
            dead_label: fill(
                &t("legend.dead"),
                &[(
                    "value",
                    format_value(
                        ResultView::Power,
                        project.settings.dead_zone_threshold_dbm as f32,
                    ),
                )],
            ),
            notes,
        })
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            match self.editor.pointer_m {
                Some(p) => ui.monospace(format!("x {:.2} m  y {:.2} m", p.x, p.y)),
                None => ui.monospace("x -  y -"),
            };
            ui.separator();
            ui.label(t(self.editor.tools.tool.hint_key()));
            ui.separator();
            ui.label(t("status.accuracy"));
        });
        // Second row, wrapping: values under the pointer, export outcome.
        let probe = self.probe_text();
        if probe.is_none() && self.notice.is_none() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if let Some(p) = probe {
                ui.monospace(p);
                ui.separator();
            }
            if let Some(n) = &self.notice {
                ui.label(n);
            }
        });
    }

    /// "−52 dBm · 230 Mbps · Router 1" at the pointer, when a result is shown.
    fn probe_text(&self) -> Option<String> {
        let info = self.probe?;
        let power = info
            .power_dbm
            .map_or_else(|| t("results.probe.none"), |v| format!("{v:.0} dBm"));
        let router = info
            .router
            .and_then(|id| self.state.project.router(id))
            .map(|r| r.name.clone())
            .unwrap_or_default();
        Some(format!("{power} · {:.0} Mbps · {router}", info.mbps))
    }

    fn dialogs(&mut self, ctx: &Context) {
        if let Some(action) = self.pending {
            let mut choice = None;
            egui::Window::new(t("dialog.unsaved.title"))
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(t("dialog.unsaved.body"));
                    ui.horizontal(|ui| {
                        if ui.button(t("dialog.save")).clicked() {
                            choice = Some(Some(true));
                        }
                        if ui.button(t("dialog.discard")).clicked() {
                            choice = Some(Some(false));
                        }
                        if ui.button(t("dialog.cancel")).clicked() {
                            choice = Some(None);
                        }
                    });
                });
            match choice {
                Some(Some(true)) => {
                    // Continue only if the save really happened (not cancelled, no error).
                    if self.do_save() {
                        self.pending = None;
                        self.perform(action);
                    } else {
                        self.pending = None;
                    }
                }
                Some(Some(false)) => {
                    self.pending = None;
                    self.perform(action);
                }
                Some(None) => self.pending = None,
                None => {}
            }
        }
        if let Some(err) = self.state.error.clone() {
            let mut close = false;
            egui::Window::new(t("dialog.error.title"))
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(RichText::new(t(err.key)).strong());
                    if !err.detail.is_empty() {
                        ui.label(RichText::new(&err.detail).small().weak());
                    }
                    if ui.button(t("dialog.ok")).clicked() {
                        close = true;
                    }
                });
            if close {
                self.state.error = None;
            }
        }
    }

    fn update_title(&mut self, ctx: &Context) {
        let name = self
            .state
            .path
            .as_deref()
            .map(file_name)
            .unwrap_or_else(|| self.state.project.name.clone());
        let mark = if self.state.is_dirty() { "*" } else { "" };
        let title = format!("{mark}{name} — {}", t("app.title"));
        if title != self.last_title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
    }
}

impl eframe::App for WaveMapApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // Closing the window with unsaved changes asks first.
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            if self.state.is_dirty() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.pending = Some(Pending::Quit);
            } else {
                self.allow_close = true;
            }
        }
        if self.allow_close && self.pending.is_none() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }

        self.handle_shortcuts(&ctx);

        if let Some(e) = self.sim.poll() {
            self.state.error = Some(sim_error(&e));
        }
        if let Some(e) = self.calib.poll() {
            self.state.error = Some(sim_error(&e));
        }
        if self.sim.is_running() || self.calib.is_running() {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }
        self.poll_screenshot(&ctx);
        self.sim.refresh(&self.state);
        self.editor.result_layer = self.sim.layer(
            &ctx,
            &self.state.project,
            self.state.floor,
            self.band,
            self.view,
            self.scale_mode,
        );
        self.editor.legend = self.legend();
        self.editor.markers = self.calib.markers(self.state.floor, self.band);
        self.probe = self.editor.pointer_m.and_then(|p| {
            self.sim
                .result_mut(self.state.floor, self.band)
                .and_then(|f| f.probe(&self.state.project, p))
        });

        egui::Panel::top("menu_bar").show(ui, |ui| self.menu_bar(ui));
        egui::Panel::top("toolbar").show(ui, |ui| self.toolbar(ui));
        egui::Panel::bottom("status_bar").show(ui, |ui| self.status_bar(ui));
        if self.show_validation {
            egui::Panel::bottom("validation")
                .resizable(true)
                .default_size(120.0)
                .min_size(60.0)
                .max_size(300.0)
                .show(ui, |ui| {
                    if let Some(go) = validation::show(ui, &mut self.state) {
                        if let Some(p) = go.position {
                            self.editor.focus(p);
                        }
                    }
                });
        }
        // Wide content (the calibration tables) must not push the canvas off the window.
        let side_max = (ui.available_width() * SIDE_PANEL_MAX_FRACTION).max(SIDE_PANEL_MIN_MAX);
        egui::Panel::left("side")
            .resizable(true)
            .default_size(260.0_f32.min(side_max))
            .max_size(side_max)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    plan::floors_panel(ui, &mut self.state, &mut self.editor);
                    ui.separator();
                    plan::tool_options(ui, &mut self.editor);
                    ui.separator();
                    routers::catalog_panel(
                        ui,
                        &mut self.routers_ui,
                        &mut self.state,
                        &mut self.editor,
                    );
                    ui.separator();
                    routers::project_routers_panel(ui, &mut self.state);
                    ui.separator();
                    plan::properties_panel(ui, &mut self.state);
                });
            });
        let mut results_action = None;
        let mut settings_action = None;
        let mut calib_action = None;
        egui::Panel::right("results")
            .resizable(true)
            .default_size(290.0_f32.min(side_max))
            .max_size(side_max)
            .show(ui, |ui| {
                egui::ScrollArea::both().show(ui, |ui| {
                    results_action = results::show(
                        ui,
                        &mut self.state,
                        &mut self.sim,
                        &mut self.band,
                        &mut self.view,
                        &mut self.scale_mode,
                    );
                    // RF parameters stay hidden until advanced mode (T63).
                    if self.state.advanced {
                        ui.separator();
                        settings_action = settings::show(ui, &mut self.state);
                    }
                    ui.separator();
                    calib_action = calibration::show(ui, &self.calib, &self.state.project);
                });
            });
        if let Some(a) = results_action {
            self.results_action(&ctx, a);
        }
        if let Some(a) = settings_action {
            self.settings_action(a);
        }
        if let Some(a) = calib_action {
            self.calib_action(a);
        }
        egui::CentralPanel::default().show(ui, |ui| {
            canvas::show(ui, &mut self.editor, &mut self.state);
        });

        // A gesture ends when the pointer is up and no text field is being edited.
        if !ctx.input(|i| i.pointer.any_down()) && !ctx.egui_wants_keyboard_input() {
            self.state.end_gesture();
        }
        self.dialogs(&ctx);
        self.update_title(&ctx);
    }
}

#[cfg(test)]
mod dialog_tests {
    use super::*;
    use wavemap_sim::SimError;

    /// T72/T73 (app side): saved preferences are applied at start and saved after a change;
    /// a load problem is a status-bar message, not a dialog.
    #[test]
    fn t72_preferences_are_applied_and_saved() {
        let dir = std::env::temp_dir().join(format!("wavemap-app-prefs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("preferences.json");
        let ctx = Context::default();
        let prefs = Preferences {
            theme: Theme::Light,
            advanced_mode: true,
            ..Preferences::default()
        };
        let mut app =
            WaveMapApp::with_prefs(&ctx, prefs, Some(path.clone()), Some("broken".into()));
        assert!(app.state.advanced);
        assert_eq!(
            ctx.options(|o| o.theme_preference),
            egui::ThemePreference::Light
        );
        assert!(app.state.error.is_none(), "never a blocking dialog");
        assert!(app.notice.as_deref().is_some_and(|n| n.contains("broken")));

        app.state.advanced = false;
        app.prefs.theme = Theme::Dark;
        app.save_prefs();
        let saved = Preferences::load(&path).expect("saved");
        assert!(!saved.advanced_mode);
        assert_eq!(saved.theme, Theme::Dark);
        assert_eq!(saved.lang.as_deref(), Some(crate::i18n::lang().code()));
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn t71_languages_round_trip_through_their_codes() {
        for lang in crate::i18n::Lang::ALL {
            assert_eq!(crate::i18n::Lang::from_locale(lang.code()), Some(lang));
        }
    }

    #[test]
    fn sim_error_detail_only_when_it_adds_something() {
        assert!(sim_error(&SimError::NoRouters).detail.is_empty());
        assert_eq!(sim_error(&SimError::NoRouters).key, "sim.err.no_routers");
        assert!(
            sim_error(&SimError::GridTooLarge { cells: 9 })
                .detail
                .contains('9')
        );
    }
}
