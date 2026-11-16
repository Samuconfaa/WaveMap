//! Integration tests of persistence and the router database (it-03):
//! T41-T45, T47-T50, E06, E15, E18.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use glam::DVec2;
use proptest::prelude::*;
use serde_json::{Value, json};
use wavemap_core::fixtures::apartment_2br;
use wavemap_core::persistence::{
    MAX_PROJECT_BYTES, PersistError, SCHEMA_VERSION, load_project, project_from_json,
    project_to_json, save_project,
};
use wavemap_core::router_db::{RouterCatalog, RouterDb, RouterDbError, RouterEntry};
use wavemap_core::{
    AntennaPattern, Material, OpeningKind, PerBand, Project, RouterSpec, WifiStandard,
};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

fn fixture(name: &str) -> String {
    std::fs::read_to_string(Path::new(FIXTURES).join(name)).expect("fixture exists")
}

/// Fresh empty directory under the system temp folder, removed on drop.
struct TmpDir(PathBuf);

impl TmpDir {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "wavemap-it03-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dump() -> Value {
    serde_json::from_str(&project_to_json(&apartment_2br()).unwrap()).unwrap()
}

/// A richer project: two floors, directional router, open door.
fn two_floor_project() -> Project {
    let mut prj = Project::new("two floors");
    let f0 = prj
        .add_floor("G", 0.0, Material::ReinforcedConcrete)
        .unwrap();
    let f1 = prj.add_floor("First", 3.0, Material::Wood).unwrap();
    let w = prj
        .add_wall(
            f1,
            DVec2::new(0.1, 0.2),
            DVec2::new(7.3, 0.2),
            Material::Glass,
            1.0,
        )
        .unwrap();
    prj.add_opening(
        f1,
        w,
        OpeningKind::Door,
        1.0,
        0.9,
        Material::Wood,
        4.0,
        true,
    )
    .unwrap();
    prj.add_room(f1, "Hall", DVec2::new(3.0, 1.0)).unwrap();
    let mut spec = RouterSpec::generic();
    spec.pattern = AntennaPattern::Directional {
        beamwidth_deg: 60.0,
        front_to_back_db: 15.0,
    };
    prj.add_router(f0, "R", DVec2::new(1.0, 1.0), 2.0, 45.0, spec)
        .unwrap();
    prj.attenuation
        .set_db_per_cm(Material::Brick, wavemap_core::Band::Ghz5, 1.23)
        .unwrap();
    prj.settings.grid_m = 0.1;
    prj
}

// ---- T41 -----------------------------------------------------------------------------------

#[test]
fn t41_round_trip_file_is_identical() {
    let dir = TmpDir::new();
    for (i, prj) in [apartment_2br(), two_floor_project()]
        .into_iter()
        .enumerate()
    {
        let path = dir.path(&format!("p{i}.wmap.json"));
        save_project(&prj, &path).unwrap();
        assert_eq!(load_project(&path).unwrap(), prj);
    }
}

#[test]
fn t41_saving_twice_replaces_the_file_and_leaves_no_temp_files() {
    let dir = TmpDir::new();
    let path = dir.path("p.wmap.json");
    save_project(&apartment_2br(), &path).unwrap();
    let second = two_floor_project();
    save_project(&second, &path).unwrap();
    assert_eq!(load_project(&path).unwrap(), second);
    let leftovers: Vec<_> = std::fs::read_dir(&dir.0)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(leftovers.len(), 1, "{leftovers:?}");
}

// ---- T42 / E06 -------------------------------------------------------------------------------

#[test]
fn t42_e06_old_schema_is_migrated_and_valid() {
    let old = fixture("project_v1_old.json");
    assert!(old.contains("\"schema_version\": 0"));
    let prj = project_from_json(&old).unwrap();
    assert_eq!(prj, apartment_2br());
    prj.check_integrity().unwrap();
    // Saving writes the latest version.
    let rewritten: Value = serde_json::from_str(&project_to_json(&prj).unwrap()).unwrap();
    assert_eq!(rewritten["schema_version"], SCHEMA_VERSION);
}

// ---- T43 -------------------------------------------------------------------------------------

#[test]
fn t43_future_schema_is_rejected_with_versions() {
    let err = project_from_json(&fixture("project_future.json")).unwrap_err();
    assert!(matches!(
        err,
        PersistError::FutureVersion {
            found: 99,
            supported: SCHEMA_VERSION
        }
    ));
    let msg = err.to_string();
    assert!(
        msg.contains("99") && msg.contains(&SCHEMA_VERSION.to_string()),
        "{msg}"
    );
}

// ---- T44 -------------------------------------------------------------------------------------

#[test]
fn t44_truncated_empty_and_binary_files_give_clear_errors() {
    let json = project_to_json(&apartment_2br()).unwrap();
    let dir = TmpDir::new();
    let cases: [(&str, Vec<u8>); 4] = [
        ("half", json.as_bytes()[..json.len() / 2].to_vec()),
        ("empty", Vec::new()),
        ("binary", vec![0xff, 0xfe, 0x00, 0x9f, 0x80]),
        ("array", b"[1, 2, 3]".to_vec()),
    ];
    for (name, bytes) in cases {
        let path = dir.path(name);
        std::fs::write(&path, bytes).unwrap();
        let err = load_project(&path).unwrap_err();
        assert!(matches!(err, PersistError::Corrupt(_)), "{name}: {err}");
        assert!(!err.to_string().is_empty());
    }
}

#[test]
fn t44_missing_file_names_the_path() {
    let dir = TmpDir::new();
    let path = dir.path("nope.wmap.json");
    let err = load_project(&path).unwrap_err();
    assert!(matches!(err, PersistError::Io { .. }));
    assert!(err.to_string().contains("nope.wmap.json"), "{err}");
}

#[test]
fn file_without_schema_version_is_not_a_project() {
    assert!(matches!(
        project_from_json(r#"{"name": "x"}"#),
        Err(PersistError::MissingVersion)
    ));
}

#[test]
fn file_over_the_size_limit_is_rejected() {
    let dir = TmpDir::new();
    let path = dir.path("huge.wmap.json");
    std::fs::write(&path, vec![b' '; (MAX_PROJECT_BYTES + 1) as usize]).unwrap();
    assert!(matches!(
        load_project(&path),
        Err(PersistError::TooLarge { .. })
    ));
}

// ---- T45 (atomic write error simulation lives in `persistence::tests`) ----------------------

#[test]
fn t45_failed_save_keeps_previous_file() {
    // Saving into a missing directory fails; saving a corrupt project fails *before* touching
    // the destination, so a previous good file survives.
    let dir = TmpDir::new();
    let path = dir.path("p.wmap.json");
    let good = apartment_2br();
    save_project(&good, &path).unwrap();
    let mut bad = apartment_2br();
    bad.floors[0].walls[0].thickness_cm = f64::NAN;
    assert!(save_project(&bad, &path).is_err());
    assert_eq!(load_project(&path).unwrap(), good);
    assert!(save_project(&good, &dir.path("missing/dir/p.json")).is_err());
}

// ---- E11 -------------------------------------------------------------------------------------

#[test]
fn e11_project_with_threshold_out_of_range_is_rejected() {
    for v in [-30.0, -120.0] {
        let mut d = dump();
        assert!(d["settings"].get("dead_zone_dbm").is_some(), "field name");
        d["settings"]["dead_zone_dbm"] = json!(v);
        let err = project_from_json(&d.to_string()).unwrap_err();
        assert!(matches!(err, PersistError::Invalid(_)), "{v}: {err}");
    }
}

// ---- E18 -------------------------------------------------------------------------------------

#[test]
fn e18_non_finite_and_out_of_range_values_are_rejected() {
    // Literal NaN / Infinity are not JSON.
    for lit in ["NaN", "Infinity", "-Infinity"] {
        let text = project_to_json(&apartment_2br()).unwrap().replacen(
            "\"elevation_m\": 0.0",
            &format!("\"elevation_m\": {lit}"),
            1,
        );
        assert!(project_from_json(&text).is_err(), "{lit}");
    }
    // Overflowing literal.
    let text = project_to_json(&apartment_2br()).unwrap().replacen(
        "\"elevation_m\": 0.0",
        "\"elevation_m\": 1e999",
        1,
    );
    assert!(project_from_json(&text).is_err());

    // Well-formed JSON with unacceptable values.
    type Mutation = fn(&mut Value);
    let mutations: [(&str, Mutation); 6] = [
        ("zero thickness", |v| {
            v["floors"][0]["walls"][0]["thickness_cm"] = json!(0.0)
        }),
        ("negative thickness", |v| {
            v["floors"][0]["walls"][0]["thickness_cm"] = json!(-3.0)
        }),
        ("huge coordinate", |v| {
            v["floors"][0]["walls"][0]["a"] = json!([1e12, 0.0])
        }),
        ("grid too small", |v| v["settings"]["grid_m"] = json!(0.001)),
        ("tx power 99", |v| {
            v["routers"][0]["spec"]["tx_power_dbm"]["ghz_5"] = json!(99.0)
        }),
        ("table value negative", |v| {
            v["tables"]["attenuation_db_per_cm"]["brick"]["ghz_5"] = json!(-1.0);
        }),
    ];
    for (name, mutate) in mutations {
        let mut v = dump();
        mutate(&mut v);
        let err = project_from_json(&v.to_string()).unwrap_err();
        assert!(matches!(err, PersistError::Invalid(_)), "{name}: {err}");
    }
}

#[test]
fn e18_broken_references_and_ids_are_rejected() {
    type Mutation = fn(&mut Value);
    let mutations: [(&str, Mutation); 5] = [
        ("opening on missing wall", |v| {
            v["floors"][0]["openings"][0]["wall"] = json!(9999)
        }),
        ("router on missing floor", |v| {
            v["routers"][0]["floor"] = json!(9999)
        }),
        ("duplicate id", |v| {
            let id = v["floors"][0]["walls"][0]["id"].clone();
            v["floors"][0]["walls"][1]["id"] = id;
        }),
        ("id not below next_id", |v| v["next_id"] = json!(1)),
        ("missing material in table", |v| {
            v["tables"]["reflection_loss_db"]
                .as_object_mut()
                .unwrap()
                .remove("glass");
        }),
    ];
    for (name, mutate) in mutations {
        let mut v = dump();
        mutate(&mut v);
        let err = project_from_json(&v.to_string()).unwrap_err();
        assert!(matches!(err, PersistError::Invalid(_)), "{name}: {err}");
    }
}

#[test]
fn unknown_enum_value_is_a_structure_error() {
    let mut v = dump();
    v["floors"][0]["walls"][0]["material"] = json!("titanium");
    assert!(matches!(
        project_from_json(&v.to_string()),
        Err(PersistError::Corrupt(_))
    ));
}

// ---- E15 -------------------------------------------------------------------------------------

fn material() -> impl Strategy<Value = Material> {
    prop::sample::select(Material::ALL.to_vec())
}

prop_compose! {
    fn wall_spec()(
        x0 in -1000.0..1000.0f64, y0 in -1000.0..1000.0f64,
        x1 in -1000.0..1000.0f64, y1 in -1000.0..1000.0f64,
        m in material(), t in 0.1..200.0f64,
    ) -> (DVec2, DVec2, Material, f64) {
        (DVec2::new(x0, y0), DVec2::new(x1, y1), m, t)
    }
}

proptest! {
    /// E15: random projects survive save/load unchanged, and re-serialising is byte-identical.
    #[test]
    fn e15_json_round_trip(
        walls in prop::collection::vec(wall_spec(), 0..20),
        grid in 0.05..1.0f64,
        att in 0.0..100.0f64,
        elev in -50.0..500.0f64,
        with_router in any::<bool>(),
    ) {
        let mut prj = Project::new("prop");
        let f = prj.add_floor("F", elev, Material::Brick).unwrap();
        let mut first_wall = None;
        for (a, b, m, t) in walls {
            let id = prj.add_wall(f, a, b, m, t).unwrap();
            first_wall.get_or_insert(id);
        }
        if let Some(w) = first_wall {
            prj.add_opening(f, w, OpeningKind::Window, 0.3, 1.1, Material::Glass, 1.0, false).unwrap();
        }
        prj.settings.grid_m = grid;
        prj.attenuation.set_db_per_cm(Material::Wood, wavemap_core::Band::Ghz2_4, att).unwrap();
        if with_router {
            let mut spec = RouterSpec::generic();
            spec.tx_power_dbm = PerBand { ghz2_4: 17.5, ghz5: 22.25 };
            prj.add_router(f, "R", DVec2::new(1.5, 2.5), 1.5, 90.0, spec).unwrap();
        }
        let json = project_to_json(&prj).unwrap();
        let back = project_from_json(&json).unwrap();
        prop_assert_eq!(&back, &prj);
        prop_assert_eq!(project_to_json(&back).unwrap(), json);
    }
}

// ---- T47 -------------------------------------------------------------------------------------

#[test]
fn t47_embedded_db_loads_with_valid_entries() {
    let (cat, warnings) = RouterCatalog::load(None);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(cat.builtin_version(), 1);
    let ids: Vec<_> = cat.builtin().iter().map(|r| r.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "generic-wifi4-2x2",
            "generic-wifi5-3x3",
            "generic-wifi6-4x4",
            "generic-wifi6-2x2",
            "generic-wifi7-4x4"
        ]
    );
    for r in cat.builtin() {
        r.to_spec().validate().unwrap();
        assert_eq!(r.vendor, "Generic");
    }
    assert_eq!(
        cat.find("generic-wifi6-4x4").unwrap().standard,
        WifiStandard::Ax
    );
}

// ---- T48 / T50 -------------------------------------------------------------------------------

#[test]
fn t48_t50_invalid_entries_are_discarded_with_a_warning_and_the_rest_loads() {
    let (db, warnings) =
        RouterDb::parse(&fixture("routers_invalid.json"), &Default::default()).unwrap();
    let kept: Vec<_> = db.routers.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(kept, ["ok-1", "ok-2"]);
    assert_eq!(warnings.len(), 6, "{warnings:#?}");
    let reason_of = |id: &str| {
        warnings
            .iter()
            .find(|w| w.id.as_deref() == Some(id))
            .map(|w| w.reason.clone())
            .unwrap_or_else(|| panic!("no warning for {id}"))
    };
    assert!(reason_of("bad-tx0").contains("tx_power_dbm.ghz_2_4"));
    assert!(reason_of("bad-nostd").contains("standard")); // T50
    assert!(reason_of("bad-notx").contains("tx_power_dbm"));
    assert!(reason_of("bad-ant").contains("antennas"));
    assert!(reason_of("bad-std").contains("wifi9"));
    assert!(warnings.iter().any(|w| w.reason.contains("repeated"))); // duplicate ok-1
    assert!(warnings.iter().all(|w| w.index.is_some()));
}

#[test]
fn t48_valid_fixture_has_no_warnings() {
    let (db, warnings) =
        RouterDb::parse(&fixture("routers_valid.json"), &Default::default()).unwrap();
    assert!(warnings.is_empty());
    assert_eq!(db.routers.len(), 3);
    assert_eq!(
        db.get("t-c").unwrap().channel_width_mhz,
        PerBand {
            ghz2_4: 20,
            ghz5: 80
        }
    );
    // Default widths apply when the entry has none.
    assert_eq!(
        db.get("t-a").unwrap().channel_width_mhz,
        PerBand {
            ghz2_4: 40,
            ghz5: 160
        }
    );
}

#[test]
fn router_db_file_level_errors() {
    let none = Default::default();
    assert!(RouterDb::parse("{ nope", &none).is_err());
    assert!(RouterDb::parse(r#"{"routers": []}"#, &none).is_err());
    assert!(RouterDb::parse(r#"{"db_version": 1}"#, &none).is_err());
    assert!(matches!(
        RouterDb::parse(r#"{"db_version": 7, "routers": []}"#, &none),
        Err(RouterDbError::FutureVersion { found: 7, .. })
    ));
}

// ---- T49 -------------------------------------------------------------------------------------

fn my_entry(id: &str) -> RouterEntry {
    RouterEntry {
        id: id.into(),
        vendor: "Me".into(),
        model: "My router".into(),
        standard: WifiStandard::Ac,
        antennas: 3,
        tx_power_dbm: PerBand {
            ghz2_4: 18.0,
            ghz5: 21.0,
        },
        antenna_gain_dbi: 2.5,
        channel_width_mhz: PerBand {
            ghz2_4: 20,
            ghz5: 80,
        },
    }
}

#[test]
fn t49_custom_entry_survives_a_restart() {
    let dir = TmpDir::new();
    let path = dir.path("cfg/user_routers.json"); // folder does not exist yet
    let (mut cat, w) = RouterCatalog::load(Some(path.clone()));
    assert!(w.is_empty());
    cat.add_user(my_entry("mine-1")).unwrap();

    let (cat2, w2) = RouterCatalog::load(Some(path.clone())); // "restart"
    assert!(w2.is_empty(), "{w2:?}");
    assert_eq!(cat2.user(), [my_entry("mine-1")]);
    assert!(cat2.find("mine-1").is_some());
    assert_eq!(cat2.all().count(), 6);

    let mut cat2 = cat2;
    cat2.remove_user("mine-1").unwrap();
    let (cat3, _) = RouterCatalog::load(Some(path));
    assert!(cat3.user().is_empty());
}

#[test]
fn user_db_rules_are_enforced() {
    let dir = TmpDir::new();
    let path = dir.path("user.json");
    let (mut cat, _) = RouterCatalog::load(Some(path.clone()));
    // cannot override a built-in id, nor repeat a user id
    assert!(matches!(
        cat.add_user(my_entry("generic-wifi6-4x4")),
        Err(RouterDbError::DuplicateId(_))
    ));
    cat.add_user(my_entry("a")).unwrap();
    assert!(matches!(
        cat.add_user(my_entry("a")),
        Err(RouterDbError::DuplicateId(_))
    ));
    // invalid entries are refused with the reason
    let mut zero = my_entry("z");
    zero.tx_power_dbm.ghz5 = 0.0;
    assert!(
        matches!(cat.add_user(zero), Err(RouterDbError::InvalidEntry(m)) if m.contains("tx_power"))
    );
    // built-ins cannot be removed
    assert!(matches!(
        cat.remove_user("generic-wifi6-4x4"),
        Err(RouterDbError::NotFound(_))
    ));
    assert_eq!(cat.user().len(), 1);
}

#[test]
fn user_db_overriding_a_builtin_id_in_the_file_is_discarded() {
    let dir = TmpDir::new();
    let path = dir.path("user.json");
    let mut db = RouterDb::empty();
    db.routers.push(my_entry("generic-wifi6-4x4"));
    db.routers.push(my_entry("fine"));
    std::fs::write(&path, db.to_json().unwrap()).unwrap();
    let (cat, warnings) = RouterCatalog::load(Some(path));
    assert_eq!(cat.user().len(), 1);
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].reason.contains("built-in"));
}

#[test]
fn unreadable_user_db_is_reported_and_never_overwritten() {
    let dir = TmpDir::new();
    let path = dir.path("user.json");
    std::fs::write(&path, "{ damaged").unwrap();
    let (mut cat, warnings) = RouterCatalog::load(Some(path.clone()));
    assert_eq!(warnings.len(), 1);
    assert_eq!(cat.builtin().len(), 5); // app still starts with the built-ins
    assert!(matches!(
        cat.add_user(my_entry("x")),
        Err(RouterDbError::UserDbUnreadable)
    ));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ damaged");
}

#[test]
fn placing_a_catalogue_router_keeps_a_spec_copy_in_the_project() {
    // Task 7: the project stores a copy of the specs used, so it opens without the catalogue.
    let (cat, _) = RouterCatalog::load(None);
    let spec = cat.find("generic-wifi7-4x4").unwrap().to_spec();
    let mut prj = Project::new("p");
    let f = prj.add_floor("G", 0.0, Material::Wood).unwrap();
    prj.add_router(f, "R", DVec2::new(1.0, 1.0), 1.5, 0.0, spec.clone())
        .unwrap();
    let back = project_from_json(&project_to_json(&prj).unwrap()).unwrap();
    assert_eq!(back.routers[0].spec, spec);
}

#[test]
fn t33_custom_throughput_table_survives_a_round_trip() {
    let mut prj = apartment_2br();
    prj.throughput.mac_efficiency = 0.5;
    prj.throughput.rate_20mhz_mbps.ax[0] = 9.0;
    let back = project_from_json(&project_to_json(&prj).unwrap()).unwrap();
    assert_eq!(back.throughput, prj.throughput);
}

#[test]
fn t34_ec12_invalid_throughput_table_in_a_file_is_rejected() {
    type Mutation = fn(&mut Value);
    let mutations: [(&str, Mutation); 4] = [
        ("thresholds not increasing", |v| {
            v["tables"]["throughput"]["min_rssi_20mhz_dbm"][2] = json!(-90.0)
        }),
        ("rates decreasing", |v| {
            v["tables"]["throughput"]["rate_20mhz_mbps"]["n"][4] = json!(1.0)
        }),
        ("negative rate", |v| {
            v["tables"]["throughput"]["rate_20mhz_mbps"]["be"][0] = json!(-6.5)
        }),
        ("efficiency above 1", |v| {
            v["tables"]["throughput"]["mac_efficiency"] = json!(1.5)
        }),
    ];
    for (name, mutate) in mutations {
        let mut v = dump();
        mutate(&mut v);
        let err = project_from_json(&v.to_string()).unwrap_err();
        assert!(matches!(err, PersistError::Invalid(_)), "{name}: {err}");
    }
    let mut v = dump();
    v["tables"]["throughput"]["min_rssi_20mhz_dbm"][2] = json!(-90.0);
    let msg = project_from_json(&v.to_string()).unwrap_err().to_string();
    assert!(msg.contains("min_rssi_20mhz_dbm"), "{msg}");
}
