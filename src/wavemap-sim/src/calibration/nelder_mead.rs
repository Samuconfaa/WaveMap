//! Nelder-Mead downhill simplex with box constraints.
//!
//! Original implementation of the method of Nelder and Mead (1965), with the standard
//! coefficients (reflection 1, expansion 2, contraction 1/2, shrink 1/2) and the ordering and
//! tie rules of Lagarias et al. (1998). Box constraints are handled by projection: every trial
//! point is clamped to `[lo, hi]` before it is evaluated, so the function is never called
//! outside the box and the result is always inside it.

/// Box `[lo[i], hi[i]]` for every coordinate.
#[derive(Debug, Clone, PartialEq)]
pub struct Bounds {
    /// Lower bounds.
    pub lo: Vec<f64>,
    /// Upper bounds (each `>= lo`).
    pub hi: Vec<f64>,
}

impl Bounds {
    /// Clamps `x` into the box, in place.
    pub fn project(&self, x: &mut [f64]) {
        for ((v, lo), hi) in x.iter_mut().zip(&self.lo).zip(&self.hi) {
            *v = v.clamp(*lo, *hi);
        }
    }
}

/// Stopping rules.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    /// Maximum number of function evaluations.
    pub max_evals: usize,
    /// Size of the initial simplex, as a fraction of each box width.
    pub initial_step: f64,
    /// Stop when the spread of the simplex values is at most this.
    pub f_tol: f64,
    /// ... and every vertex is within this fraction of the box width from the best one.
    pub x_tol: f64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            max_evals: 400,
            initial_step: 0.1,
            f_tol: 1e-7,
            x_tol: 1e-5,
        }
    }
}

/// Best point found.
#[derive(Debug, Clone, PartialEq)]
pub struct Minimum {
    /// Coordinates (inside the box).
    pub x: Vec<f64>,
    /// Function value at `x`.
    pub f: f64,
    /// Evaluations used.
    pub evals: usize,
    /// True when the tolerances were met before the evaluation limit.
    pub converged: bool,
}

/// Minimises `f` from `x0` inside `bounds`. `f` may fail (for example when the job is
/// cancelled); the first error stops the search and is returned. A NaN value counts as `+∞`.
pub fn minimize<E>(
    mut f: impl FnMut(&[f64]) -> Result<f64, E>,
    x0: &[f64],
    bounds: &Bounds,
    opts: &Options,
) -> Result<Minimum, E> {
    let n = x0.len();
    let width: Vec<f64> = bounds
        .hi
        .iter()
        .zip(&bounds.lo)
        .map(|(h, l)| h - l)
        .collect();
    let mut evals = 0usize;
    let mut eval = |x: &mut Vec<f64>, evals: &mut usize| -> Result<f64, E> {
        bounds.project(x);
        *evals += 1;
        let v = f(x)?;
        Ok(if v.is_nan() { f64::INFINITY } else { v })
    };

    // Initial simplex: x0 and one step along each axis (backwards when forwards hits the box).
    let mut start = x0.to_vec();
    let f0 = eval(&mut start, &mut evals)?;
    let mut simplex: Vec<(Vec<f64>, f64)> = vec![(start.clone(), f0)];
    for i in 0..n {
        let mut v = start.clone();
        let step = opts.initial_step * width[i];
        v[i] = if v[i] + step <= bounds.hi[i] {
            v[i] + step
        } else {
            v[i] - step
        };
        let fv = eval(&mut v, &mut evals)?;
        simplex.push((v, fv));
    }
    if n == 0 {
        return Ok(Minimum {
            x: start,
            f: f0,
            evals,
            converged: true,
        });
    }

    let mut converged = false;
    while evals < opts.max_evals {
        // Stable sort: ties keep their order, so the run is deterministic.
        simplex.sort_by(|a, b| a.1.total_cmp(&b.1));
        if has_converged(&simplex, &width, opts) {
            converged = true;
            break;
        }
        let centroid: Vec<f64> = (0..n)
            .map(|i| simplex[..n].iter().map(|(v, _)| v[i]).sum::<f64>() / n as f64)
            .collect();
        let worst = simplex[n].clone();
        let toward = |t: f64| -> Vec<f64> {
            centroid
                .iter()
                .zip(&worst.0)
                .map(|(c, w)| c + t * (c - w))
                .collect()
        };
        let (f_best, f_second_worst) = (simplex[0].1, simplex[n - 1].1);

        let mut xr = toward(1.0);
        let fr = eval(&mut xr, &mut evals)?;
        if fr < f_best {
            let mut xe = toward(2.0);
            let fe = eval(&mut xe, &mut evals)?;
            simplex[n] = if fe < fr { (xe, fe) } else { (xr, fr) };
            continue;
        }
        if fr < f_second_worst {
            simplex[n] = (xr, fr);
            continue;
        }
        // Outside contraction when the reflection improved on the worst, inside otherwise.
        let (mut xc, limit) = if fr < worst.1 {
            (toward(0.5), fr)
        } else {
            (toward(-0.5), worst.1)
        };
        let fc = eval(&mut xc, &mut evals)?;
        if fc <= limit {
            simplex[n] = (xc, fc);
            continue;
        }
        // Shrink towards the best vertex.
        let best = simplex[0].0.clone();
        for vertex in simplex.iter_mut().skip(1) {
            let mut v: Vec<f64> = best
                .iter()
                .zip(&vertex.0)
                .map(|(b, x)| b + 0.5 * (x - b))
                .collect();
            let fv = eval(&mut v, &mut evals)?;
            *vertex = (v, fv);
        }
    }
    simplex.sort_by(|a, b| a.1.total_cmp(&b.1));
    let (x, f) = simplex.swap_remove(0);
    Ok(Minimum {
        x,
        f,
        evals,
        converged,
    })
}

fn has_converged(simplex: &[(Vec<f64>, f64)], width: &[f64], opts: &Options) -> bool {
    let best = &simplex[0];
    let spread = simplex
        .iter()
        .map(|s| s.1)
        .fold(f64::NEG_INFINITY, f64::max)
        - best.1;
    if spread.is_nan() || spread > opts.f_tol {
        return false;
    }
    simplex.iter().skip(1).all(|(v, _)| {
        v.iter()
            .zip(&best.0)
            .zip(width)
            .all(|((a, b), w)| (a - b).abs() <= opts.x_tol * w.max(f64::MIN_POSITIVE))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::convert::Infallible;

    fn run(f: impl Fn(&[f64]) -> f64, x0: &[f64], lo: &[f64], hi: &[f64], max: usize) -> Minimum {
        let bounds = Bounds {
            lo: lo.to_vec(),
            hi: hi.to_vec(),
        };
        let opts = Options {
            max_evals: max,
            ..Options::default()
        };
        minimize(|x| Ok::<_, Infallible>(f(x)), x0, &bounds, &opts).unwrap()
    }

    fn rosenbrock(x: &[f64]) -> f64 {
        (1.0 - x[0]).powi(2) + 100.0 * (x[1] - x[0] * x[0]).powi(2)
    }

    #[test]
    fn t58_rosenbrock_minimum_is_found() {
        let m = run(rosenbrock, &[-1.2, 1.0], &[-2.0, -2.0], &[2.0, 2.0], 2000);
        assert!(m.converged, "{m:?}");
        assert!(
            (m.x[0] - 1.0).abs() < 1e-3 && (m.x[1] - 1.0).abs() < 1e-3,
            "{m:?}"
        );
    }

    #[test]
    fn t58_sphere_in_five_dimensions() {
        let target = [0.3, -0.7, 1.1, 0.0, 2.5];
        let f = |x: &[f64]| x.iter().zip(&target).map(|(a, b)| (a - b).powi(2)).sum();
        let m = run(f, &[0.0; 5], &[-5.0; 5], &[5.0; 5], 3000);
        for (a, b) in m.x.iter().zip(&target) {
            assert!((a - b).abs() < 1e-3, "{m:?}");
        }
    }

    #[test]
    fn t58_minimum_outside_the_box_ends_on_the_bound() {
        // Unconstrained minimum at (5, -5): the box keeps x in [0, 2] and y in [-1, 1].
        let f = |x: &[f64]| (x[0] - 5.0).powi(2) + (x[1] + 5.0).powi(2);
        let m = run(f, &[1.0, 0.0], &[0.0, -1.0], &[2.0, 1.0], 2000);
        assert!(
            (m.x[0] - 2.0).abs() < 1e-6 && (m.x[1] + 1.0).abs() < 1e-6,
            "{m:?}"
        );
    }

    #[test]
    fn t58_function_is_never_called_outside_the_box() {
        let bounds = Bounds {
            lo: vec![0.0, 0.0],
            hi: vec![1.0, 1.0],
        };
        let mut outside = 0;
        let f = |x: &[f64]| {
            if x.iter().any(|v| !(0.0..=1.0).contains(v)) {
                outside += 1;
            }
            Ok::<_, Infallible>(-(x[0] + x[1]))
        };
        let m = minimize(f, &[0.9, 0.95], &bounds, &Options::default()).unwrap();
        assert_eq!(outside, 0);
        assert!((m.x[0] - 1.0).abs() < 1e-6 && (m.x[1] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn evaluation_limit_and_errors_are_respected() {
        let m = run(rosenbrock, &[-1.2, 1.0], &[-2.0, -2.0], &[2.0, 2.0], 20);
        assert!(!m.converged);
        // One iteration can use up to n + 1 evaluations (shrink) past the check.
        assert!(m.evals <= 20 + 3);
        let bounds = Bounds {
            lo: vec![0.0],
            hi: vec![1.0],
        };
        let mut calls = 0;
        let r = minimize(
            |_x| {
                calls += 1;
                if calls > 5 { Err("stop") } else { Ok(1.0) }
            },
            &[0.5],
            &bounds,
            &Options::default(),
        );
        assert_eq!(r, Err("stop"));
    }

    #[test]
    fn same_input_gives_the_same_result() {
        let a = run(rosenbrock, &[-1.2, 1.0], &[-2.0, -2.0], &[2.0, 2.0], 500);
        let b = run(rosenbrock, &[-1.2, 1.0], &[-2.0, -2.0], &[2.0, 2.0], 500);
        assert_eq!(a, b);
    }
}
