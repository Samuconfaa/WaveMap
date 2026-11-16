//! Validation panel: the list of issues of the whole project; a click jumps to the position.

use eframe::egui::{Color32, RichText, ScrollArea, Ui};
use glam::DVec2;
use wavemap_core::Severity;
use wavemap_core::validation::Issue;

use crate::i18n::t;
use crate::state::AppState;

/// What the user asked for by clicking an issue.
pub struct Goto {
    /// Position to centre the canvas on, if the issue has one.
    pub position: Option<DVec2>,
}

/// Localised message of an issue (technical detail appended when present).
pub fn issue_message(issue: &Issue) -> String {
    match &issue.detail {
        Some(d) => format!("{} ({d})", t(issue.kind.i18n_key())),
        None => t(issue.kind.i18n_key()),
    }
}

/// Shows the issue list. Returns the navigation request, if any. Selection and floor switch are
/// applied to `state` here; centring the view is left to the caller.
pub fn show(ui: &mut Ui, state: &mut AppState) -> Option<Goto> {
    let issues: Vec<Issue> = state.issues().to_vec();
    let errors = issues
        .iter()
        .filter(|i| i.severity == Severity::Error)
        .count();
    let warnings = issues.len() - errors;
    ui.horizontal(|ui| {
        ui.heading(t("panel.validation"));
        // "Errors: 1" reads right for any count, "1 errors" does not.
        ui.label(format!(
            "{}: {errors} · {}: {warnings}",
            t("validation.errors"),
            t("validation.warnings")
        ));
    });
    if issues.is_empty() {
        ui.label(t("validation.none"));
        return None;
    }
    let mut goto = None;
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for issue in &issues {
                let (tag, color) = match issue.severity {
                    Severity::Error => (t("validation.error"), Color32::from_rgb(220, 70, 60)),
                    Severity::Warning => (t("validation.warning"), Color32::from_rgb(220, 160, 30)),
                };
                let floor_name = issue
                    .floor
                    .and_then(|f| state.project.floor(f))
                    .map(|f| f.name.clone());
                let mut text = format!("{tag}: {}", issue_message(issue));
                if let Some(n) = floor_name {
                    text = format!("{text} [{n}]");
                }
                if let Some(p) = issue.position {
                    text = format!("{text} @ ({:.2}, {:.2}) m", p.x, p.y);
                }
                if ui
                    .selectable_label(false, RichText::new(text).color(color))
                    .clicked()
                {
                    if let Some(f) = issue.floor {
                        state.floor = Some(f);
                    }
                    state.selection = issue
                        .subjects
                        .first()
                        .map_or(crate::state::Selection::None, |s| {
                            AppState::selection_for(*s)
                        });
                    goto = Some(Goto {
                        position: issue.position,
                    });
                }
            }
        });
    goto
}
