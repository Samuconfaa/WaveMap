//! Throughput mapping (T29-T34) and dead zones (T35, T36).

use wavemap_core::fixtures::apartment_2br;
use wavemap_core::model::WifiStandard;
use wavemap_core::{Band, ThroughputTable};
use wavemap_sim::deadzone::{coverage_stats, dead_zone_mask, indoor_mask};
use wavemap_sim::throughput::{Link, connection_threshold_dbm, mbps, throughput_grid};
use wavemap_sim::{JobControl, NO_ROUTER, PropagationModel, RayTracing2D, Scene, SimRequest};

const SENS: f64 = -90.0;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn t29_throughput_never_decreases_with_power() {
    let table = ThroughputTable::default();
    for s in WifiStandard::ALL {
        for band in Band::ALL {
            for width in [20, 40, 80, 160] {
                for antennas in [1, 2, 4, 8] {
                    let link = Link::new(s, antennas, width, band);
                    let mut last = 0.0;
                    for step in 0..=1000 {
                        let p = -110.0 + 0.1 * f64::from(step);
                        let v = mbps(&table, &link, SENS, p);
                        assert!(v >= last, "{link:?} at {p} dBm: {v} < {last}");
                        last = v;
                    }
                    assert!(last > 0.0);
                }
            }
        }
    }
}

#[test]
fn t30_below_the_effective_threshold_gives_zero() {
    let table = ThroughputTable::default();
    // ax 160 MHz: MCS 0 at -82 + 10·log10(8) = -72.97 dBm, above the -90 dBm sensitivity.
    let link = Link::new(WifiStandard::Ax, 2, 160, Band::Ghz5);
    let thr = connection_threshold_dbm(&table, &link, SENS);
    assert!((thr - (-72.97)).abs() < 0.01, "{thr}");
    assert_eq!(mbps(&table, &link, SENS, -73.5), 0.0);
    assert!(mbps(&table, &link, SENS, -72.5) > 0.0);
    // A stricter sensitivity wins over the table: n 20 MHz would reach MCS 6 at -62 dBm.
    let link = Link::new(WifiStandard::N, 1, 20, Band::Ghz2_4);
    assert!(mbps(&table, &link, SENS, -62.0) > 0.0);
    assert_eq!(mbps(&table, &link, -60.0, -62.0), 0.0);
    assert_eq!(mbps(&table, &link, SENS, f64::NAN), 0.0);
}

#[test]
fn t31_lookup_by_standard_band_and_width() {
    let t = ThroughputTable::default();
    let cases = [
        // n, 2.4 GHz, 40 MHz, 2 streams, top MCS 7: 65 × 2.08 × 2 × 0.65.
        (
            WifiStandard::N,
            Band::Ghz2_4,
            40,
            2,
            -50.0,
            65.0 * 2.08 * 2.0 * 0.65,
        ),
        // ac, 5 GHz, 80 MHz, 4 streams, -60 dBm: thresholds +6.02 dB, MCS 4 (-63.98) is the
        // last one not above -60 (MCS 5 needs -59.98): 39 × 4.5 × 4 × 0.65.
        (
            WifiStandard::Ac,
            Band::Ghz5,
            80,
            4,
            -60.0,
            39.0 * 4.5 * 4.0 * 0.65,
        ),
        // ax, 5 GHz, 160 MHz, 4 streams, top MCS 11: 143.4 × 8.38 × 4 × 0.65.
        (
            WifiStandard::Ax,
            Band::Ghz5,
            160,
            4,
            -30.0,
            143.4 * 8.38 * 4.0 * 0.65,
        ),
        // ax, 2.4 GHz, 40 MHz, 2 streams, -70 dBm: MCS 3 (-70.99): 34.4 × 2.0 × 2 × 0.65.
        (
            WifiStandard::Ax,
            Band::Ghz2_4,
            40,
            2,
            -70.0,
            34.4 * 2.0 * 2.0 * 0.65,
        ),
        // be, 5 GHz, 160 MHz, 2 streams, top MCS 13: 172.1 × 8.38 × 2 × 0.65.
        (
            WifiStandard::Be,
            Band::Ghz5,
            160,
            2,
            -30.0,
            172.1 * 8.38 * 2.0 * 0.65,
        ),
        // ac at 2.4 GHz works as n (MCS 7 max, 40 MHz): 65 × 2.08 × 3 × 0.65.
        (
            WifiStandard::Ac,
            Band::Ghz2_4,
            160,
            3,
            -40.0,
            65.0 * 2.08 * 3.0 * 0.65,
        ),
    ];
    for (s, band, width, antennas, p, want) in cases {
        let got = mbps(&t, &Link::new(s, antennas, width, band), SENS, p);
        assert!(
            close(got, want),
            "{s:?} {band:?} {width} MHz: {got} != {want}"
        );
    }
}

#[test]
fn t32_streams_are_capped_by_the_standard() {
    let t = ThroughputTable::default();
    let eight = Link::new(WifiStandard::N, 8, 40, Band::Ghz5);
    let four = Link::new(WifiStandard::N, 4, 40, Band::Ghz5);
    assert_eq!(eight.streams, 4);
    assert_eq!(mbps(&t, &eight, SENS, -40.0), mbps(&t, &four, SENS, -40.0));
    assert_eq!(Link::new(WifiStandard::Ax, 16, 80, Band::Ghz5).streams, 8);
    assert_eq!(Link::new(WifiStandard::Be, 16, 80, Band::Ghz5).streams, 16);
    assert_eq!(Link::new(WifiStandard::Ax, 0, 80, Band::Ghz5).streams, 1);
}

#[test]
fn t33_a_custom_table_is_used() {
    let mut t = ThroughputTable {
        mac_efficiency: 1.0,
        ..ThroughputTable::default()
    };
    t.rate_20mhz_mbps.ax = vec![10.0; 12];
    assert_eq!(t.validate(), Ok(()));
    let link = Link::new(WifiStandard::Ax, 1, 20, Band::Ghz5);
    assert!(close(mbps(&t, &link, SENS, -40.0), 10.0));
}

#[test]
fn t34_ec12_invalid_tables_are_rejected_with_a_message() {
    let mut t = ThroughputTable::default();
    t.min_rssi_20mhz_dbm.swap(4, 5);
    let msg = t.validate().unwrap_err().to_string();
    assert!(
        msg.contains("min_rssi_20mhz_dbm") && msg.contains('5'),
        "{msg}"
    );
    let mut t = ThroughputTable::default();
    t.rate_20mhz_mbps.be[13] = f64::INFINITY;
    assert!(t.validate().is_err());
}

fn simulated() -> (wavemap_sim::FloorResult, SimRequest, wavemap_core::Project) {
    let prj = apartment_2br();
    let f = prj.floors[0].id;
    let scene = Scene::compile(prj.floor(f).expect("floor"));
    let req = SimRequest::from_project(&prj, f, Band::Ghz5).expect("request");
    let r = RayTracing2D
        .simulate_floor(&scene, &req, &JobControl::new())
        .expect("result");
    (r, req, prj)
}

#[test]
fn t35_cells_below_the_threshold_are_in_the_mask() {
    // Synthetic grid around the default -75 dBm threshold.
    let (mut r, _, _) = simulated();
    r.power_dbm[..4].copy_from_slice(&[-75.0, -75.01, -40.0, -40.0]);
    r.best_router[..4].copy_from_slice(&[0, 0, 0, NO_ROUTER]);
    let mask = dead_zone_mask(&r, -75.0);
    assert_eq!(&mask[..4], &[false, true, false, true]);

    // The reference apartment is small (-45..-24 dBm at 5 GHz): use a threshold inside it.
    let (r, _, _) = simulated();
    let mask = dead_zone_mask(&r, -40.0);
    let mut dead = 0;
    for (i, &d) in mask.iter().enumerate() {
        let below = r.best_router[i] == NO_ROUTER || f64::from(r.power_dbm[i]) < -40.0;
        assert_eq!(d, below, "cell {i}");
        dead += usize::from(d);
    }
    assert!(dead > 0 && dead < mask.len(), "{dead} of {}", mask.len());
}

#[test]
fn t36_changing_the_threshold_uses_the_stored_result() {
    let (r, req, prj) = simulated();
    let before = r.clone();
    let loose = dead_zone_mask(&r, -40.0);
    let strict = dead_zone_mask(&r, -35.0);
    assert_eq!(r, before, "the result is not touched");
    let n_loose = loose.iter().filter(|d| **d).count();
    let n_strict = strict.iter().filter(|d| **d).count();
    assert!(n_strict > n_loose);
    // A stricter threshold only adds dead cells.
    assert!(loose.iter().zip(&strict).all(|(a, b)| !a || *b));

    // Statistics follow the threshold too, from the same grid.
    let rooms = wavemap_core::rooms::detect_rooms(&prj.floors[0].walls);
    let inside = indoor_mask(&r, &rooms);
    // The grid spans the outer walls, so every cell centre is in a room here.
    assert!(inside.iter().all(|x| *x));
    assert!(indoor_mask(&r, &[]).iter().all(|x| *x));
    let grid = throughput_grid(
        &r,
        &req.links(),
        &prj.throughput,
        prj.settings.sensitivity_dbm,
    );
    let s_loose = coverage_stats(&r, &inside, -40.0, Some(&grid)).expect("stats");
    let s_strict = coverage_stats(&r, &inside, -35.0, Some(&grid)).expect("stats");
    assert!(s_strict.covered_fraction < s_loose.covered_fraction);
    assert_eq!(s_strict.median_dbm, s_loose.median_dbm);
    assert!(s_loose.mean_mbps.expect("mbps") > 0.0);
}
