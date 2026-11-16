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
    loss_from_angles(wedge.n, phi_in, phi_out, s_in, wedge.point.distance(to), k)
}

/// [`edge_loss_db`] from the angles `phi_in`, `phi_out` (rad, from the first face) and the
/// lengths `s_in` before and `s` after the edge.
fn loss_from_angles(n: f64, phi_in: f64, phi_out: f64, s_in: f64, s: f64, k: f64) -> Option<f64> {
    if s_in < 1e-9 || s < 1e-9 {
        return None;
    }
    let kl = k * s_in * s / (s_in + s);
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
    /// diffraction) cannot reach the minimum ray power, whatever it does next. Must be
    /// monotonic: more length or more loss never makes a weak path strong again.
    pub too_weak: &'a dyn Fn(f64, f64) -> bool,
}

/// Visibility between wedges, computed once per scene: wedge `j` is listed for wedge `i` when
/// each lies in the exterior sector of the other. Walls in between are not a reason to
/// exclude a link, they only cost transmission loss.
#[derive(Debug, Clone)]
pub struct DiffractionGraph {
    adjacency: Vec<Vec<u32>>,
}

/// A chain `source -> wedge_1 -> .. -> wedge_k` up to its last wedge, with everything that
/// does not depend on the receiver: the loss of the edges before the last one, the wall loss
/// of the legs and the direction of arrival at the last wedge.
#[derive(Debug, Clone, Copy)]
struct Chain {
    wedges: [u32; MAX_DIFFRACTION_ORDER as usize],
    len: u8,
    /// Angle of the previous vertex seen from the last wedge (rad, in its exterior sector).
    phi_in: f64,
    /// Path length up to the last wedge (m).
    s_in: f64,
    /// Wall loss of the legs so far (dB), summed leg by leg from the source.
    walls_db: f64,
    /// Loss of the edges before the last one (dB).
    diff_db: f64,
}

/// The diffraction chains of one source, built once per router (see
/// [`DiffractionGraph::chains`]) and completed for each receiver by
/// [`ChainSet::paths_to`]. Only the last leg and the last edge depend on the receiver.
#[derive(Debug, Clone)]
pub struct ChainSet {
    source: DVec2,
    chains: Vec<Chain>,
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

    /// The chains of `1..=search.max_order` edges that start at `source`, in depth-first order
    /// (wedge index ascending, no wedge twice). A chain that is already too weak at its last
    /// wedge, or whose edges do not see each other, is left out.
    pub fn chains(&self, scene: &Scene, source: DVec2, search: &Search) -> ChainSet {
        let order = usize::from(search.max_order.min(MAX_DIFFRACTION_ORDER));
        let mut chains = Vec::new();
        if order > 0 {
            for (i, w) in scene.wedges().iter().enumerate() {
                let Some(phi_in) = w.angle_to(source) else {
                    continue;
                };
                let d = source.distance(w.point);
                let walls = (search.wall_loss_db)(source, w.point);
                if (search.too_weak)(d, walls) {
                    continue;
                }
                let mut wedges = [0; MAX_DIFFRACTION_ORDER as usize];
                wedges[0] = i as u32;
                let first = Chain {
                    wedges,
                    len: 1,
                    phi_in,
                    s_in: d,
                    walls_db: walls,
                    diff_db: 0.0,
                };
                self.grow(scene, source, search, order, first, &mut chains);
            }
        }
        ChainSet { source, chains }
    }

    /// Records `chain` and, below `order` edges, every chain that continues it.
    fn grow(
        &self,
        scene: &Scene,
        source: DVec2,
        search: &Search,
        order: usize,
        chain: Chain,
        out: &mut Vec<Chain>,
    ) {
        out.push(chain);
        let k = usize::from(chain.len);
        if k >= order {
            return;
        }
        let here = chain.wedges[k - 1] as usize;
        let wedge = scene.wedges()[here];
        let prev = if k == 1 {
            source
        } else {
            scene.wedges()[chain.wedges[k - 2] as usize].point
        };
        for &j in &self.adjacency[here] {
            if chain.wedges[..k].contains(&j) {
                continue;
            }
            let next = scene.wedges()[j as usize];
            let Some(l) = edge_loss_db(&wedge, prev, next.point, chain.s_in, search.k) else {
                continue;
            };
            let Some(phi_in) = next.angle_to(wedge.point) else {
                continue;
            };
            let leg = wedge.point.distance(next.point);
            let leg_walls = (search.wall_loss_db)(wedge.point, next.point);
            let mut c = chain;
            c.wedges[k] = j;
            c.len += 1;
            c.phi_in = phi_in;
            c.s_in += leg;
            c.walls_db += leg_walls;
            c.diff_db += l;
            if (search.too_weak)(c.s_in, c.walls_db + c.diff_db) {
                continue;
            }
            self.grow(scene, source, search, order, c, out);
        }
    }

    /// Diffracted paths from `source` to `rx` with `1..=search.max_order` edges, appended to
    /// `out` in a fixed order (depth first, wedge index ascending). Each path carries its
    /// diffraction loss in `extra_loss_db` and its wall loss. Builds the chains on every call:
    /// for many receivers build them once with [`DiffractionGraph::chains`].
    pub fn paths_to(
        &self,
        scene: &Scene,
        source: DVec2,
        rx: DVec2,
        search: &Search,
        out: &mut Vec<Path>,
    ) {
        let set = self.chains(scene, source, search);
        let mut legs = LegCache::default();
        set.paths_to(scene, rx, search, &mut legs, out);
    }
}

/// Wall loss of the last leg `wedge -> receiver`, computed at most once per wedge and
/// receiver. Reused across receivers to avoid an allocation per cell.
#[derive(Debug, Default)]
pub struct LegCache {
    rx: Option<DVec2>,
    walls_db: Vec<f64>,
}

impl LegCache {
    fn reset(&mut self, rx: DVec2, wedges: usize) {
        if self.rx != Some(rx) || self.walls_db.len() != wedges {
            self.rx = Some(rx);
            self.walls_db.clear();
            self.walls_db.resize(wedges, f64::NAN);
        }
    }

    fn get(&mut self, i: usize, compute: impl FnOnce() -> f64) -> f64 {
        let v = self.walls_db[i];
        if v.is_nan() {
            let v = compute();
            self.walls_db[i] = v;
            v
        } else {
            v
        }
    }
}

impl ChainSet {
    /// Number of chains.
    pub fn len(&self) -> usize {
        self.chains.len()
    }

    /// True when there are no chains.
    pub fn is_empty(&self) -> bool {
        self.chains.is_empty()
    }

    /// Completes every chain at `rx` and appends the valid, strong enough paths to `out`, in
    /// chain order. `search` must be the one the chains were built with.
    pub fn paths_to(
        &self,
        scene: &Scene,
        rx: DVec2,
        search: &Search,
        legs: &mut LegCache,
        out: &mut Vec<Path>,
    ) {
        let wedges = scene.wedges();
        legs.reset(rx, wedges.len());
        for c in &self.chains {
            let k = usize::from(c.len);
            let last = c.wedges[k - 1] as usize;
            let wedge = &wedges[last];
            let Some(phi_out) = wedge.angle_to(rx) else {
                continue;
            };
            let s = wedge.point.distance(rx);
            let total_len = c.s_in + s;
            // The last leg and the last edge only add loss: drop a chain as soon as it is too
            // weak, before the costly edge coefficient.
            if (search.too_weak)(total_len, c.walls_db + c.diff_db) {
                continue;
            }
            let leg_walls = legs.get(last, || (search.wall_loss_db)(wedge.point, rx));
            let walls = c.walls_db + leg_walls;
            if (search.too_weak)(total_len, walls + c.diff_db) {
                continue;
            }
            let Some(l) = loss_from_angles(wedge.n, c.phi_in, phi_out, c.s_in, s, search.k) else {
                continue;
            };
            let diff = c.diff_db + l;
            if (search.too_weak)(total_len, walls + diff) {
                continue;
            }
            let mut pts = [DVec2::ZERO; MAX_VERTICES];
            pts[0] = self.source;
            for (p, &w) in pts[1..=k].iter_mut().zip(&c.wedges[..k]) {
                *p = wedges[w as usize].point;
            }
            pts[k + 1] = rx;
            out.push(Path::with_walls(
                PathKind::Diffraction(c.len),
                &pts[..k + 2],
                diff,
                walls,
            ));
        }
    }
}

#[cfg(test)]
mod tests {

    /// T75: the edge loss against values computed outside this code. Reference: Kouyoumjian and
    /// Pathak (1974), eq. for the soft and hard UTD coefficients of a wedge with `a±` from the
    /// integers `N±`, averaged in power, written from the paper in a separate Python script
    /// with the Fresnel integral evaluated by Simpson's rule (400 000 steps), not by the series
    /// used here. Half-plane (`n = 2`), incidence at 45°, 5 m before and after the edge,
    /// 2.45 GHz; receiver 0.5 rad inside the shadow, on the shadow boundary (+1e-6 rad) and
    /// 0.5 rad inside the lit region.
    #[test]
    fn t75_edge_loss_matches_an_independent_evaluation() {
        let k = wavenumber(2.45);
        let phi_in = PI / 4.0;
        let boundary = PI + phi_in;
        for (phi_out, expected_db) in [
            (boundary + 0.5, 22.6296),
            (boundary + 1e-6, 6.0099),
            (boundary - 0.5, 22.0554),
        ] {
            let got = loss_from_angles(2.0, phi_in, phi_out, 5.0, 5.0, k).expect("valid angles");
            assert!(
                (got - expected_db).abs() <= 0.1,
                "phi_out {phi_out}: {got:.4} dB vs {expected_db} dB"
            );
        }
    }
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
