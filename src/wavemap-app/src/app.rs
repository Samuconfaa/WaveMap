//! Application shell: menus, toolbar, panels, shortcuts, file actions and the unsaved-changes
//! confirmation. No domain logic here: everything goes through `AppState` and `wavemap-core`.

use std::path::{Path, PathBuf};

use eframe::egui::{
    self, Align2, Context, Key, KeyboardShortcut, Modifiers, RichText, ViewportCommand,
};
use wavemap_core::router_db::default_user_db_path;
use wavemap_core::{Band, PersistError, RouterCatalog, load_project, save_project};

use crate::i18n::t;
use crate::jobs::{SimRunner, fill, quality_message};
use crate::state::{AppState, Selection, UserError};
use crate::ui::canvas::{self, Editor};
use crate::ui::panels::routers::{self, RoutersUi};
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
    band: Band,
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
            band: Band::Ghz2_4,
        }
    }
}

const JSON_EXT: &str = "json";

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
    // ---- file actions ------------------------------------------------------------------

    fn do_new(&mut self) {
        let fresh = AppState::new_empty(&t("project.default_name"), &t("floors.default_ground"));
        self.state.replace_project(fresh.project, None);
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
                ui.checkbox(&mut self.state.advanced, t("view.advanced"));
                if ui.button(t("view.fit")).clicked() {
                    self.editor.view.needs_fit = true;
                    ui.close();
                }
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
                if let Err(e) = self.sim.start(&self.state, self.band) {
                    self.state.error = Some(UserError {
                        key: e.i18n_key(),
                        detail: e.to_string(),
                    });
                }
            }
            if self.sim.has_result_for(self.state.floor) && ui.button(t("sim.clear")).clicked() {
                self.sim.clear();
            }
        }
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
        if !self.sim.has_result_for(self.state.floor) {
            return;
        }
        // The result line has its own row and wraps: the quality warning must never be cut.
        let warn_color = egui::Color32::from_rgb(220, 160, 30);
        ui.horizontal_wrapped(|ui| {
            if let Some(q) = self.sim.quality_for(self.state.floor) {
                let (msg, warn) = quality_message(q);
                if warn {
                    ui.label(RichText::new(msg).color(warn_color))
                        .on_hover_text(t("sim.quality.hint"));
                } else {
                    ui.label(msg);
                }
                ui.separator();
            }
            if self.sim.is_stale(self.state.revision()) {
                ui.label(RichText::new(t("sim.stale")).color(warn_color));
            } else {
                ui.label(t("sim.debug_note"));
            }
        });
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
                    ui.label(&err.detail);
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
            self.state.error = Some(UserError {
                key: e.i18n_key(),
                detail: e.to_string(),
            });
        }
        if self.sim.is_running() {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }
        self.editor.result_layer = self
            .sim
            .layer(&ctx, self.state.floor, self.state.revision());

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
        egui::Panel::left("side")
            .resizable(true)
            .default_size(260.0)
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
