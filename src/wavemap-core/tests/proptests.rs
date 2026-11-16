//! Property tests of the measurement CSV parser (it-12). The JSON round trip (E15) lives in
//! `persistence_cases.rs` and the geometry properties (E16) in `geometry.rs`.

use proptest::prelude::*;
use wavemap_core::Band;
use wavemap_core::fixtures::apartment_2br;
use wavemap_core::measurements::{MAX_ROWS, parse_measurements};

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Any input gives a value or an error, never a panic; every row is accounted for once.
    #[test]
    fn arbitrary_bytes_never_panic(data in proptest::collection::vec(any::<u8>(), 0..512)) {
        let prj = apartment_2br();
        if let Ok(set) = parse_measurements(&data, &prj) {
            let mut lines: Vec<usize> = set
                .accepted
                .iter()
                .map(|m| m.line)
                .chain(set.rejected.iter().map(|r| r.line))
                .collect();
            let n = lines.len();
            lines.sort_unstable();
            lines.dedup();
            prop_assert_eq!(lines.len(), n, "a line reported twice");
            prop_assert!(lines.iter().all(|&l| l >= 2), "data lines start after the header");
            prop_assert!(n <= MAX_ROWS);
        }
    }

    /// Text that looks like a CSV with random cells: same guarantees.
    #[test]
    fn random_cells_never_panic(
        rows in proptest::collection::vec(
            proptest::collection::vec("[-0-9a-zA-Z., \"]{0,8}", 0..7),
            0..30,
        )
    ) {
        let mut text = String::from("x,y,floor,dbm,band\n");
        for r in &rows {
            text.push_str(&r.join(","));
            text.push('\n');
        }
        let _ = parse_measurements(text.as_bytes(), &apartment_2br());
    }

    /// Valid measurements inside the rooms are all accepted with their exact values, in order.
    #[test]
    fn valid_rows_are_accepted_unchanged(
        pts in proptest::collection::vec(
            (0.5f64..5.5, 0.5f64..7.5, -100.0f64..-20.0, any::<bool>()),
            1..40,
        )
    ) {
        let mut text = String::from("band,dbm,floor,y,x\r\n");
        for (x, y, dbm, five) in &pts {
            let band = if *five { "5GHz" } else { "2.4" };
            text.push_str(&format!("{band},{dbm},0,{y},{x}\r\n"));
        }
        let set = parse_measurements(text.as_bytes(), &apartment_2br()).expect("valid file");
        prop_assert!(set.rejected.is_empty(), "{:?}", set.rejected);
        prop_assert_eq!(set.accepted.len(), pts.len());
        for (i, (m, (x, y, dbm, five))) in set.accepted.iter().zip(&pts).enumerate() {
            prop_assert_eq!(m.line, i + 2);
            prop_assert_eq!(m.position.x, *x);
            prop_assert_eq!(m.position.y, *y);
            prop_assert_eq!(m.dbm, *dbm);
            prop_assert_eq!(m.band, if *five { Band::Ghz5 } else { Band::Ghz2_4 });
        }
    }
}
