//! Diffraction by the Uniform Theory of Diffraction (UTD), with multiple diffraction.
//!
//! Sources: R. G. Kouyoumjian and P. H. Pathak, "A uniform geometrical theory of diffraction
//! for an edge in a perfectly conducting surface", Proc. IEEE 62(11), 1974 (diffraction
//! coefficient and transition function); ITU-R P.2040 for the use of the wedge model in
//! building propagation. The implementation is original and works in 2D (incidence normal to
//! the edge, `beta0 = pi/2`).
//!
//! A path `router -> wedge_1 -> ... -> wedge_D -> receiver` is valid at a wedge when the
//! incoming and the outgoing directions both lie in the exterior sector of that wedge. Legs may
//! cross walls (they pay the normal transmission loss, added by the caller). The loss of one
//! edge relative to free space over the whole path length is
//! `|D|^2 (S + s) / (S s)`, where `S` is the path length travelled before the edge and `s` the
//! length of the next leg, so successive edges telescope into one spherical spreading factor.
//!
//! Simplifications (see `docs/architecture.md`):
//! * the faces are perfectly conducting and infinitely thin; soft and hard polarisations are
//!   averaged in power, which leaves `|D|^2 = (|S1|^2 + |S2|^2) / (8 pi n^2 k)` where `S1` and
//!   `S2` are the sums of the cotangent terms for `phi - phi'` and `phi + phi'`;
//! * for more than one edge the incident wave on edge `i` is taken as a spherical wave that
//!   started at the router (`S` = cumulative path length), a heuristic common in ray tracers;
//! * the loss of an edge is never negative (a diffracted ray is not stronger than free space);
//! * there are no mixed reflection + diffraction paths.

use std::f64::consts::{PI, TAU};

use glam::DVec2;

use crate::reflections::{MAX_VERTICES, Path, PathKind};
use crate::scene::{Scene, Wedge};

/// Highest diffraction order supported (limited by [`MAX_VERTICES`]).
pub const MAX_DIFFRACTION_ORDER: u8 = 3;
/// Speed of light (m/s).
const C_M_S: f64 = 299_792_458.0;
/// Below this `|eps / 2n|` the limit form at the shadow / reflection boundary is used.
const BOUNDARY_EPS: f64 = 1e-9;

/// Minimal complex number, enough for the transition function.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Cx {
    re: f64,
    im: f64,
}

impl Cx {
    const ZERO: Cx = Cx { re: 0.0, im: 0.0 };

    fn new(re: f64, im: f64) -> Self {
        Self { re, im }
    }

    fn polar(r: f64, theta: f64) -> Self {
        Self::new(r * theta.cos(), r * theta.sin())
    }

    fn add(self, o: Cx) -> Cx {
        Cx::new(self.re + o.re, self.im + o.im)
    }

    fn sub(self, o: Cx) -> Cx {
        Cx::new(self.re - o.re, self.im - o.im)
    }

    fn mul(self, o: Cx) -> Cx {
        Cx::new(
            self.re * o.re - self.im * o.im,
            self.re * o.im + self.im * o.re,
        )
    }

    fn scale(self, k: f64) -> Cx {
        Cx::new(self.re * k, self.im * k)
    }

    fn abs2(self) -> f64 {
        self.re * self.re + self.im * self.im
    }
}

/// Transition function `F(X) = 2 j sqrt(X) e^{jX} int_{sqrt X}^{inf} e^{-j t^2} dt`.
///
/// Piecewise closed form: for `X < 12` the Fresnel integral from its power series (exact to
/// machine precision, no tables), above that the asymptotic expansion
/// `F ~ sum_m (-1)^m (2m-1)!! / (2 j X)^m`. `F(0) = 0` and `F(inf) = 1`.
pub fn transition(x: f64) -> (f64, f64) {
    let f = transition_cx(x);
    (f.re, f.im)
}

fn transition_cx(x: f64) -> Cx {
    if x <= 0.0 {
        return Cx::ZERO;
    }
    if x >= 12.0 {
        // Asymptotic series, stopped at its smallest term.
        let step = Cx::new(0.0, 0.5 / x); // j / (2 X)
        let mut term = Cx::new(1.0, 0.0);
        let mut sum = term;
        for m in 1..=12u32 {
            let next = term.mul(step).scale(f64::from(2 * m - 1));
            if next.abs2() >= term.abs2() {
                break;
            }
            term = next;
            sum = sum.add(term);
        }
        return sum;
    }
    // int_0^{sqrt X} e^{-j t^2} dt = sqrt(X) sum_n (-j X)^n / (n! (2n+1))
    let mut term = Cx::new(1.0, 0.0);
    let mut series = term;
    for n in 1..200u32 {
        // term *= (-j X) / n
        term = Cx::new(term.im * x, -term.re * x).scale(1.0 / f64::from(n));
        let add = term.scale(1.0 / f64::from(2 * n + 1));
        series = series.add(add);
        if add.abs2() < 1e-36 {
            break;
        }
    }
    let sqrt_x = x.sqrt();
    let integral = series.scale(sqrt_x);
    let tail = Cx::polar(PI.sqrt() / 2.0, -PI / 4.0).sub(integral);
    // F = 2 j sqrt(X) e^{jX} * tail
    Cx::new(0.0, 2.0 * sqrt_x).mul(Cx::polar(1.0, x)).mul(tail)
}

/// `sign * cot(eps / 2n) * F(kL * 2 sin^2(eps / 2))`, with the limit form at `eps -> 0`.
fn cot_f(eps: f64, n: f64, kl: f64, sign: f64) -> Cx {
    let half = eps / (2.0 * n);
    if half.abs() < BOUNDARY_EPS {
        let side = if eps < 0.0 { -1.0 } else { 1.0 };
        return Cx::polar(sign * side * n * (TAU * kl).sqrt(), PI / 4.0);
    }
    let x = kl * 2.0 * (eps / 2.0).sin().powi(2);
    transition_cx(x).scale(sign * half.cos() / half.sin())
}

/// `cot((pi + beta) / 2n) F(kL a+(beta)) + cot((pi - beta) / 2n) F(kL a-(beta))`.
fn cot_pair(beta: f64, n: f64, kl: f64) -> Cx {
    let np = ((beta + PI) / (TAU * n)).round();
    let eps_p = beta + PI - TAU * n * np;
    let nm = ((beta - PI) / (TAU * n)).round();
    let eps_m = beta - PI - TAU * n * nm;
    cot_f(eps_p, n, kl, 1.0).add(cot_f(eps_m, n, kl, -1.0))
}

/// Loss (dB, `>= 0`) of one diffraction, relative to free space over the whole path length.
///
/// `from` and `to` are the previous and the next vertex of the path, `s_in` the path length
/// travelled before the edge (the distance `from -> edge` for the first edge), and `k` the
/// wavenumber (rad/m). `None` when a direction is not in the exterior sector of the wedge.
pub fn edge_loss_db(wedge: &Wedge, from: DVec2, to: DVec2, s_in: f64, k: f64) -> Option<f64> {
    let phi_in = wedge.angle_to(from)?;
    let phi_out = wedge.angle_to(to)?;
    let s = wedge.point.distance(to);
    if s_in < 1e-9 || s < 1e-9 {
        return None;
    }
    let kl = k * s_in * s / (s_in + s);
    let n = wedge.n;
    let a = cot_pair(phi_out - phi_in, n, kl);
    let b = cot_pair(phi_out + phi_in, n, kl);
    // Mean of the soft and hard coefficients, in power.
    let d2 = (a.abs2() + b.abs2()) / (8.0 * PI * n * n * k);
    let ratio = d2 * (s_in + s) / (s_in * s);
    let loss = -10.0 * ratio.log10();
    loss.is_finite().then(|| loss.max(0.0))
}

/// Wavenumber (rad/m) at `frequency_ghz`.
pub fn wavenumber(frequency_ghz: f64) -> f64 {
    TAU * frequency_ghz * 1e9 / C_M_S
}

/// What a search needs from the caller.
pub struct Search<'a> {
    /// Highest number of consecutive diffractions (0 disables diffraction).
    pub max_order: u8,
    /// Wavenumber (rad/m).
    pub k: f64,
    /// Transmission loss (dB) of the walls crossed by a straight leg.
    pub wall_loss_db: &'a dyn Fn(DVec2, DVec2) -> f64,
    /// True when a path of this length (m) that already lost this much (dB, walls and
    /// diffraction) cannot reach the minimum ray power, whatever it does next.
    pub too_weak: &'a dyn Fn(f64, f64) -> bool,
}

/// Visibility between wedges, computed once per scene: wedge `j` is listed for wedge `i` when
/// each lies in the exterior sector of the other. Walls in between are not a reason to
/// exclude a link, they only cost transmission loss.
#[derive(Debug, Clone)]
pub struct DiffractionGraph {
    adjacency: Vec<Vec<u32>>,
}

struct Walk<'a> {
    scene: &'a Scene,
    graph: &'a DiffractionGraph,
    search: &'a Search<'a>,
    rx: DVec2,
    verts: [DVec2; MAX_VERTICES],
    chain: [u32; MAX_VERTICES],
    len: usize,
}

impl DiffractionGraph {
    /// Builds the wedge-to-wedge links of `scene`.
    pub fn build(scene: &Scene) -> Self {
        let w = scene.wedges();
        let adjacency = (0..w.len())
            .map(|i| {
                (0..w.len())
                    .filter(|&j| {
                        j != i
                            && w[i].angle_to(w[j].point).is_some()
                            && w[j].angle_to(w[i].point).is_some()
                    })
                    .map(|j| j as u32)
                    .collect()
            })
            .collect();
        Self { adjacency }
    }

    /// Number of wedges linked to wedge `i`.
    pub fn links(&self, i: usize) -> usize {
        self.adjacency.get(i).map_or(0, Vec::len)
    }

    /// Diffracted paths from `source` to `rx` with `1..=search.max_order` edges, appended to
    /// `out` in a fixed order (depth first, wedge index ascending). Each path carries its
    /// diffraction loss in `extra_loss_db`; wall losses are left to the caller.
    pub fn paths_to(
        &self,
        scene: &Scene,
        source: DVec2,
        rx: DVec2,
        search: &Search,
        out: &mut Vec<Path>,
    ) {
        let order = search.max_order.min(MAX_DIFFRACTION_ORDER);
        if order == 0 {
            return;
        }
        let mut walk = Walk {
            scene,
            graph: self,
            search,
            rx,
            verts: [DVec2::ZERO; MAX_VERTICES],
            chain: [0; MAX_VERTICES],
            len: 0,
        };
        for (i, w) in scene.wedges().iter().enumerate() {
            if w.angle_to(source).is_none() {
                continue;
            }
            let d = source.distance(w.point);
            let walls = (search.wall_loss_db)(source, w.point);
            if (search.too_weak)(d, walls) {
                continue;
            }
            walk.verts[0] = source;
            walk.verts[1] = w.point;
            walk.chain[1] = i as u32;
            walk.len = 2;
            walk.extend(order, d, walls, 0.0, out);
        }
    }
}

impl Walk<'_> {
    /// `self.verts[..len]` is `source, wedge_1, .. wedge_k`; `s_in` is the length so far,
    /// `walls` and `diff` the losses of the completed legs and edges (the edge `k` is not
    /// included yet).
    fn extend(&mut self, order: u8, s_in: f64, walls: f64, diff: f64, out: &mut Vec<Path>) {
        let k_edges = self.len - 1;
        let here = self.chain[k_edges] as usize;
        let wedge = self.scene.wedges()[here];
        let prev = self.verts[self.len - 2];

        // Finish at the receiver.
        if let Some(l) = edge_loss_db(&wedge, prev, self.rx, s_in, self.search.k) {
            let leg_walls = (self.search.wall_loss_db)(wedge.point, self.rx);
            let total_len = s_in + wedge.point.distance(self.rx);
            let total_diff = diff + l;
            if !(self.search.too_weak)(total_len, walls + leg_walls + total_diff) {
                let mut pts = [DVec2::ZERO; MAX_VERTICES];
                pts[..self.len].copy_from_slice(&self.verts[..self.len]);
                pts[self.len] = self.rx;
                out.push(Path::new(
                    PathKind::Diffraction(k_edges as u8),
                    &pts[..=self.len],
                    total_diff,
                ));
            }
        }

        // Go on to another edge.
        if k_edges >= usize::from(order) {
            return;
        }
        for &j in &self.graph.adjacency[here] {
            if self.chain[1..=k_edges].contains(&j) {
                continue;
            }
            let next = self.scene.wedges()[j as usize].point;
            let Some(l) = edge_loss_db(&wedge, prev, next, s_in, self.search.k) else {
                continue;
            };
            let leg = wedge.point.distance(next);
            let leg_walls = (self.search.wall_loss_db)(wedge.point, next);
            let (new_len, new_walls, new_diff) = (s_in + leg, walls + leg_walls, diff + l);
            if (self.search.too_weak)(new_len, new_walls + new_diff) {
                continue;
            }
            self.verts[self.len] = next;
            self.chain[self.len] = j;
            self.len += 1;
            self.extend(order, new_len, new_walls, new_diff, out);
            self.len -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transition_function_limits() {
        assert_eq!(transition(0.0), (0.0, 0.0));
        // Large X: F -> 1.
        let (re, im) = transition(1000.0);
        assert!((re - 1.0).abs() < 1e-3 && im.abs() < 1e-3);
        // Small X: F ~ sqrt(pi X) e^{j pi/4}.
        let (re, im) = transition(1e-6);
        let mag = (PI * 1e-6f64).sqrt();
        assert!((re - mag * (PI / 4.0).cos()).abs() < 1e-5);
        assert!((im - mag * (PI / 4.0).sin()).abs() < 1e-5);
    }

    #[test]
    fn transition_is_continuous_where_the_forms_meet() {
        let below = transition(12.0 - 1e-9);
        let above = transition(12.0);
        assert!((below.0 - above.0).abs() < 1e-4);
        assert!((below.1 - above.1).abs() < 1e-4);
        // Reference values from an independent quadrature of the defining integral (contour
        // rotated so the integrand decays).
        for (x, re_ref, im_ref) in [
            (0.3, 0.571_713, 0.272_992),
            (1.0, 0.809_525, 0.232_199),
            (5.5, 0.979_686, 0.082_787),
            (12.0, 0.995_066, 0.040_679),
            (100.0, 0.999_925, 0.004_998),
        ] {
            let (re, im) = transition(x);
            assert!(
                (re - re_ref).abs() < 1e-4 && (im - im_ref).abs() < 1e-4,
                "F({x}) = {re} + {im}j"
            );
        }
    }

    #[test]
    fn half_plane_at_the_shadow_boundary_loses_six_db() {
        // Free-end half-plane along +X from the origin (theta0 = 0, n = 2). Source above the
        // plane and receiver exactly on the continuation of the incident ray.
        let wedge = Wedge {
            point: DVec2::ZERO,
            theta0_rad: 0.0,
            n: 2.0,
        };
        let src = DVec2::new(-3.0, 4.0);
        let rx = DVec2::new(3.0, -4.0);
        let k = wavenumber(2.437);
        let loss = edge_loss_db(&wedge, src, rx, src.length(), k).expect("loss");
        assert!((loss - 6.02).abs() < 0.3, "{loss}");
    }
}
