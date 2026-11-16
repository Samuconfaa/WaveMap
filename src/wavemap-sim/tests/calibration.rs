//! Calibration tests T51-T58, E04, E05 (see `docs/test-matrix.md`).

use std::path::PathBuf;

use glam::DVec2;
use wavemap_core::fixtures::apartment_2br;
use wavemap_core::measurements::{
    MAX_BYTES, MAX_ROWS, Measurement, MeasurementError, MeasurementSet, RowProblem,
    parse_measurements, read_measurements,
};
use wavemap_core::{Band, Material, Project};
use wavemap_sim::calibration::objective::Param;
use wavemap_sim::calibration::report::SplitMix64;
use wavemap_sim::calibration::{BandOutcome, Calibration, MIN_MEASUREMENTS, calibrate};
use wavemap_sim::{JobControl, RayTracing2D, Scene, SimError, SimRequest};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

#[test]
fn t51_valid_csv_is_fully_accepted() {
    let set = read_measurements(&fixture("measurements_valid.csv"), &apartment_2br()).unwrap();
    assert_eq!(set.accepted.len(), 20);
    assert!(set.rejected.is_empty(), "{:?}", set.rejected);
    assert_eq!((set.count(Band::Ghz2_4), set.count(Band::Ghz5)), (10, 10));
    assert_eq!(set.accepted[0].line, 2);
}

#[test]
fn t52_t53_e04_invalid_rows_are_rejected_with_line_and_reason() {
    let set = read_measurements(&fixture("measurements_invalid.csv"), &apartment_2br()).unwrap();
    let lines: Vec<usize> = set.accepted.iter().map(|m| m.line).collect();
    assert_eq!(lines, vec![2, 15]);
    let got: Vec<(usize, RowProblem)> = set
        .rejected
        .iter()
        .map(|r| (r.line, r.problem.clone()))
        .collect();
    use RowProblem::*;
    assert_eq!(
        got,
        vec![
            (3, OutsideFloor),
            (4, OutsideFloor),
            (5, NoFloor),
            (6, NoFloor),
            (7, InsideWall),
            (8, BadNumber { column: "dbm" }),
            (9, BadNumber { column: "y" }),
            (10, BadBand),
            (11, DbmOutOfRange),
            (12, DbmOutOfRange),
            (13, WrongColumns),
            (14, WrongColumns),
        ]
    );
}

#[test]
fn e04_empty_or_headerless_files_are_refused() {
    let prj = apartment_2br();
    assert_eq!(
        parse_measurements(b"", &prj),
        Err(MeasurementError::BadHeader)
    );
    assert_eq!(
        parse_measurements(b"1,2,0,-50,5\n", &prj),
        Err(MeasurementError::BadHeader)
    );
    assert_eq!(
        parse_measurements(b"x,y,floor,dbm,band\n", &prj),
        Err(MeasurementError::Empty)
    );
    // An unterminated quote must not panic: the file is refused or the row rejected.
    assert!(matches!(
        parse_measurements(b"x,y,floor,dbm,band\n\"1,2,0,-50,5\n", &prj),
        Err(MeasurementError::Malformed(_)) | Ok(_)
    ));
}

#[test]
fn e05_files_over_the_limits_are_refused() {
    let prj = apartment_2br();
    let mut rows = String::from("x,y,floor,dbm,band\n");
    for _ in 0..=MAX_ROWS {
        rows.push_str("1,1,0,-50,5\n");
    }
    assert!(rows.len() < MAX_BYTES);
    assert_eq!(
        parse_measurements(rows.as_bytes(), &prj),
        Err(MeasurementError::TooManyRows)
    );
    let big = vec![b' '; MAX_BYTES + 1];
    assert_eq!(
        parse_measurements(&big, &prj),
        Err(MeasurementError::TooLarge {
            bytes: MAX_BYTES + 1
        })
    );
    let path = std::env::temp_dir().join(format!("wavemap_e05_{}.csv", std::process::id()));
    std::fs::write(&path, &big).unwrap();
    let r = read_measurements(&path, &prj);
    let _ = std::fs::remove_file(&path);
    assert_eq!(
        r,
        Err(MeasurementError::TooLarge {
            bytes: MAX_BYTES + 1
        })
    );
}

// ---- synthetic measurements -------------------------------------------------------------

/// Ground truth used to generate the measurements.
struct Truth {
    band: Band,
    exponent: f64,
    drywall: f64,
}

/// Points on a regular grid of the apartment, away from the walls.
fn grid_points(prj: &Project) -> Vec<DVec2> {
    let floor = &prj.floors[0];
    let mut pts = Vec::new();
    let mut y = 0.6;
    while y < 8.0 {
        let mut x = 0.5;
        while x < 10.0 {
            let p = DVec2::new(x, y);
            let near_wall = floor
                .walls
                .iter()
                .any(|w| wavemap_core::geometry::point_segment_distance(p, w.a, w.b) < 0.3);
            if !near_wall && p.distance(DVec2::new(3.0, 4.0)) > 0.8 {
                pts.push(p);
            }
            x += 0.9;
        }
        y += 0.9;
    }
    pts
}

/// Standard normal variate (Box-Muller).
fn gauss(rng: &mut SplitMix64) -> f64 {
    let u1 = rng.next_f64().max(1e-12);
    let u2 = rng.next_f64();
    (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
}

/// Measurements generated with `truths` on the apartment, plus Gaussian noise of `noise_db`.
fn synthetic(truths: &[Truth], noise_db: f64, every: usize) -> MeasurementSet {
    let base = apartment_2br();
    let fid = base.floors[0].id;
    let scene = Scene::compile(&base.floors[0]);
    let points: Vec<DVec2> = grid_points(&base).into_iter().step_by(every).collect();
    let mut rng = SplitMix64::new(42);
    let mut set = MeasurementSet::default();
    for t in truths {
        let mut prj = base.clone();
        prj.settings.path_loss_exponent.set(t.band, t.exponent);
        prj.attenuation
            .set_db_per_cm(Material::Drywall, t.band, t.drywall)
            .unwrap();
        let req = SimRequest::from_project(&prj, fid, t.band).unwrap();
        let powers = RayTracing2D.best_power_at(&scene, &req, &points);
        for (p, dbm) in points.iter().zip(powers) {
            set.accepted.push(Measurement {
                line: set.accepted.len() + 2,
                floor: fid,
                position: *p,
                dbm: dbm + noise_db * gauss(&mut rng),
                band: t.band,
            });
        }
    }
    set
}

fn value(cal: &Calibration, band: Band, param: Param) -> f64 {
    let fit = cal.fit(band).unwrap();
    let i = fit.params.iter().position(|p| *p == param).unwrap();
    fit.after[i]
}

fn within(got: f64, want: f64, tol: f64) -> bool {
    (got - want).abs() <= tol * want
}

#[test]
fn t55_t56_t57_parameters_are_recovered_per_band() {
    let truths = [
        Truth {
            band: Band::Ghz2_4,
            exponent: 2.4,
            drywall: 0.55,
        },
        Truth {
            band: Band::Ghz5,
            exponent: 2.9,
            drywall: 0.8,
        },
    ];
    let set = synthetic(&truths, 2.0, 1);
    let prj = apartment_2br();
    let t0 = std::time::Instant::now();
    let cal = calibrate(&prj, &set, &JobControl::new()).unwrap();
    eprintln!(
        "calibration of {} points: {:?}",
        set.accepted.len(),
        t0.elapsed()
    );

    // T57: one independent fit per band.
    assert_eq!(cal.bands.len(), 2);
    for t in &truths {
        let fit = cal.fit(t.band).unwrap();
        eprintln!(
            "{:?}: {:?} -> {:?} {:?}",
            t.band, fit.params, fit.after, fit.report
        );
        // T55: recovered within 25 % and validation RMSE <= 3 dB.
        let n = value(&cal, t.band, Param::Exponent);
        let a = value(&cal, t.band, Param::Attenuation(Material::Drywall));
        assert!(within(n, t.exponent, 0.25), "{:?} n = {n}", t.band);
        assert!(within(a, t.drywall, 0.25), "{:?} drywall = {a}", t.band);
        assert!(
            fit.report.after.validation.rmse_db <= 3.0,
            "{:?}",
            fit.report
        );
        // T56: the report covers both sets, before and after, and the fit helped.
        let r = &fit.report;
        assert!(r.after.training.count > 0 && r.after.validation.count > 0);
        assert_eq!(r.before.training.count, r.after.training.count);
        assert!(r.after.training.rmse_db < r.before.training.rmse_db);
        assert!(r.after.validation.rmse_db < r.before.validation.rmse_db);
        assert!(r.after.training.mae_db <= r.after.training.rmse_db + 1e-12);
        assert!(r.after.training.max_abs_db >= r.after.training.rmse_db - 1e-12);
        assert!(r.before.training.bias_db.abs() > r.after.training.bias_db.abs());
    }
    // The bands do not share parameters.
    assert!(
        (value(&cal, Band::Ghz2_4, Param::Exponent) - value(&cal, Band::Ghz5, Param::Exponent))
            .abs()
            > 0.2
    );
    // Applying writes the values into the project.
    let mut applied = prj.clone();
    cal.apply(&mut applied).unwrap();
    assert_eq!(
        applied.settings.path_loss_exponent.ghz5,
        value(&cal, Band::Ghz5, Param::Exponent)
    );
    assert_eq!(
        applied
            .attenuation
            .get_db_per_cm(Material::Drywall, Band::Ghz2_4),
        value(&cal, Band::Ghz2_4, Param::Attenuation(Material::Drywall))
    );
    // Brick is never crossed by a direct path inside the apartment: not fitted, unchanged.
    assert!(
        !cal.fit(Band::Ghz2_4)
            .unwrap()
            .params
            .contains(&Param::Attenuation(Material::Brick))
    );
    assert_eq!(applied.attenuation, {
        let mut t = prj.attenuation.clone();
        for (band, o) in &cal.bands {
            if let BandOutcome::Fitted(f) = o {
                for (p, v) in f.params.iter().zip(&f.after) {
                    if let Param::Attenuation(m) = p {
                        t.set_db_per_cm(*m, *band, *v).unwrap();
                    }
                }
            }
        }
        t
    });
}

#[test]
fn calibration_is_deterministic() {
    let truths = [Truth {
        band: Band::Ghz5,
        exponent: 2.6,
        drywall: 0.5,
    }];
    let set = synthetic(&truths, 2.0, 3);
    let prj = apartment_2br();
    let a = calibrate(&prj, &set, &JobControl::new()).unwrap();
    let b = calibrate(&prj, &set, &JobControl::new()).unwrap();
    assert_eq!(a, b);
}

#[test]
fn t54_too_few_measurements_do_not_start_a_fit() {
    let truths = [
        Truth {
            band: Band::Ghz2_4,
            exponent: 2.0,
            drywall: 0.3,
        },
        Truth {
            band: Band::Ghz5,
            exponent: 2.0,
            drywall: 0.4,
        },
    ];
    let mut set = synthetic(&truths, 0.0, 1);
    // Keep only 9 measurements at 5 GHz.
    let mut kept5 = 0;
    set.accepted.retain(|m| {
        if m.band == Band::Ghz5 {
            kept5 += 1;
            kept5 < MIN_MEASUREMENTS
        } else {
            true
        }
    });
    let cal = calibrate(&apartment_2br(), &set, &JobControl::new()).unwrap();
    assert!(cal.fit(Band::Ghz2_4).is_some());
    assert_eq!(
        cal.bands
            .iter()
            .find(|(b, _)| *b == Band::Ghz5)
            .map(|x| &x.1),
        Some(&BandOutcome::TooFew { count: 9 })
    );
}

#[test]
fn t58_extreme_measurements_keep_parameters_in_the_box() {
    // Powers far below anything the model can produce push every parameter to its bound.
    let base = synthetic(
        &[Truth {
            band: Band::Ghz2_4,
            exponent: 2.0,
            drywall: 0.3,
        }],
        0.0,
        2,
    );
    for dbm in [-109.0, -1.0] {
        let mut set = base.clone();
        for m in &mut set.accepted {
            m.dbm = dbm;
        }
        let cal = calibrate(&apartment_2br(), &set, &JobControl::new()).unwrap();
        let fit = cal.fit(Band::Ghz2_4).unwrap();
        for (v, (lo, hi)) in fit.after.iter().zip(&fit.bounds) {
            assert!(*lo <= *v && *v <= *hi, "{v} not in [{lo}, {hi}]");
        }
        let mut prj = apartment_2br();
        cal.apply(&mut prj).unwrap();
        assert!(prj.settings.validate().is_ok());
    }
}

#[test]
fn cancelling_stops_the_fit() {
    let set = synthetic(
        &[Truth {
            band: Band::Ghz5,
            exponent: 2.6,
            drywall: 0.5,
        }],
        2.0,
        2,
    );
    let ctl = JobControl::new();
    ctl.cancel();
    assert_eq!(
        calibrate(&apartment_2br(), &set, &ctl),
        Err(SimError::Cancelled)
    );
}
