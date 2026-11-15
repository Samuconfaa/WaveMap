//! 2D geometric predicates (metres, `f64`).
//!
//! All "equality" decisions use the project tolerance [`TOL_M`] (1 cm).

use glam::DVec2;

/// Geometric tolerance: points closer than this are the same point (1 cm).
pub const TOL_M: f64 = 0.01;

/// Twice the signed area of triangle `a, b, c`: positive if `c` is left of `a -> b`
/// (counter-clockwise turn), negative if right, zero if collinear.
pub fn ccw(a: DVec2, b: DVec2, c: DVec2) -> f64 {
    (b - a).perp_dot(c - a)
}

/// `true` if the two points are within `tol_m` of each other.
pub fn points_approx_eq(a: DVec2, b: DVec2, tol_m: f64) -> bool {
    a.distance_squared(b) <= tol_m * tol_m
}

/// Parameter `t` (not clamped) of the orthogonal projection of `p` on the line `a + t (b - a)`.
/// Returns 0 for a degenerate segment.
pub fn project_param(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 == 0.0 {
        0.0
    } else {
        (p - a).dot(ab) / len2
    }
}

/// Distance from point `p` to segment `a-b` (to `a` if the segment is degenerate).
pub fn point_segment_distance(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let t = project_param(p, a, b).clamp(0.0, 1.0);
    p.distance(a + (b - a) * t)
}

/// Unit normal of `a -> b` rotated 90° counter-clockwise; `None` for a degenerate segment.
pub fn segment_normal(a: DVec2, b: DVec2) -> Option<DVec2> {
    (b - a).perp().try_normalize()
}

/// Result of intersecting two segments.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SegmentIntersection {
    /// Segments do not meet (beyond the tolerance).
    None,
    /// Segments meet at a single point.
    Point(DVec2),
    /// Segments are collinear and share a stretch from the first to the second point.
    Overlap(DVec2, DVec2),
}

/// Intersects segments `p-p2` and `q-q2`, treating ends closer than [`TOL_M`] as touching.
pub fn segment_intersection(p: DVec2, p2: DVec2, q: DVec2, q2: DVec2) -> SegmentIntersection {
    let r = p2 - p;
    let s = q2 - q;
    let (len_r, len_s) = (r.length(), s.length());
    if len_r <= TOL_M || len_s <= TOL_M {
        return degenerate_intersection(p, p2, q, q2);
    }
    let denom = r.perp_dot(s);
    // sin of the angle between the segments below 1e-9: treat as parallel.
    if denom.abs() <= 1.0e-9 * len_r * len_s {
        return parallel_intersection(p, p2, q, q2);
    }
    let qp = q - p;
    let t = qp.perp_dot(s) / denom;
    let u = qp.perp_dot(r) / denom;
    let (eps_t, eps_u) = (TOL_M / len_r, TOL_M / len_s);
    if t < -eps_t || t > 1.0 + eps_t || u < -eps_u || u > 1.0 + eps_u {
        return SegmentIntersection::None;
    }
    SegmentIntersection::Point(p + r * t.clamp(0.0, 1.0))
}

/// One of the segments is a point (shorter than the tolerance).
fn degenerate_intersection(p: DVec2, p2: DVec2, q: DVec2, q2: DVec2) -> SegmentIntersection {
    if p.distance(p2) <= TOL_M {
        if point_segment_distance(p, q, q2) <= TOL_M {
            return SegmentIntersection::Point(p);
        }
    } else if point_segment_distance(q, p, p2) <= TOL_M {
        return SegmentIntersection::Point(q);
    }
    SegmentIntersection::None
}

fn parallel_intersection(p: DVec2, p2: DVec2, q: DVec2, q2: DVec2) -> SegmentIntersection {
    // Parallel but not on the same line.
    if point_line_distance(q, p, p2) > TOL_M && point_line_distance(q2, p, p2) > TOL_M {
        return SegmentIntersection::None;
    }
    // Collinear: compare the projections on `p -> p2`.
    let (tq, tq2) = (project_param(q, p, p2), project_param(q2, p, p2));
    let (lo, hi) = (tq.min(tq2).max(0.0), tq.max(tq2).min(1.0));
    let len = p.distance(p2);
    if lo * len > hi * len + TOL_M {
        return SegmentIntersection::None;
    }
    let (a, b) = (p + (p2 - p) * lo, p + (p2 - p) * hi.max(lo));
    if points_approx_eq(a, b, TOL_M) {
        SegmentIntersection::Point(a)
    } else {
        SegmentIntersection::Overlap(a, b)
    }
}

/// Distance from `p` to the infinite line through `a` and `b`.
pub fn point_line_distance(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let len = a.distance(b);
    if len == 0.0 {
        p.distance(a)
    } else {
        ccw(a, b, p).abs() / len
    }
}

/// Signed area of a simple polygon (positive if counter-clockwise).
pub fn polygon_signed_area(poly: &[DVec2]) -> f64 {
    let n = poly.len();
    (0..n)
        .map(|i| poly[i].perp_dot(poly[(i + 1) % n]))
        .sum::<f64>()
        * 0.5
}

/// Even-odd point-in-polygon test. Points on the boundary may go either way.
pub fn point_in_polygon(p: DVec2, poly: &[DVec2]) -> bool {
    let n = poly.len();
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (a.y > p.y) != (b.y > p.y) {
            let x_at = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
            if p.x < x_at {
                inside = !inside;
            }
        }
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn v(x: f64, y: f64) -> DVec2 {
        DVec2::new(x, y)
    }

    #[test]
    fn ccw_sign() {
        assert!(ccw(v(0.0, 0.0), v(1.0, 0.0), v(0.0, 1.0)) > 0.0);
        assert!(ccw(v(0.0, 0.0), v(1.0, 0.0), v(0.0, -1.0)) < 0.0);
        assert_eq!(ccw(v(0.0, 0.0), v(1.0, 1.0), v(2.0, 2.0)), 0.0);
    }

    #[test]
    fn distance_to_segment_cases() {
        let (a, b) = (v(0.0, 0.0), v(4.0, 0.0));
        assert_eq!(point_segment_distance(v(2.0, 3.0), a, b), 3.0);
        assert_eq!(point_segment_distance(v(-3.0, 4.0), a, b), 5.0); // beyond end a
        assert_eq!(point_segment_distance(v(1.0, 1.0), a, a), 2.0_f64.sqrt()); // degenerate
    }

    #[test]
    fn crossing_touching_and_disjoint() {
        let x = segment_intersection(v(0.0, 0.0), v(2.0, 2.0), v(0.0, 2.0), v(2.0, 0.0));
        assert_eq!(x, SegmentIntersection::Point(v(1.0, 1.0)));
        // T-junction: end of q on the interior of p.
        let t = segment_intersection(v(0.0, 0.0), v(4.0, 0.0), v(2.0, 0.0), v(2.0, 3.0));
        assert_eq!(t, SegmentIntersection::Point(v(2.0, 0.0)));
        // End within 1 cm of the other segment still touches.
        let near = segment_intersection(v(0.0, 0.0), v(4.0, 0.0), v(2.0, 0.005), v(2.0, 3.0));
        assert!(matches!(near, SegmentIntersection::Point(_)));
        let far = segment_intersection(v(0.0, 0.0), v(4.0, 0.0), v(2.0, 0.05), v(2.0, 3.0));
        assert_eq!(far, SegmentIntersection::None);
    }

    #[test]
    fn parallel_and_collinear() {
        let par = segment_intersection(v(0.0, 0.0), v(4.0, 0.0), v(0.0, 1.0), v(4.0, 1.0));
        assert_eq!(par, SegmentIntersection::None);
        let ov = segment_intersection(v(0.0, 0.0), v(4.0, 0.0), v(2.0, 0.0), v(6.0, 0.0));
        assert_eq!(ov, SegmentIntersection::Overlap(v(2.0, 0.0), v(4.0, 0.0)));
        let touch = segment_intersection(v(0.0, 0.0), v(2.0, 0.0), v(2.0, 0.0), v(5.0, 0.0));
        assert_eq!(touch, SegmentIntersection::Point(v(2.0, 0.0)));
        let gap = segment_intersection(v(0.0, 0.0), v(2.0, 0.0), v(3.0, 0.0), v(5.0, 0.0));
        assert_eq!(gap, SegmentIntersection::None);
    }

    #[test]
    fn polygon_area_and_containment() {
        let sq = [v(0.0, 0.0), v(2.0, 0.0), v(2.0, 2.0), v(0.0, 2.0)];
        assert_eq!(polygon_signed_area(&sq), 4.0);
        let cw: Vec<_> = sq.iter().rev().copied().collect();
        assert_eq!(polygon_signed_area(&cw), -4.0);
        assert!(point_in_polygon(v(1.0, 1.0), &sq));
        assert!(!point_in_polygon(v(3.0, 1.0), &sq));
    }

    #[test]
    fn normal_is_unit_and_perpendicular() {
        let n = segment_normal(v(0.0, 0.0), v(3.0, 0.0)).unwrap();
        assert_eq!(n, v(0.0, 1.0));
        assert!(segment_normal(v(1.0, 1.0), v(1.0, 1.0)).is_none());
    }

    fn coord() -> impl Strategy<Value = f64> {
        -50.0..50.0f64
    }
    fn pt() -> impl Strategy<Value = DVec2> {
        (coord(), coord()).prop_map(|(x, y)| DVec2::new(x, y))
    }

    proptest! {
        /// E16: distance is non-negative, symmetric under segment reversal, and never larger
        /// than the distance to either end point.
        #[test]
        fn e16_distance_properties(p in pt(), a in pt(), b in pt()) {
            let d = point_segment_distance(p, a, b);
            prop_assert!(d >= 0.0);
            prop_assert!((d - point_segment_distance(p, b, a)).abs() < 1e-9);
            prop_assert!(d <= p.distance(a) + 1e-9 && d <= p.distance(b) + 1e-9);
        }

        /// E16: an intersection point lies on both segments (within tolerance) and the
        /// operation is symmetric in its arguments.
        #[test]
        fn e16_intersection_point_lies_on_both(p in pt(), p2 in pt(), q in pt(), q2 in pt()) {
            let r1 = segment_intersection(p, p2, q, q2);
            let r2 = segment_intersection(q, q2, p, p2);
            match r1 {
                SegmentIntersection::Point(x) => {
                    prop_assert!(point_segment_distance(x, p, p2) <= 2.0 * TOL_M);
                    prop_assert!(point_segment_distance(x, q, q2) <= 2.0 * TOL_M);
                }
                SegmentIntersection::Overlap(a, b) => {
                    prop_assert!(point_segment_distance(a, q, q2) <= 2.0 * TOL_M);
                    prop_assert!(point_segment_distance(b, p, p2) <= 2.0 * TOL_M);
                }
                SegmentIntersection::None => {}
            }
            // Same hit/miss decision regardless of argument order (away from the 1 cm boundary).
            let hit1 = r1 != SegmentIntersection::None;
            let hit2 = r2 != SegmentIntersection::None;
            let clear = [point_segment_distance(p, q, q2), point_segment_distance(p2, q, q2),
                         point_segment_distance(q, p, p2), point_segment_distance(q2, p, p2)]
                .iter().all(|d| (d - TOL_M).abs() > 1e-3);
            if clear && p.distance(p2) > 0.1 && q.distance(q2) > 0.1 {
                prop_assert_eq!(hit1, hit2);
            }
        }

        /// E16: a segment always intersects itself.
        #[test]
        fn e16_segment_meets_itself(p in pt(), p2 in pt()) {
            prop_assume!(p.distance(p2) > 0.1);
            prop_assert!(segment_intersection(p, p2, p, p2) != SegmentIntersection::None);
        }
    }
}
