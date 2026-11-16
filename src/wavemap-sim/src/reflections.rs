//! Specular reflections by the image method, up to order 2.
//!
//! The mirror image of the router across the line of a wall segment is the point the reflected
//! ray seems to come from. For a receiver the path is validated backwards: the straight line
//! `rx -> image` must cross the reflecting segment, and that crossing is the reflection point.
//! For order 2 the image of the first image across a second segment is used, and the line
//! `P2 -> image1` must cross the first segment (Kouyoumjian-Pathak do not apply here; this is
//! plain geometrical optics, see e.g. ITU-R P.2040 for the reflection geometry).
//!
//! Images depend only on the router and the scene, so [`ImageSet`] is built once per router and
//! reused for every receiver. Paths are returned in a fixed order (order 1 by segment index, then
//! order 2 by index pair) so sums over them are deterministic.
//!
//! Simplifications (see `docs/architecture.md`): the reflection loss is a flat dB value per
//! material; a window or closed door reflects with the opening's material; an open-door gap does
//! not reflect; a reflection exactly on a segment end is decided by the half-open rule `[a, b)`.

use glam::DVec2;
use wavemap_core::Material;

use crate::scene::{Scene, Segment};

/// Largest number of vertices of a path (source, up to 4 inner points, receiver): room for
/// three diffractions.
pub const MAX_VERTICES: usize = 6;
/// Highest reflection order supported.
pub const MAX_ORDER: u8 = 2;
/// Points closer than this to a segment line are "on the line" (m).
const ON_LINE_M: f64 = 1e-6;
/// Intersections closer than this to either end of a leg are ignored (m).
const END_TOLERANCE_M: f64 = 1e-6;

/// What produced a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathKind {
    /// Specular reflections, `n` of them (1 or 2).
    Reflection(u8),
    /// Diffractions, `n` of them (1 to 3), see [`crate::diffraction`].
    Diffraction(u8),
}

/// A polyline from the router to the receiver, with the losses that are not distance or walls.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Path {
    /// Kind of path.
    pub kind: PathKind,
    vertices: [DVec2; MAX_VERTICES],
    len: u8,
    /// Sum of the reflection or diffraction losses along the path (dB).
    pub extra_loss_db: f64,
    /// Wall loss of all legs (dB) when the search already computed it, summed leg by leg
    /// from the router; `None` when the caller must compute it.
    pub walls_db: Option<f64>,
}

impl Path {
    pub(crate) fn new(kind: PathKind, points: &[DVec2], extra_loss_db: f64) -> Self {
        let mut vertices = [DVec2::ZERO; MAX_VERTICES];
        let n = points.len().min(MAX_VERTICES);
        vertices[..n].copy_from_slice(&points[..n]);
        Self {
            kind,
            vertices,
            len: n as u8,
            extra_loss_db,
            walls_db: None,
        }
    }

    /// A path whose wall loss is already known.
    pub(crate) fn with_walls(
        kind: PathKind,
        points: &[DVec2],
        extra_loss_db: f64,
        walls_db: f64,
    ) -> Self {
        Self {
            walls_db: Some(walls_db),
            ..Self::new(kind, points, extra_loss_db)
        }
    }

    /// Vertices from the router to the receiver.
    pub fn points(&self) -> &[DVec2] {
        &self.vertices[..usize::from(self.len)]
    }

    /// Straight legs `(from, to)` of the path.
    pub fn legs(&self) -> impl Iterator<Item = (DVec2, DVec2)> + '_ {
        self.points().windows(2).map(|w| (w[0], w[1]))
    }

    /// Total length of the path (m).
    pub fn length_m(&self) -> f64 {
        self.legs().map(|(a, b)| a.distance(b)).sum()
    }
}

#[derive(Debug, Clone, Copy)]
struct Image {
    /// Segment indices in order of reflection (first reflection first).
    seq: [u32; 2],
    order: u8,
    pos: DVec2,
}

/// Mirror images of one router, up to the requested order.
#[derive(Debug, Clone)]
pub struct ImageSet {
    source: DVec2,
    images: Vec<Image>,
}

fn cross(a: DVec2, b: DVec2) -> f64 {
    a.x * b.y - a.y * b.x
}

/// Signed distance of `p` from the line of `seg` (positive on the left of `a -> b`).
fn signed_distance(seg: &Segment, p: DVec2) -> f64 {
    let e = seg.b - seg.a;
    cross(e, p - seg.a) / e.length()
}

/// Mirror image of `p` across the line of `seg`.
fn mirror(seg: &Segment, p: DVec2) -> DVec2 {
    let e = (seg.b - seg.a).normalize();
    let w = p - seg.a;
    let along = e * w.dot(e);
    seg.a + 2.0 * along - w
}

/// Point where the line `from -> to` crosses `seg`, if it does. The segment is half-open
/// (`[a, b)`); crossings at the very ends of the leg are ignored.
fn hit(seg: &Segment, from: DVec2, to: DVec2) -> Option<DVec2> {
    let d = to - from;
    let e = seg.b - seg.a;
    let (dl, el) = (d.length(), e.length());
    if dl < END_TOLERANCE_M || el < 1e-12 {
        return None;
    }
    let denom = cross(d, e);
    if denom.abs() / (dl * el) < 1e-9 {
        return None;
    }
    let w = seg.a - from;
    let t = cross(w, e) / denom;
    let u = cross(w, d) / denom;
    let end = END_TOLERANCE_M / dl;
    (t > end && t < 1.0 - end && (-1e-9..1.0 - 1e-9).contains(&u)).then(|| from + d * t)
}

/// True when both segments lie on the same infinite line.
fn collinear(p: &Segment, q: &Segment) -> bool {
    signed_distance(p, q.a).abs() < ON_LINE_M && signed_distance(p, q.b).abs() < ON_LINE_M
}

/// True when some point of `target` may be reached by a ray from `apex` that first crosses
/// `through`: the segment meets the region beyond the line of `through` inside the angle that
/// `through` spans from `apex`. Every valid order-2 reflection point lies there (its first leg
/// back towards the first image crosses the first segment), so images whose second segment
/// fails this test can never give a path. Conservative by [`ON_LINE_M`].
fn in_beam(apex: DVec2, through: &Segment, target: &Segment) -> bool {
    let (p, q) = (through.a - apex, through.b - apex);
    let span = cross(p, q);
    if span.abs() < 1e-12 {
        return true;
    }
    // Half-planes `f(x) >= 0`, with `f` scaled to metres so the tolerance is a distance.
    let s = span.signum();
    let (pl, ql) = (p.length(), q.length());
    let e = q - p;
    let el = e.length();
    let half = |x: DVec2| -> [f64; 3] {
        let r = x - apex;
        [
            // On the side of `b` of the line apex -> a.
            s * cross(p, r) / pl,
            // On the side of `a` of the line apex -> b.
            s * cross(r, q) / ql,
            // Beyond the line of `through`, on the side away from the apex.
            -s * cross(e, r - p) / el,
        ]
    };
    let (fa, fb) = (half(target.a), half(target.b));
    // Clip the parameter interval [0, 1] of `target` against each half-plane.
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    for k in 0..3 {
        let (a, b) = (fa[k] + ON_LINE_M, fb[k] + ON_LINE_M);
        if a < 0.0 && b < 0.0 {
            return false;
        }
        if a < 0.0 {
            lo = lo.max(a / (a - b));
        } else if b < 0.0 {
            hi = hi.min(a / (a - b));
        }
    }
    lo <= hi
}

impl ImageSet {
    /// Builds the images of `source` for reflection orders `1..=order` (clamped to
    /// [`MAX_ORDER`]). Order 0 gives an empty set.
    pub fn build(scene: &Scene, source: DVec2, order: u8) -> Self {
        let order = order.min(MAX_ORDER);
        let segs = scene.segments();
        let mut images = Vec::new();
        if order >= 1 {
            for (i, s) in segs.iter().enumerate() {
                if signed_distance(s, source).abs() > ON_LINE_M {
                    images.push(Image {
                        seq: [i as u32, 0],
                        order: 1,
                        pos: mirror(s, source),
                    });
                }
            }
        }
        if order >= 2 {
            let first: Vec<Image> = images.clone();
            for im in first {
                let i = im.seq[0] as usize;
                for (j, sj) in segs.iter().enumerate() {
                    if j == i
                        || collinear(&segs[i], sj)
                        || signed_distance(sj, im.pos).abs() <= ON_LINE_M
                        || !in_beam(im.pos, &segs[i], sj)
                    {
                        continue;
                    }
                    images.push(Image {
                        seq: [im.seq[0], j as u32],
                        order: 2,
                        pos: mirror(sj, im.pos),
                    });
                }
            }
        }
        Self { source, images }
    }

    /// Number of images (all orders).
    pub fn len(&self) -> usize {
        self.images.len()
    }

    /// True when there are no images (order 0 or no usable segments).
    pub fn is_empty(&self) -> bool {
        self.images.is_empty()
    }

    /// Valid reflected paths from the source to `rx`, appended to `out` in a fixed order.
    /// `reflection_db` gives the loss of one reflection on a material.
    pub fn paths_to(
        &self,
        scene: &Scene,
        rx: DVec2,
        reflection_db: impl Fn(Material) -> f64,
        out: &mut Vec<Path>,
    ) {
        let segs = scene.segments();
        for im in &self.images {
            let s1 = &segs[im.seq[0] as usize];
            if im.order == 1 {
                if let Some(p) = hit(s1, rx, im.pos) {
                    let loss = reflection_db(s1.material);
                    out.push(Path::new(
                        PathKind::Reflection(1),
                        &[self.source, p, rx],
                        loss,
                    ));
                }
            } else {
                let s2 = &segs[im.seq[1] as usize];
                let Some(p2) = hit(s2, rx, im.pos) else {
                    continue;
                };
                // The first image is the one the second reflection "sees": mirror back.
                let image1 = mirror(s2, im.pos);
                let Some(p1) = hit(s1, p2, image1) else {
                    continue;
                };
                let loss = reflection_db(s1.material) + reflection_db(s2.material);
                out.push(Path::new(
                    PathKind::Reflection(2),
                    &[self.source, p1, p2, rx],
                    loss,
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavemap_core::model::{Project, WallId};

    fn v(x: f64, y: f64) -> DVec2 {
        DVec2::new(x, y)
    }

    fn seg(a: DVec2, b: DVec2) -> Segment {
        Segment {
            a,
            b,
            material: Material::Brick,
            thickness_cm: 12.0,
            wall: WallId(1),
            opening: None,
        }
    }

    #[test]
    fn mirror_across_horizontal_and_vertical_lines() {
        let h = seg(v(0.0, 0.0), v(10.0, 0.0));
        assert!(mirror(&h, v(3.0, 2.0)).distance(v(3.0, -2.0)) < 1e-12);
        let w = seg(v(5.0, -3.0), v(5.0, 3.0));
        assert!(mirror(&w, v(3.0, 1.0)).distance(v(7.0, 1.0)) < 1e-12);
    }

    #[test]
    fn hit_respects_segment_extent_and_ray_length() {
        let s = seg(v(0.0, 0.0), v(4.0, 0.0));
        assert!(hit(&s, v(1.0, 1.0), v(1.0, -1.0)).is_some());
        assert!(hit(&s, v(5.0, 1.0), v(5.0, -1.0)).is_none());
        assert!(hit(&s, v(1.0, 1.0), v(1.0, 0.5)).is_none());
        assert!(hit(&s, v(0.0, 1.0), v(4.0, 1.0)).is_none());
    }

    #[test]
    fn beam_contains_what_lies_beyond_the_segment_inside_its_angle() {
        // Apex below the x axis, segment [-1, 1] on the axis: the beam opens upwards.
        let apex = v(0.0, -1.0);
        let through = seg(v(-1.0, 0.0), v(1.0, 0.0));
        assert!(in_beam(apex, &through, &seg(v(-0.5, 2.0), v(0.5, 2.0))));
        // Wide target crossing the whole beam, ends outside it.
        assert!(in_beam(apex, &through, &seg(v(-9.0, 1.0), v(9.0, 1.0))));
        // Outside the angle (to the right of the line apex -> (1, 0) at height 2: x > 3).
        assert!(!in_beam(apex, &through, &seg(v(3.5, 2.0), v(5.0, 2.0))));
        // On the apex side of the segment line.
        assert!(!in_beam(apex, &through, &seg(v(-0.5, -0.5), v(0.5, -0.5))));
        // Same answers with the segment reversed.
        let rev = seg(v(1.0, 0.0), v(-1.0, 0.0));
        assert!(in_beam(apex, &rev, &seg(v(-0.5, 2.0), v(0.5, 2.0))));
        assert!(!in_beam(apex, &rev, &seg(v(3.5, 2.0), v(5.0, 2.0))));
    }

    #[test]
    fn order_zero_has_no_images() {
        let mut prj = Project::new("p");
        let f = prj
            .add_floor("f", 0.0, Material::ReinforcedConcrete)
            .expect("floor");
        prj.add_wall(f, v(0.0, 0.0), v(4.0, 0.0), Material::Brick, 12.0)
            .expect("wall");
        let scene = Scene::compile(prj.floor(f).expect("floor"));
        assert!(ImageSet::build(&scene, v(1.0, 1.0), 0).is_empty());
        assert_eq!(ImageSet::build(&scene, v(1.0, 1.0), 1).len(), 1);
    }
}
