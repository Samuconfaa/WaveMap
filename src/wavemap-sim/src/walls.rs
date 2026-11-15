//! Transmission loss of the walls crossed by a straight ray.
//!
//! `L = a[material, band] · thickness_cm / max(|cos θ|, 0.2)` per crossing, where `θ` is the
//! angle between the ray and the wall normal (a slanted ray travels a longer path inside the
//! material; the 0.2 floor, a factor of at most 5, avoids absurd values at grazing angles).

use glam::DVec2;
use wavemap_core::Material;

use crate::scene::{Scene, Segment};

/// Smallest `|cos θ|` used in the loss formula.
pub const MIN_COS: f64 = 0.2;
/// Crossings closer than this to either end of the ray (m) are ignored: a receiver standing on
/// a wall, or a router mounted on one, is not "behind" it.
const END_TOLERANCE_M: f64 = 1e-6;

/// Loss of one crossing.
pub fn crossing_loss_db(db_per_cm: f64, thickness_cm: f64, cos_theta: f64) -> f64 {
    db_per_cm * thickness_cm / cos_theta.abs().max(MIN_COS)
}

fn cross(a: DVec2, b: DVec2) -> f64 {
    a.x * b.y - a.y * b.x
}

/// `|cos θ|` of the ray `from -> to` against `seg` when they cross, otherwise `None`. Parallel
/// and collinear rays never cross. The segment is half-open (`[a, b)`) so a ray passing exactly
/// through the joint of two pieces of the same wall is counted once.
pub fn crossing_cos(seg: &Segment, from: DVec2, to: DVec2) -> Option<f64> {
    let d = to - from;
    let e = seg.b - seg.a;
    let (dl, el) = (d.length(), e.length());
    if dl < END_TOLERANCE_M || el < 1e-12 {
        return None;
    }
    let denom = cross(d, e);
    let sin = denom.abs() / (dl * el);
    if sin < 1e-9 {
        return None;
    }
    let w = seg.a - from;
    let t = cross(w, e) / denom;
    let u = cross(w, d) / denom;
    let end = END_TOLERANCE_M / dl;
    if t > end && t < 1.0 - end && (-1e-9..1.0 - 1e-9).contains(&u) {
        Some(sin)
    } else {
        None
    }
}

/// Total transmission loss (dB) of the walls between `from` and `to`. `db_per_cm` gives the
/// attenuation of a material for the band being simulated.
pub fn wall_loss_db(
    scene: &Scene,
    from: DVec2,
    to: DVec2,
    db_per_cm: impl Fn(Material) -> f64,
) -> f64 {
    let mut candidates = Vec::with_capacity(16);
    scene.candidates(from, to, &mut candidates);
    candidates
        .iter()
        .filter_map(|&i| {
            let seg = &scene.segments()[i as usize];
            crossing_cos(seg, from, to)
                .map(|cos| crossing_loss_db(db_per_cm(seg.material), seg.thickness_cm, cos))
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavemap_core::model::{Project, WallId};

    fn seg(a: (f64, f64), b: (f64, f64)) -> Segment {
        Segment {
            a: DVec2::new(a.0, a.1),
            b: DVec2::new(b.0, b.1),
            material: Material::Drywall,
            thickness_cm: 10.0,
            wall: WallId(1),
            opening: None,
        }
    }

    #[test]
    fn t10_normal_incidence_is_thickness_times_attenuation() {
        assert!((crossing_loss_db(0.30, 10.0, 1.0) - 3.0).abs() < 1e-12);
        let s = seg((2.5, -5.0), (2.5, 5.0));
        let cos = crossing_cos(&s, DVec2::ZERO, DVec2::new(5.0, 0.0)).expect("crosses");
        assert!((cos - 1.0).abs() < 1e-12);
    }

    #[test]
    fn oblique_incidence_lengthens_the_path() {
        // 60 degrees from the normal -> cos = 0.5 -> twice the loss.
        let s = seg((2.5, -50.0), (2.5, 50.0));
        let to = DVec2::new(5.0, 5.0 * 60f64.to_radians().tan());
        let cos = crossing_cos(&s, DVec2::ZERO, to).expect("crosses");
        assert!((cos - 0.5).abs() < 1e-9);
        assert!((crossing_loss_db(0.30, 10.0, cos) - 6.0).abs() < 1e-9);
    }

    #[test]
    fn t11_grazing_ray_is_limited_to_a_factor_of_five() {
        assert!((crossing_loss_db(0.30, 10.0, 0.01) - 15.0).abs() < 1e-12);
        assert!((crossing_loss_db(0.30, 10.0, 0.0) - 15.0).abs() < 1e-12);
        // Real geometry: a ray 3 degrees off the wall direction crosses with cos ~ 0.052.
        let s = seg((2.5, -50.0), (2.5, 50.0));
        let to = DVec2::new(5.0, 5.0 * 87f64.to_radians().tan());
        let cos = crossing_cos(&s, DVec2::ZERO, to);
        let cos = cos.expect("crosses");
        assert!(cos < MIN_COS);
        assert!((crossing_loss_db(0.30, 10.0, cos) - 15.0).abs() < 1e-12);
    }

    #[test]
    fn parallel_and_end_touching_rays_do_not_cross() {
        let s = seg((2.5, -5.0), (2.5, 5.0));
        assert!(crossing_cos(&s, DVec2::new(2.5, -4.0), DVec2::new(2.5, 4.0)).is_none());
        assert!(
            crossing_cos(&s, DVec2::ZERO, DVec2::new(2.5, 0.0)).is_none(),
            "receiver on the wall"
        );
        assert!(
            crossing_cos(&s, DVec2::new(2.5, 0.0), DVec2::new(5.0, 0.0)).is_none(),
            "source on the wall"
        );
        assert!(
            crossing_cos(&s, DVec2::new(0.0, 6.0), DVec2::new(5.0, 6.0)).is_none(),
            "beyond the end"
        );
    }

    #[test]
    fn joint_of_two_pieces_counts_once() {
        let first = seg((2.5, -5.0), (2.5, 0.0));
        let second = seg((2.5, 0.0), (2.5, 5.0));
        let from = DVec2::new(0.0, 0.0);
        let to = DVec2::new(5.0, 0.0);
        let n = [&first, &second]
            .iter()
            .filter(|s| crossing_cos(s, from, to).is_some())
            .count();
        assert_eq!(n, 1);
    }

    #[test]
    fn wall_loss_over_a_scene_sums_every_crossing() {
        let mut prj = Project::new("w");
        let f = prj.add_floor("f", 0.0, Material::Brick).expect("floor");
        for x in [2.0, 4.0] {
            prj.add_wall(
                f,
                DVec2::new(x, -5.0),
                DVec2::new(x, 5.0),
                Material::Drywall,
                10.0,
            )
            .expect("wall");
        }
        let scene = Scene::compile(prj.floor(f).expect("floor"));
        let loss = wall_loss_db(&scene, DVec2::new(0.0, 0.0), DVec2::new(6.0, 0.0), |_| 0.3);
        assert!((loss - 6.0).abs() < 1e-9);
        let none = wall_loss_db(&scene, DVec2::new(0.0, 0.0), DVec2::new(1.5, 0.0), |_| 0.3);
        assert_eq!(none, 0.0);
    }
}
