//! Black-box checks for `check_tet4_volumes` through the public library API.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use caexfer::{Format, Options, Stage, TET4_COLLAPSE_TOLERANCE, check_tet4_volumes, validate};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "caexfer-tet4-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write_bdf(dir: &Scratch, name: &str, body: &str) -> PathBuf {
    let path = dir.path(name);
    std::fs::write(
        &path,
        format!("$ Synthetic analytic Tet4 test fixture.\n{body}"),
    )
    .unwrap();
    path
}

fn mixed_deck() -> &'static str {
    concat!(
        "GRID,1,,0.,0.,0.\n",
        "GRID,2,,1.,0.,0.\n",
        "GRID,3,,0.,1.,0.\n",
        "GRID,4,,0.,0.,1.\n",
        "GRID,5,,0.5,0.5,0.\n",
        "GRID,11,,0.,0.,0.\n",
        "GRID,12,,1.0E-5,0.,0.\n",
        "GRID,13,,0.,1.0E-5,0.\n",
        "GRID,14,,0.,0.,1.0E-5\n",
        "GRID,21,,0.,0.,0.\n",
        "GRID,22,,1.,0.,0.\n",
        "GRID,23,,0.,1.,0.\n",
        "GRID,24,,0.2,0.2,1.0E-14\n",
        "CTETRA,20,1,1,3,2,4\n",
        "CTETRA,10,1,1,2,3,4\n",
        "CTETRA,30,1,1,2,3,5\n",
        "CTETRA,40,1,11,12,13,14\n",
        "CTETRA,5,1,21,22,23,24\n",
        "CTETRA,9007199254740993,1,2,1,3,4\n",
        "CTRIA3,60,1,1,2,3\n",
        "CROD,61,1,1,2\n",
    )
}

#[test]
fn reports_inverted_and_collapsed_original_ids_without_side_effects() {
    let scratch = Scratch::new();
    let path = write_bdf(&scratch, "mixed.bdf", mixed_deck());
    let before_bytes = std::fs::read(&path).unwrap();

    let report = check_tet4_volumes(&path, &Options::default()).unwrap();
    assert_eq!(report.path, path);
    assert_eq!(report.format, Format::Bdf);
    assert_eq!(report.tetrahedra, 6);
    assert_eq!(report.inverted_ids, vec![20, 9_007_199_254_740_993]);
    assert_eq!(report.collapsed_ids, vec![5, 30]);

    let valid_small_only = check_tet4_volumes(
        write_bdf(
            &scratch,
            "small-valid.bdf",
            concat!(
                "GRID,11,,0.,0.,0.\n",
                "GRID,12,,1.0E-5,0.,0.\n",
                "GRID,13,,0.,1.0E-5,0.\n",
                "GRID,14,,0.,0.,1.0E-5\n",
                "CTETRA,40,1,11,12,13,14\n",
            ),
        ),
        &Options::default(),
    )
    .unwrap();
    assert_eq!(valid_small_only.tetrahedra, 1);
    assert!(valid_small_only.inverted_ids.is_empty());
    assert!(valid_small_only.collapsed_ids.is_empty());

    assert_eq!(std::fs::read(&path).unwrap(), before_bytes);

    let structural = validate(&path, &Options::default()).unwrap();
    assert!(structural.passed);
    assert_eq!(structural.cells, 8);
}

#[test]
fn non_tetrahedron_meshes_and_input_format_override() {
    let scratch = Scratch::new();
    let tri_only = write_bdf(
        &scratch,
        "tri-only.bdf",
        "GRID,1,,0.,0.,0.\nGRID,2,,1.,0.,0.\nGRID,3,,0.,1.,0.\nCTRIA3,88,1,1,2,3\n",
    );
    let empty_report = check_tet4_volumes(&tri_only, &Options::default()).unwrap();
    assert_eq!(empty_report.tetrahedra, 0);
    assert!(empty_report.inverted_ids.is_empty());
    assert!(empty_report.collapsed_ids.is_empty());

    let dat_path = write_bdf(&scratch, "mesh.xyz", mixed_deck());
    assert_eq!(
        check_tet4_volumes(&dat_path, &Options::default())
            .unwrap_err()
            .code,
        "E_FORMAT"
    );
    let override_options = Options {
        input_format: Some(Format::Bdf),
        ..Options::default()
    };
    let overridden = check_tet4_volumes(&dat_path, &override_options).unwrap();
    assert_eq!(overridden.format, Format::Bdf);
    assert_eq!(overridden.tetrahedra, 6);
}

#[test]
fn extreme_finite_coordinates_preserve_tet4_orientation() {
    let scratch = Scratch::new();
    for (origin, extent) in [(0.0, 1e-110), (0.0, 1e110), (-1e308, 1e308)] {
        let deck = format!(
            concat!(
                "GRID,1,,{origin:.17E},0.,0.\n",
                "GRID,2,,{extent:.17E},0.,0.\n",
                "GRID,3,,{origin:.17E},{extent:.17E},0.\n",
                "GRID,4,,{origin:.17E},0.,{extent:.17E}\n",
                "CTETRA,41,1,1,2,3,4\n",
                "CTETRA,42,1,1,3,2,4\n",
            ),
            origin = origin,
            extent = extent,
        );
        let path = write_bdf(&scratch, "extreme.bdf", &deck);
        let report = check_tet4_volumes(path, &Options::default()).unwrap();
        assert_eq!(report.tetrahedra, 2);
        assert_eq!(
            report.inverted_ids,
            [42],
            "origin {origin:e}, extent {extent:e}"
        );
        assert!(
            report.collapsed_ids.is_empty(),
            "origin {origin:e}, extent {extent:e}: {:?}",
            report.collapsed_ids
        );
    }
}

#[test]
fn relative_tolerance_boundary_separates_collapsed_from_inverted() {
    let l_max_cubed = 2.0_f64 * 2.0_f64.sqrt();
    let outside_h = -(6.0 * (2.0 * TET4_COLLAPSE_TOLERANCE) * l_max_cubed);
    let inside_h = -(6.0 * (0.5 * TET4_COLLAPSE_TOLERANCE) * l_max_cubed);
    let deck = format!(
        concat!(
            "GRID,1,,0.,0.,0.\n",
            "GRID,2,,1.,0.,0.\n",
            "GRID,3,,0.,1.,0.\n",
            "GRID,4,,0.25,0.25,{outside:.17E}\n",
            "GRID,5,,0.,0.,10.\n",
            "GRID,6,,1.,0.,10.\n",
            "GRID,7,,0.,1.,10.\n",
            "GRID,8,,0.25,0.25,{inside:.17E}\n",
            "CTETRA,101,1,1,2,3,4\n",
            "CTETRA,102,1,5,6,7,8\n",
        ),
        outside = outside_h + 0.0,
        inside = inside_h + 10.0,
    );
    let scratch = Scratch::new();
    let path = write_bdf(&scratch, "boundary.bdf", &deck);
    let report = check_tet4_volumes(&path, &Options::default()).unwrap();
    assert_eq!(report.tetrahedra, 2);
    assert_eq!(report.inverted_ids, vec![101]);
    assert_eq!(report.collapsed_ids, vec![102]);
}

#[test]
fn vtk_findings_distinguish_original_and_generated_element_ids() {
    let scratch = Scratch::new();
    let path = scratch.path("tet.vtk");
    let geometry = concat!(
        "# vtk DataFile Version 3.0\n",
        "Inverted tetrahedron\n",
        "ASCII\n",
        "DATASET UNSTRUCTURED_GRID\n",
        "POINTS 4 double\n0 0 0\n1 0 0\n0 1 0\n0 0 1\n",
        "CELLS 1 5\n4 0 2 1 3\n",
        "CELL_TYPES 1\n10\n",
    );
    let options = Options::default();
    std::fs::write(&path, geometry).unwrap();
    let generated = check_tet4_volumes(&path, &options).unwrap();
    assert_eq!(generated.inverted_ids, [1]);
    assert!(generated.omissions.iter().any(|item| {
        item.stage == Stage::Source && item.detail.contains("no original cell IDs")
    }));

    let ids = "CELL_DATA 1\nSCALARS nastran_element_id unsigned_long 1\nLOOKUP_TABLE default\n9007199254740993\n";
    std::fs::write(&path, format!("{geometry}{ids}")).unwrap();
    let original = check_tet4_volumes(&path, &options).unwrap();
    assert_eq!(original.inverted_ids, [9_007_199_254_740_993]);
    assert!(
        original
            .omissions
            .iter()
            .all(|item| !item.detail.contains("no original cell IDs"))
    );
}

#[test]
fn propagates_source_and_option_errors() {
    let scratch = Scratch::new();
    let missing = scratch.path("absent.bdf");
    assert_eq!(
        check_tet4_volumes(&missing, &Options::default())
            .unwrap_err()
            .code,
        "E_IO"
    );

    let path = write_bdf(&scratch, "options.bdf", mixed_deck());
    let bad_option = Options {
        mesh: Some(PathBuf::from("companion.bdf")),
        ..Options::default()
    };
    assert_eq!(
        check_tet4_volumes(&path, &bad_option).unwrap_err().code,
        "E_USAGE"
    );
    let tiny_limit = Options {
        max_bytes: 16,
        ..Options::default()
    };
    assert!(check_tet4_volumes(Path::new(&path), &tiny_limit).is_err());
}
