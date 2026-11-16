//! Regression of the full model on the reference plans (T66, T67).
//!
//! Each plan is simulated with its default settings, every floor and both bands, and the
//! best-server power is read at fixed probe points. The values are compared with the goldens in
//! `tests/fixtures/*.golden.json` (tolerance ±0.5 dB, see the `wavemap-golden` skill).
//!
//! To regenerate after a reviewed model change: `WAVEMAP_BLESS=1 cargo test -p wavemap-sim
//! --test regression`, then review the printed deltas before committing.

use std::path::PathBuf;

use glam::DVec2;
use serde::{Deserialize, Serialize};
use wavemap_core::Band;
use wavemap_core::fixtures::{apartment_2br, townhouse_2floor};
use wavemap_core::model::Project;
use wavemap_sim::{JobControl, PropagationModel, RayTracing2D, Scene, SimRequest};

/// Tolerance of the regression (dB).
const TOLERANCE_DB: f64 = 0.5;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Probe {
    floor: usize,
    band: String,
    x: f64,
    y: f64,
    dbm: f64,
}

#[derive(Debug, Serialize, Deserialize)]
struct Golden {
    plan: String,
    tolerance_db: f64,
    probes: Vec<Probe>,
}

fn band_label(b: Band) -> &'static str {
    match b {
        Band::Ghz2_4 => "2.4",
        Band::Ghz5 => "5",
    }
}

/// Simulates every floor and band of `prj` and reads the power at `points[floor]`.
fn probe(prj: &Project, points: &[&[(f64, f64)]]) -> Vec<Probe> {
    let mut out = Vec::new();
    for (fi, floor) in prj.floors.iter().enumerate() {
        let scene = Scene::compile(floor);
        for band in Band::ALL {
            let req = SimRequest::from_project(prj, floor.id, band).expect("request");
            let res = RayTracing2D
                .simulate_floor(&scene, &req, &JobControl::new())
                .expect("simulation");
            for &(x, y) in points[fi] {
                let dbm = res
                    .power_at(DVec2::new(x, y))
                    .expect("probe inside the grid");
                out.push(Probe {
                    floor: fi,
                    band: band_label(band).into(),
                    x,
                    y,
                    dbm: f64::from(dbm),
                });
            }
        }
    }
    out
}

fn golden_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(format!("{name}.golden.json"))
}

/// Compares `got` with the golden of `name`, or rewrites it when `WAVEMAP_BLESS` is set.
/// Prints old, new and delta for every probe either way.
fn check(name: &str, got: Vec<Probe>) {
    let path = golden_path(name);
    let old: Option<Golden> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok());
    let mut failures = Vec::new();
    for (i, p) in got.iter().enumerate() {
        let before = old.as_ref().and_then(|g| g.probes.get(i));
        let delta = before.map(|b| p.dbm - b.dbm);
        println!(
            "{name} floor {} band {:>3} ({:5.2}, {:5.2}): old {:>8} new {:8.2} delta {:>6}",
            p.floor,
            p.band,
            p.x,
            p.y,
            before.map_or("-".into(), |b| format!("{:.2}", b.dbm)),
            p.dbm,
            delta.map_or("-".into(), |d| format!("{d:+.2}")),
        );
        match before {
            Some(b) if (b.floor, &b.band, b.x, b.y) != (p.floor, &p.band, p.x, p.y) => {
                failures.push(format!("probe {i} moved: {b:?} vs {p:?}"));
            }
            Some(b) if (p.dbm - b.dbm).abs() > TOLERANCE_DB => {
                failures.push(format!("probe {i}: {:.2} vs golden {:.2}", p.dbm, b.dbm));
            }
            None => failures.push(format!("probe {i}: no golden")),
            _ => {}
        }
    }
    if old.as_ref().is_some_and(|g| g.probes.len() != got.len()) {
        failures.push("probe count changed".into());
    }
    if std::env::var_os("WAVEMAP_BLESS").is_some() {
        let g = Golden {
            plan: name.into(),
            tolerance_db: TOLERANCE_DB,
            probes: got
                .into_iter()
                .map(|mut p| {
                    // Two decimals: well below the tolerance, stable across platforms.
                    p.dbm = (p.dbm * 100.0).round() / 100.0;
                    p
                })
                .collect(),
        };
        let json = serde_json::to_string_pretty(&g).expect("json") + "\n";
        std::fs::write(&path, json).expect("write golden");
        println!("{name}: golden written to {}", path.display());
        return;
    }
    assert!(failures.is_empty(), "{name}:\n{}", failures.join("\n"));
}

/// Probes of the apartment: router room, both bedrooms behind one and two walls, near the
/// window, behind the doors and in the corners.
const APARTMENT: &[(f64, f64)] = &[
    (3.0, 2.0),
    (1.0, 1.0),
    (5.5, 7.5),
    (3.0, 0.5),
    (7.0, 1.6),
    (8.0, 2.0),
    (9.5, 0.5),
    (7.0, 5.6),
    (8.0, 6.0),
    (9.5, 7.5),
];

/// Probes of the townhouse: both rooms of the ground floor (open doorway), both bedrooms of
/// the first floor (through the slab, one of them also behind a closed door).
const TOWNHOUSE_GROUND: &[(f64, f64)] =
    &[(1.0, 1.0), (3.0, 5.0), (5.0, 2.9), (6.0, 3.0), (7.5, 5.5)];
const TOWNHOUSE_FIRST: &[(f64, f64)] =
    &[(2.0, 1.5), (2.0, 3.0), (6.0, 1.0), (2.0, 4.5), (7.5, 5.5)];

#[test]
fn t66_apartment_2br_matches_the_golden_values() {
    check("apartment_2br", probe(&apartment_2br(), &[APARTMENT]));
}

#[test]
fn t67_townhouse_2floor_matches_the_golden_values() {
    check(
        "townhouse_2floor",
        probe(&townhouse_2floor(), &[TOWNHOUSE_GROUND, TOWNHOUSE_FIRST]),
    );
}
