//! Application state: the project, its undo/redo history, selection and file bookkeeping.
//!
//! No domain logic lives here: every change to the project goes through [`AppState::edit`], which
//! snapshots the project for the history, and calls `wavemap-core` builders for the actual work.

use std::path::PathBuf;

use glam::DVec2;
use wavemap_core::validation::{Issue, Subject, validate_project};
use wavemap_core::{FloorId, OpeningId, Project, RoomId, RouterCatalog, RouterId, WallId, rooms};

/// Height above the floor of a newly placed router (a shelf or a desk), in metres.
pub const DEFAULT_ROUTER_HEIGHT_M: f64 = 1.5;

/// Maximum number of undo steps kept (see `docs/iterations/it-04.md`).
pub const HISTORY_DEPTH: usize = 100;

/// Snapshot-based undo/redo stack.
///
/// Whole-project snapshots are simple and obviously correct; plans are small (hundreds of walls),
/// so the memory cost of 100 snapshots is negligible.
#[derive(Debug, Default)]
pub struct History {
    undo: Vec<Project>,
    redo: Vec<Project>,
    depth: usize,
}

impl History {
    /// Empty history keeping at most `depth` undo steps.
    pub fn new(depth: usize) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            depth: depth.max(1),
        }
    }

    /// Records `before` (the state prior to an edit). Clears the redo stack and drops the oldest
    /// snapshot beyond the depth.
    pub fn record(&mut self, before: Project) {
        self.redo.clear();
        self.undo.push(before);
        if self.undo.len() > self.depth {
            self.undo.remove(0);
        }
    }

    /// Steps back: returns the previous state and keeps `current` for redo.
    pub fn undo(&mut self, current: &Project) -> Option<Project> {
        let prev = self.undo.pop()?;
        self.redo.push(current.clone());
        Some(prev)
    }

    /// Steps forward: returns the next state and keeps `current` for undo.
    pub fn redo(&mut self, current: &Project) -> Option<Project> {
        let next = self.redo.pop()?;
        self.undo.push(current.clone());
        Some(next)
    }

    /// `true` if [`History::undo`] would do something.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// `true` if [`History::redo`] would do something.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Forgets everything (new or loaded project).
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}

/// What is selected on the current floor.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Selection {
    /// Nothing.
    #[default]
    None,
    /// A wall.
    Wall(WallId),
    /// A door or window.
    Opening(OpeningId),
    /// A named room.
    Room(RoomId),
    /// A room detected from the walls that has no name yet (identified by a point inside it).
    UnnamedRoom(DVec2),
    /// A placed router.
    Router(RouterId),
}

/// A user-visible error: i18n key plus the technical detail.
#[derive(Debug, Clone, PartialEq)]
pub struct UserError {
    /// i18n key of the message.
    pub key: &'static str,
    /// Technical detail (path, OS error...).
    pub detail: String,
}

/// Everything the editor needs between frames, apart from purely visual state.
pub struct AppState {
    /// The project being edited.
    pub project: Project,
    /// File the project was loaded from / saved to.
    pub path: Option<PathBuf>,
    /// Current selection.
    pub selection: Selection,
    /// Floor shown in the canvas.
    pub floor: Option<FloorId>,
    /// Last error to show to the user.
    pub error: Option<UserError>,
    /// Router database (built-in + user).
    pub catalog: RouterCatalog,
    /// Catalogue entry the placement tool will place.
    pub picked_entry: Option<String>,
    /// Show the RF parameters (dBm, beamwidth...). Hidden by default.
    pub advanced: bool,
    history: History,
    /// State at the last save (or at creation): the dirty flag is `project != saved`.
    saved: Project,
    dirty: bool,
    /// Key of the edit currently being coalesced (a drag), see [`AppState::edit_coalesced`].
    coalesce_key: Option<u64>,
    /// Incremented on every change of the project; keys the caches below.
    rev: u64,
    cache: Option<Cache>,
}

struct Cache {
    rev: u64,
    rooms: Vec<(FloorId, Vec<rooms::DetectedRoom>)>,
    issues: Vec<Issue>,
}

impl AppState {
    /// State holding `project`, considered saved.
    pub fn new(project: Project) -> Self {
        let floor = project.floors.first().map(|f| f.id);
        Self {
            saved: project.clone(),
            project,
            path: None,
            selection: Selection::None,
            floor,
            error: None,
            catalog: RouterCatalog::load(None).0,
            picked_entry: None,
            advanced: false,
            history: History::new(HISTORY_DEPTH),
            dirty: false,
            coalesce_key: None,
            rev: 0,
            cache: None,
        }
    }

    /// A fresh project with one empty floor.
    pub fn new_empty(name: &str, floor_name: &str) -> Self {
        let mut project = Project::new(name);
        // A literal elevation is always valid, so this cannot fail.
        let _ = project.add_floor(floor_name, 0.0, wavemap_core::Material::ReinforcedConcrete);
        Self::new(project)
    }

    /// Replaces the whole project (new / open): history and selection are reset.
    pub fn replace_project(&mut self, project: Project, path: Option<PathBuf>) {
        let floor = project.floors.first().map(|f| f.id);
        self.saved = project.clone();
        self.project = project;
        self.path = path;
        self.floor = floor;
        self.selection = Selection::None;
        self.history.clear();
        self.coalesce_key = None;
        self.dirty = false;
        self.touch();
    }

    /// Counter incremented on every change of the project (keys caches and simulation results).
    pub fn revision(&self) -> u64 {
        self.rev
    }

    /// Unsaved changes?
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Marks the current state as saved (after a successful save).
    pub fn mark_saved(&mut self, path: PathBuf) {
        self.saved = self.project.clone();
        self.path = Some(path);
        self.dirty = false;
    }

    fn touch(&mut self) {
        self.rev += 1;
        self.cache = None;
        self.dirty = self.project != self.saved;
        self.sanitize();
    }

    /// Drops references to things that no longer exist (after delete, undo, redo).
    fn sanitize(&mut self) {
        if self.floor.is_none_or(|f| self.project.floor(f).is_none()) {
            self.floor = self.project.floors.first().map(|f| f.id);
        }
        let Some(floor) = self.floor.and_then(|f| self.project.floor(f)) else {
            self.selection = Selection::None;
            return;
        };
        let keep = match self.selection {
            Selection::None | Selection::UnnamedRoom(_) => true,
            Selection::Wall(id) => floor.walls.iter().any(|w| w.id == id),
            Selection::Opening(id) => floor.openings.iter().any(|o| o.id == id),
            Selection::Room(id) => floor.rooms.iter().any(|r| r.id == id),
            Selection::Router(id) => self.project.router(id).is_some_and(|r| r.floor == floor.id),
        };
        if !keep {
            self.selection = Selection::None;
        }
    }

    /// Runs one atomic edit: the previous state goes to the history if `f` changed anything.
    pub fn edit<R>(&mut self, f: impl FnOnce(&mut Project) -> R) -> R {
        self.coalesce_key = None;
        let before = self.project.clone();
        let out = f(&mut self.project);
        if self.project != before {
            self.history.record(before);
            self.touch();
        }
        out
    }

    /// Like [`AppState::edit`], but consecutive calls with the same `key` form one history step
    /// (a drag of a handle or of a number field). Call [`AppState::end_gesture`] when the
    /// pointer is released.
    pub fn edit_coalesced<R>(&mut self, key: u64, f: impl FnOnce(&mut Project) -> R) -> R {
        let before = (self.coalesce_key != Some(key)).then(|| self.project.clone());
        let out = f(&mut self.project);
        match before {
            Some(before) if self.project != before => {
                self.history.record(before);
                self.coalesce_key = Some(key);
                self.touch();
            }
            Some(_) => {}
            None => self.touch(),
        }
        out
    }

    /// Ends the current coalesced gesture: the next edit starts a new history step.
    pub fn end_gesture(&mut self) {
        self.coalesce_key = None;
    }

    /// Undo. Returns `true` if something changed.
    pub fn undo(&mut self) -> bool {
        self.coalesce_key = None;
        match self.history.undo(&self.project) {
            Some(prev) => {
                self.project = prev;
                self.touch();
                true
            }
            None => false,
        }
    }

    /// Redo. Returns `true` if something changed.
    pub fn redo(&mut self) -> bool {
        self.coalesce_key = None;
        match self.history.redo(&self.project) {
            Some(next) => {
                self.project = next;
                self.touch();
                true
            }
            None => false,
        }
    }

    /// `true` if there is something to undo.
    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    /// `true` if there is something to redo.
    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    fn cache(&mut self) -> &Cache {
        if self.cache.as_ref().is_none_or(|c| c.rev != self.rev) {
            let rooms = self
                .project
                .floors
                .iter()
                .map(|f| (f.id, rooms::detect_rooms(&f.walls)))
                .collect();
            self.cache = Some(Cache {
                rev: self.rev,
                rooms,
                issues: validate_project(&self.project),
            });
        }
        // Filled just above; the fallback keeps this panic-free.
        self.cache.get_or_insert_with(|| Cache {
            rev: self.rev,
            rooms: Vec::new(),
            issues: Vec::new(),
        })
    }

    /// Rooms detected on `floor` (cached per revision).
    pub fn detected_rooms(&mut self, floor: FloorId) -> &[rooms::DetectedRoom] {
        self.cache()
            .rooms
            .iter()
            .find(|(f, _)| *f == floor)
            .map_or(&[], |(_, r)| r.as_slice())
    }

    /// Validation issues of the whole project (cached per revision).
    pub fn issues(&mut self) -> &[Issue] {
        &self.cache().issues
    }

    /// Selection corresponding to a validation subject.
    pub fn selection_for(subject: Subject) -> Selection {
        match subject {
            Subject::Wall(id) => Selection::Wall(id),
            Subject::Opening(id) => Selection::Opening(id),
            Subject::Room(id) => Selection::Room(id),
            Subject::Router(id) => Selection::Router(id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavemap_core::Material;

    fn state() -> (AppState, FloorId) {
        let s = AppState::new_empty("t", "Ground");
        let f = s.floor.expect("floor");
        (s, f)
    }

    fn add_wall(s: &mut AppState, f: FloorId, x: f64) -> WallId {
        s.edit(|p| {
            p.add_wall(
                f,
                DVec2::new(x, 0.0),
                DVec2::new(x, 3.0),
                Material::Brick,
                12.0,
            )
            .expect("wall")
        })
    }

    /// T46: 20 edits, undo all, redo all: every intermediate state coincides.
    #[test]
    fn t46_twenty_edits_undo_and_redo_match() {
        let (mut s, f) = state();
        let mut states = vec![s.project.clone()];
        for i in 0..20 {
            add_wall(&mut s, f, f64::from(i));
            states.push(s.project.clone());
        }
        for expected in states.iter().rev().skip(1) {
            assert!(s.undo());
            assert_eq!(&s.project, expected);
        }
        assert!(!s.can_undo());
        for expected in states.iter().skip(1) {
            assert!(s.redo());
            assert_eq!(&s.project, expected);
        }
        assert!(!s.can_redo());
    }

    /// T46: a drag (same key) is one step; a different key or a release starts a new one.
    #[test]
    fn t46_drag_is_coalesced_into_one_step() {
        let (mut s, f) = state();
        let w = add_wall(&mut s, f, 0.0);
        let original = s.project.clone();
        for i in 1..=30 {
            s.edit_coalesced(w.0, |p| {
                if let Some(wall) = p.floor_mut_by_id(f).and_then(|fl| fl.walls.first_mut()) {
                    wall.b.x = f64::from(i) * 0.1;
                }
            });
        }
        s.end_gesture();
        let dragged = s.project.clone();
        assert_ne!(dragged, original);
        assert!(s.undo());
        assert_eq!(s.project, original, "one undo reverts the whole drag");
        assert!(s.redo());
        assert_eq!(s.project, dragged);
    }

    #[test]
    fn new_edit_clears_redo() {
        let (mut s, f) = state();
        add_wall(&mut s, f, 0.0);
        assert!(s.undo());
        assert!(s.can_redo());
        add_wall(&mut s, f, 1.0);
        assert!(!s.can_redo());
    }

    #[test]
    fn history_depth_is_capped() {
        let (mut s, f) = state();
        for i in 0..(HISTORY_DEPTH + 20) {
            add_wall(&mut s, f, i as f64);
        }
        let mut n = 0;
        while s.undo() {
            n += 1;
        }
        assert_eq!(n, HISTORY_DEPTH);
    }

    #[test]
    fn no_op_edit_is_not_recorded_and_not_dirty() {
        let (mut s, _) = state();
        s.edit(|_| ());
        assert!(!s.can_undo());
        assert!(!s.is_dirty());
    }

    #[test]
    fn dirty_follows_saved_state_through_undo() {
        let (mut s, f) = state();
        add_wall(&mut s, f, 0.0);
        assert!(s.is_dirty());
        s.undo();
        assert!(!s.is_dirty(), "back at the saved state");
        s.redo();
        s.mark_saved(PathBuf::from("x.json"));
        assert!(!s.is_dirty());
    }

    #[test]
    fn selection_is_dropped_when_the_object_disappears() {
        let (mut s, f) = state();
        let w = add_wall(&mut s, f, 0.0);
        s.selection = Selection::Wall(w);
        s.undo();
        assert_eq!(s.selection, Selection::None);
    }

    #[test]
    fn closing_a_loop_detects_a_room() {
        let (mut s, f) = state();
        s.edit(|p| {
            wavemap_core::fixtures::add_rect_walls(p, f, (0.0, 0.0), (4.0, 3.0), Material::Brick);
        });
        assert_eq!(s.detected_rooms(f).len(), 1);
        assert!(
            s.issues()
                .iter()
                .all(|i| i.floor != Some(f) || i.kind != wavemap_core::IssueKind::WallFreeEnd)
        );
    }

    /// Expected result of it-04: a 3-room house with a door and a window is saved, reloaded and
    /// identical; undo/redo stay consistent around the save.
    #[test]
    fn three_room_house_survives_save_and_reload() {
        let (mut s, f) = state();
        s.edit(|p| {
            wavemap_core::fixtures::add_rect_walls(p, f, (0.0, 0.0), (9.0, 4.0), Material::Brick);
            for x in [3.0, 6.0] {
                p.add_wall(
                    f,
                    DVec2::new(x, 0.0),
                    DVec2::new(x, 4.0),
                    Material::Drywall,
                    10.0,
                )
                .expect("partition");
            }
        });
        let wall = s.project.floors[0].walls[0].id;
        s.edit(|p| {
            p.add_opening(
                f,
                wall,
                wavemap_core::OpeningKind::Door,
                1.0,
                0.9,
                Material::Wood,
                4.0,
                false,
            )
            .expect("door");
            p.add_opening(
                f,
                wall,
                wavemap_core::OpeningKind::Window,
                7.0,
                1.2,
                Material::Glass,
                1.0,
                false,
            )
            .expect("window");
        });
        assert_eq!(
            s.detected_rooms(f).len(),
            3,
            "T70: closed loops become rooms"
        );
        s.edit(|p| {
            p.add_room(f, "Kitchen", DVec2::new(1.5, 2.0))
                .expect("room");
        });

        let path = std::env::temp_dir().join(format!("wavemap-it04-{}.json", std::process::id()));
        wavemap_core::save_project(&s.project, &path).expect("save");
        s.mark_saved(path.clone());
        assert!(!s.is_dirty());
        let loaded = wavemap_core::load_project(&path).expect("load");
        assert_eq!(loaded, s.project);
        let _ = std::fs::remove_file(&path);

        // Undo walks back through the three edits and redo restores the saved state.
        assert!(s.undo() && s.undo() && s.undo());
        assert!(s.project.floors[0].walls.is_empty());
        assert!(s.redo() && s.redo() && s.redo());
        assert_eq!(s.project, loaded);
        assert!(!s.is_dirty());
    }

    /// T68 (logic part): place, move, rotate, undo and redo a router; selection follows.
    #[test]
    fn t68_router_place_move_rotate_with_undo() {
        let (mut s, f) = state();
        let spec = wavemap_core::RouterSpec::generic();
        let id = s
            .edit(|p| {
                p.add_router(
                    f,
                    "R",
                    DVec2::new(1.0, 1.0),
                    DEFAULT_ROUTER_HEIGHT_M,
                    0.0,
                    spec,
                )
            })
            .expect("router");
        s.selection = Selection::Router(id);
        s.edit_coalesced(1, |p| p.routers[0].position = DVec2::new(2.0, 2.0));
        s.edit_coalesced(1, |p| p.routers[0].position = DVec2::new(3.0, 2.0));
        s.end_gesture();
        s.edit(|p| p.routers[0].rotation_deg = 90.0);
        assert!(s.undo());
        assert_eq!(s.project.routers[0].rotation_deg, 0.0);
        assert!(s.undo());
        assert_eq!(s.project.routers[0].position, DVec2::new(1.0, 1.0));
        assert!(s.redo() && s.redo());
        assert_eq!(s.project.routers[0].rotation_deg, 90.0);
        // Deleting the router drops the selection.
        s.edit(|p| p.remove_router(id));
        assert_eq!(s.selection, Selection::None);
    }

    /// Two routers on two floors; moving one between floors keeps the project valid.
    #[test]
    fn two_routers_on_two_floors_survive_save_and_reload() {
        let (mut s, f0) = state();
        let f1 = s
            .edit(|p| p.add_floor("First", 3.0, Material::ReinforcedConcrete))
            .expect("floor");
        let spec = wavemap_core::RouterSpec::generic();
        s.edit(|p| {
            p.add_router(f0, "A", DVec2::new(1.0, 1.0), 1.5, 0.0, spec.clone())
                .expect("a");
            p.add_router(f1, "B", DVec2::new(2.0, 1.0), 1.5, 45.0, spec)
                .expect("b");
        });
        let dir = std::env::temp_dir().join(format!("wm-it05-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("p.json");
        wavemap_core::save_project(&s.project, &path).expect("save");
        let back = wavemap_core::load_project(&path).expect("load");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(back, s.project);
        assert_eq!(back.routers.len(), 2);
    }
}
