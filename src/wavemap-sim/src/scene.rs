//! Compiled geometry of one floor, independent of the material tables.
//!
//! Walls are cut at their openings: an *open door* leaves a gap (free space, whose two ends
//! become diffraction edges for it-08), any other opening (closed door, window) becomes its own
//! segment with the opening's material and thickness. Segments keep the material id, not a loss
//! value, so calibration can change the tables without recompiling the scene.
//!
//! A uniform grid indexes the segments so a ray only tests the walls near its path.

use glam::DVec2;
use wavemap_core::Material;
use wavemap_core::model::{Floor, FloorId, OpeningId, OpeningKind, Wall, WallId};

const EPS: f64 = 1e-9;
/// Preferred acceleration-grid cell size.
const TARGET_CELL_M: f64 = 1.0;
/// Upper bound on acceleration-grid cells (the cell size is doubled until it fits).
const MAX_GRID_CELLS: f64 = 250_000.0;

/// A straight piece of wall or an opening.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    /// First end point (m).
    pub a: DVec2,
    /// Second end point (m).
    pub b: DVec2,
    /// Material crossed by a ray passing through.
    pub material: Material,
    /// Thickness in cm.
    pub thickness_cm: f64,
    /// Wall this piece belongs to.
    pub wall: WallId,
    /// Opening this piece is, when it is not plain wall.
    pub opening: Option<OpeningId>,
}

#[derive(Debug, Clone)]
struct Grid {
    min: DVec2,
    cell_m: f64,
    cols: usize,
    rows: usize,
    cells: Vec<Vec<u32>>,
}

/// Immutable, compiled description of one floor.
#[derive(Debug, Clone)]
pub struct Scene {
    floor: FloorId,
    segments: Vec<Segment>,
    edges: Vec<DVec2>,
    min: DVec2,
    max: DVec2,
    grid: Grid,
}

impl Scene {
    /// Compiles the walls and openings of `floor`. Zero-length walls are skipped (validation
    /// reports them separately).
    pub fn compile(floor: &Floor) -> Self {
        let mut segments = Vec::new();
        let mut edges = Vec::new();
        for wall in &floor.walls {
            cut_wall(floor, wall, &mut segments, &mut edges);
        }
        edges.sort_by(|p, q| p.x.total_cmp(&q.x).then(p.y.total_cmp(&q.y)));
        edges.dedup();

        let (min, max) = bounds(&segments);
        let grid = Grid::build(&segments, min, max);
        Self {
            floor: floor.id,
            segments,
            edges,
            min,
            max,
            grid,
        }
    }

    /// Floor this scene was compiled from.
    pub fn floor(&self) -> FloorId {
        self.floor
    }

    /// All segments (wall pieces and non-open openings).
    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// Diffraction edges: wall end points and the ends of open-door gaps (no duplicates).
    pub fn edges(&self) -> &[DVec2] {
        &self.edges
    }

    /// Lower-left corner of the bounding box of the geometry.
    pub fn min(&self) -> DVec2 {
        self.min
    }

    /// Upper-right corner of the bounding box of the geometry.
    pub fn max(&self) -> DVec2 {
        self.max
    }

    /// True when the floor has no geometry at all.
    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    /// Indices of the segments that may intersect the segment `from -> to` (a superset of the
    /// real hits), sorted and without duplicates. `out` is cleared first.
    pub fn candidates(&self, from: DVec2, to: DVec2, out: &mut Vec<u32>) {
        out.clear();
        self.grid.walk(from, to, |cell| out.extend_from_slice(cell));
        out.sort_unstable();
        out.dedup();
    }
}

fn bounds(segments: &[Segment]) -> (DVec2, DVec2) {
    let mut it = segments.iter();
    let Some(first) = it.next() else {
        return (DVec2::ZERO, DVec2::ZERO);
    };
    let mut min = first.a.min(first.b);
    let mut max = first.a.max(first.b);
    for s in it {
        min = min.min(s.a.min(s.b));
        max = max.max(s.a.max(s.b));
    }
    (min, max)
}

/// Splits one wall at its openings.
fn cut_wall(floor: &Floor, wall: &Wall, segments: &mut Vec<Segment>, edges: &mut Vec<DVec2>) {
    let len = wall.length_m();
    if len < EPS {
        return;
    }
    let dir = (wall.b - wall.a) / len;
    let at = |s: f64| wall.a + dir * s;
    edges.push(wall.a);
    edges.push(wall.b);

    let mut openings: Vec<_> = floor
        .openings
        .iter()
        .filter(|o| o.wall == wall.id)
        .collect();
    openings.sort_by(|p, q| p.offset_m.total_cmp(&q.offset_m).then(p.id.cmp(&q.id)));

    let mut push = |s0: f64, s1: f64, material, thickness_cm, opening| {
        if s1 - s0 > EPS {
            segments.push(Segment {
                a: at(s0),
                b: at(s1),
                material,
                thickness_cm,
                wall: wall.id,
                opening,
            });
        }
    };

    let mut cursor = 0.0;
    for o in openings {
        let start = o.offset_m.clamp(cursor, len);
        let end = (o.offset_m + o.width_m).clamp(start, len);
        push(cursor, start, wall.material, wall.thickness_cm, None);
        if o.kind == OpeningKind::Door && o.open {
            if end - start > EPS {
                edges.push(at(start));
                edges.push(at(end));
            }
        } else {
            push(start, end, o.material, o.thickness_cm, Some(o.id));
        }
        cursor = end;
    }
    push(cursor, len, wall.material, wall.thickness_cm, None);
}

impl Grid {
    fn build(segments: &[Segment], min: DVec2, max: DVec2) -> Self {
        let ext = (max - min).max(DVec2::splat(EPS));
        let count = |c: f64| (ext.x / c).ceil().max(1.0) * (ext.y / c).ceil().max(1.0);
        let mut cell_m = TARGET_CELL_M;
        while count(cell_m) > MAX_GRID_CELLS {
            cell_m *= 2.0;
        }
        let cols = (ext.x / cell_m).ceil().max(1.0) as usize;
        let rows = (ext.y / cell_m).ceil().max(1.0) as usize;
        let mut grid = Self {
            min,
            cell_m,
            cols,
            rows,
            cells: vec![Vec::new(); cols * rows],
        };
        for (i, s) in segments.iter().enumerate() {
            let pad = DVec2::splat(1e-6);
            let (c0, r0) = grid.cell_of(s.a.min(s.b) - pad);
            let (c1, r1) = grid.cell_of(s.a.max(s.b) + pad);
            for r in r0..=r1 {
                for c in c0..=c1 {
                    grid.cells[r * cols + c].push(i as u32);
                }
            }
        }
        grid
    }

    fn cell_of(&self, p: DVec2) -> (usize, usize) {
        let c = ((p.x - self.min.x) / self.cell_m)
            .floor()
            .clamp(0.0, (self.cols - 1) as f64);
        let r = ((p.y - self.min.y) / self.cell_m)
            .floor()
            .clamp(0.0, (self.rows - 1) as f64);
        (c as usize, r as usize)
    }

    /// Clips `p0 -> p1` to the grid rectangle (Liang-Barsky).
    fn clip(&self, p0: DVec2, p1: DVec2) -> Option<(DVec2, DVec2)> {
        let d = p1 - p0;
        let max = self.min + DVec2::new(self.cols as f64, self.rows as f64) * self.cell_m;
        let (mut t0, mut t1) = (0.0f64, 1.0f64);
        for (p, q) in [
            (-d.x, p0.x - self.min.x),
            (d.x, max.x - p0.x),
            (-d.y, p0.y - self.min.y),
            (d.y, max.y - p0.y),
        ] {
            if p == 0.0 {
                if q < 0.0 {
                    return None;
                }
            } else {
                let r = q / p;
                if p < 0.0 {
                    if r > t1 {
                        return None;
                    }
                    t0 = t0.max(r);
                } else {
                    if r < t0 {
                        return None;
                    }
                    t1 = t1.min(r);
                }
            }
        }
        Some((p0 + d * t0, p0 + d * t1))
    }

    /// Calls `visit` with the segment list of every cell the segment `p0 -> p1` passes through
    /// (Amanatides-Woo traversal).
    fn walk(&self, p0: DVec2, p1: DVec2, mut visit: impl FnMut(&[u32])) {
        let Some((s, e)) = self.clip(p0, p1) else {
            return;
        };
        let d = e - s;
        let (mut cx, mut cy) = self.cell_of(s);
        let (ex, ey) = self.cell_of(e);
        let step = |v: f64| if v > 0.0 { 1isize } else { -1 };
        let (sx, sy) = (step(d.x), step(d.y));
        let mut t_max_x = if d.x == 0.0 {
            f64::INFINITY
        } else {
            (self.min.x + (cx as f64 + if d.x > 0.0 { 1.0 } else { 0.0 }) * self.cell_m - s.x) / d.x
        };
        let mut t_max_y = if d.y == 0.0 {
            f64::INFINITY
        } else {
            (self.min.y + (cy as f64 + if d.y > 0.0 { 1.0 } else { 0.0 }) * self.cell_m - s.y) / d.y
        };
        let t_dx = if d.x == 0.0 {
            f64::INFINITY
        } else {
            self.cell_m / d.x.abs()
        };
        let t_dy = if d.y == 0.0 {
            f64::INFINITY
        } else {
            self.cell_m / d.y.abs()
        };
        for _ in 0..(self.cols + self.rows + 2) {
            visit(&self.cells[cy * self.cols + cx]);
            if cx == ex && cy == ey {
                break;
            }
            if t_max_x < t_max_y {
                let n = cx as isize + sx;
                if n < 0 || n as usize >= self.cols {
                    break;
                }
                cx = n as usize;
                t_max_x += t_dx;
            } else {
                let n = cy as isize + sy;
                if n < 0 || n as usize >= self.rows {
                    break;
                }
                cy = n as usize;
                t_max_y += t_dy;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavemap_core::fixtures::apartment_2br;

    fn floor_of(prj: &wavemap_core::model::Project) -> &Floor {
        &prj.floors[0]
    }

    #[test]
    fn open_door_leaves_a_gap_and_two_edges() {
        let mut prj = apartment_2br();
        // Both doors of the apartment are closed (`open: false`): open the first one.
        let f = prj.floors[0].id;
        let door = prj.floors[0]
            .openings
            .iter()
            .find(|o| o.kind == OpeningKind::Door)
            .map(|o| o.id);
        let before = Scene::compile(floor_of(&prj));
        if let Some(id) = door {
            if let Some(o) = prj
                .floor_mut_by_id(f)
                .and_then(|fl| fl.openings.iter_mut().find(|o| o.id == id))
            {
                o.open = true;
            }
        }
        let after = Scene::compile(floor_of(&prj));
        // The closed door was a wood segment; open it and that segment disappears.
        let wood = |s: &Scene| {
            s.segments()
                .iter()
                .filter(|x| x.material == Material::Wood)
                .count()
        };
        assert_eq!(wood(&before), 2);
        assert_eq!(wood(&after), 1);
        assert!(after.edges().len() >= before.edges().len() + 2);
    }

    #[test]
    fn window_becomes_a_glass_segment() {
        let prj = apartment_2br();
        let s = Scene::compile(floor_of(&prj));
        let glass: Vec<_> = s
            .segments()
            .iter()
            .filter(|x| x.material == Material::Glass)
            .collect();
        assert_eq!(glass.len(), 1);
        assert!((glass[0].a.distance(glass[0].b) - 1.5).abs() < 1e-9);
        assert!(glass[0].opening.is_some());
    }

    #[test]
    fn candidates_contain_every_real_hit() {
        let prj = apartment_2br();
        let s = Scene::compile(floor_of(&prj));
        let mut out = Vec::new();
        s.candidates(DVec2::new(3.0, 4.0), DVec2::new(8.0, 2.0), &mut out);
        // The ray crosses the x = 6 wall: that segment must be a candidate.
        let hit = s.segments().iter().position(|g| {
            g.a.x == 6.0 && g.b.x == 6.0 && g.a.y.min(g.b.y) <= 3.0 && g.a.y.max(g.b.y) >= 3.0
        });
        let hit = hit.expect("fixture has a wall at x = 6 covering y = 3");
        assert!(out.contains(&(hit as u32)));
    }

    #[test]
    fn rays_outside_the_grid_have_no_candidates() {
        let prj = apartment_2br();
        let s = Scene::compile(floor_of(&prj));
        let mut out = vec![1];
        s.candidates(DVec2::new(-5.0, -5.0), DVec2::new(-1.0, -1.0), &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn empty_floor_compiles() {
        let mut prj = wavemap_core::model::Project::new("e");
        let f = prj.add_floor("f", 0.0, Material::Brick).expect("floor");
        let s = Scene::compile(prj.floor(f).expect("floor"));
        assert!(s.is_empty());
        let mut out = Vec::new();
        s.candidates(DVec2::ZERO, DVec2::ONE, &mut out);
    }
}
