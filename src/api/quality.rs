//! Read-only signed-volume diagnostics for linear tetrahedra.

use std::path::{Path, PathBuf};

use crate::conversion::{Format, Omission, Options};
use crate::core::{CellKind, Mesh, Result};

use super::validate::read_source;

/// Relative signed-volume threshold below which a `Tet4` cell is collapsed.
///
/// A `Tet4` cell is collapsed when `|V| <= TET4_COLLAPSE_TOLERANCE * L_max^3`,
/// where `V` is its signed volume and `L_max` is its longest edge length.
pub const TET4_COLLAPSE_TOLERANCE: f64 = 1e-12;

/// Signed-volume findings for the `Tet4` cells of one source mesh.
///
/// Each list contains element IDs from the supported source projection, sorted
/// in ascending numeric order. When the source supplies supported element IDs,
/// the reader preserves them exactly. When it assigns IDs, such as for VTK or
/// VTU without original cell IDs, the report includes the source notice.
/// The check is read-only and covers only linear tetrahedra.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tet4VolumeReport {
    /// Checked source path.
    pub path: PathBuf,
    /// Detected or explicitly selected source format.
    pub format: Format,
    /// Number of `Tet4` cells checked; cells of other kinds are not counted.
    pub tetrahedra: usize,
    /// Element IDs of non-collapsed `Tet4` cells with negative signed volume.
    pub inverted_ids: Vec<u64>,
    /// Element IDs of `Tet4` cells with effectively zero signed volume.
    pub collapsed_ids: Vec<u64>,
    /// Source projection notices, including any fallback to generated element IDs.
    pub omissions: Vec<Omission>,
}

/// Check linear tetrahedron (`Tet4`) signed volumes without modifying the mesh.
///
/// Node order follows the source `Tet4` corner order (`CTETRA` `G1..G4`, VTK
/// type 10, Gmsh type 4), mapped to positions `p0, p1, p2, p3`. Signed volume is
/// `V = det([p1 - p0, p2 - p0, p3 - p0]) / 6`: the unit tetrahedron with vertices
/// `(0,0,0), (1,0,0), (0,1,0), (0,0,1)` has `V = 1/6`, and swapping any two
/// corners negates `V`. This matches positive `CTETRA` volume orientation and
/// outward boundary face winding.
///
/// A cell is **collapsed** when its signed volume is effectively zero relative
/// to its size: `|V| <= TET4_COLLAPSE_TOLERANCE * L_max^3`, where `L_max` is the
/// longest of its six edge lengths (four coincident points give `L_max = 0` and
/// `V = 0`). Both sides scale as length cubed. The check evaluates them in
/// dimensionless coordinates to avoid underflow or overflow at extreme scales.
/// Collapse is tested first, and remaining cells with `V < 0` are reported as
/// **inverted**, so each offending ID appears in at most one list.
///
/// Cells of other topologies are ignored. Connectivity and coordinates are
/// never modified. Source options such as `input_format` and OP2/PCH mesh
/// companions are read the same way as [`validate`]; structural projection
/// rules still apply (repeated node indices in one cell fail at read time).
///
/// [`validate`]: crate::validate
///
/// # Errors
///
/// Returns a source format, option, I/O, size-limit, or projection error.
///
/// # Examples
///
/// ```
/// use caexfer::{Options, check_tet4_volumes};
///
/// let dir = std::env::temp_dir().join(format!("caexfer-tet4-doc-{}", std::process::id()));
/// std::fs::create_dir_all(&dir)?;
/// let path = dir.join("tet.bdf");
/// std::fs::write(
///     &path,
///     "GRID,1,,0.,0.,0.\nGRID,2,,1.,0.,0.\nGRID,3,,0.,1.,0.\nGRID,4,,0.,0.,1.\nCTETRA,7,1,1,3,2,4\n",
/// )?;
/// let report = check_tet4_volumes(&path, &Options::default())?;
/// assert_eq!(report.tetrahedra, 1);
/// assert_eq!(report.inverted_ids, vec![7]);
/// assert!(report.collapsed_ids.is_empty());
/// std::fs::remove_dir_all(&dir)?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn check_tet4_volumes(path: impl AsRef<Path>, options: &Options) -> Result<Tet4VolumeReport> {
    let path = path.as_ref();
    let read = read_source(path, options)?;
    let (tetrahedra, inverted_ids, collapsed_ids) = tet4_offenders(&read.dataset.mesh);
    Ok(Tet4VolumeReport {
        path: path.to_path_buf(),
        format: read.format,
        tetrahedra,
        inverted_ids,
        collapsed_ids,
        omissions: read.omissions,
    })
}

fn normalized_vertices(vertices: [[f64; 3]; 4]) -> Option<[[f64; 3]; 4]> {
    let origin = vertices[0];
    let relative_to_origin = |factor: f64| {
        vertices
            .map(|vertex| std::array::from_fn(|axis| vertex[axis] * factor - origin[axis] * factor))
    };
    let mut relative = relative_to_origin(1.0);
    if relative.iter().flatten().any(|edge| !edge.is_finite()) {
        // Halve before subtracting when finite coordinates span more than f64::MAX.
        relative = relative_to_origin(0.5);
    }
    let scale = relative
        .iter()
        .flatten()
        .map(|edge| edge.abs())
        .fold(0.0_f64, f64::max);
    if scale == 0.0 {
        return None;
    }
    Some(relative.map(|vertex| vertex.map(|component| component / scale)))
}

#[must_use]
fn signed_volume(points: &[[f64; 3]; 4]) -> f64 {
    let [p0, p1, p2, p3] = *points;
    let edge01 = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
    let edge02 = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
    let edge03 = [p3[0] - p0[0], p3[1] - p0[1], p3[2] - p0[2]];
    (edge01[0] * (edge02[1] * edge03[2] - edge02[2] * edge03[1])
        - edge01[1] * (edge02[0] * edge03[2] - edge02[2] * edge03[0])
        + edge01[2] * (edge02[0] * edge03[1] - edge02[1] * edge03[0]))
        / 6.0
}

#[must_use]
fn longest_edge(points: &[[f64; 3]; 4]) -> f64 {
    const EDGES: [(usize, usize); 6] = [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)];
    EDGES
        .iter()
        .map(|&(first, second)| {
            let dx = points[first][0] - points[second][0];
            let dy = points[first][1] - points[second][1];
            let dz = points[first][2] - points[second][2];
            (dx * dx + dy * dy + dz * dz).sqrt()
        })
        .fold(0.0_f64, f64::max)
}

#[must_use]
fn tet4_offenders(mesh: &Mesh) -> (usize, Vec<u64>, Vec<u64>) {
    let mut tetrahedra = 0;
    let mut inverted_ids = Vec::new();
    let mut collapsed_ids = Vec::new();
    for cell in &mesh.cells {
        if cell.kind != CellKind::Tet4 {
            continue;
        }
        tetrahedra += 1;
        let vertices = std::array::from_fn(|i| mesh.points[cell.connectivity[i]].position);
        let Some(vertices) = normalized_vertices(vertices) else {
            collapsed_ids.push(cell.id);
            continue;
        };
        let volume = signed_volume(&vertices);
        let threshold = TET4_COLLAPSE_TOLERANCE * longest_edge(&vertices).powi(3);
        if volume.abs() <= threshold {
            collapsed_ids.push(cell.id);
        } else if volume < 0.0 {
            inverted_ids.push(cell.id);
        }
    }
    inverted_ids.sort_unstable();
    collapsed_ids.sort_unstable();
    (tetrahedra, inverted_ids, collapsed_ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Cell, Point};

    fn unit_vertices() -> [[f64; 3]; 4] {
        [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ]
    }

    #[test]
    fn unit_swapped_and_coplanar_signed_volumes() {
        let unit = unit_vertices();
        assert!((signed_volume(&unit) - 1.0 / 6.0).abs() < 1e-15);
        assert!((longest_edge(&unit) - 2.0_f64.sqrt()).abs() < 1e-15);

        let swap_ab = [unit[1], unit[0], unit[2], unit[3]];
        assert!((signed_volume(&swap_ab) + 1.0 / 6.0).abs() < 1e-15);
        assert!(signed_volume(&swap_ab) < 0.0);

        let swap_bc = [unit[0], unit[2], unit[1], unit[3]];
        assert!((signed_volume(&swap_bc) + 1.0 / 6.0).abs() < 1e-15);

        let coplanar = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.5, 0.5, 0.0],
        ];
        assert!(signed_volume(&coplanar).abs() < 1e-15);
    }

    #[test]
    fn offenders_use_original_ids_relative_scale_and_leave_mesh_unchanged() {
        let coords = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, 0.0, 0.0],
            [1.0e-5, 0.0, 0.0],
            [0.0, 1.0e-5, 0.0],
            [0.0, 0.0, 1.0e-5],
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.5, 0.5, 0.0],
            [5.0, 0.0, 0.0],
            [6.0, 0.0, 0.0],
            [5.0, 1.0, 0.0],
            [5.25, 0.25, -1.0e-14],
            [2.0, 2.0, 2.0],
            [2.0, 2.0, 2.0],
            [2.0, 2.0, 2.0],
            [2.0, 2.0, 2.0],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [10.0, 0.0, 0.0],
            [11.0, 0.0, 0.0],
            [10.0, 1.0, 0.0],
        ];
        let points = coords
            .into_iter()
            .enumerate()
            .map(|(index, position)| Point {
                id: u64::try_from(index + 1).unwrap(),
                position,
            })
            .collect();
        let raw_cells = [
            (12_u64, CellKind::Tet4, vec![20, 21, 22, 23]),
            (7, CellKind::Tet4, vec![0, 1, 2, 3]),
            (9_007_199_254_740_999, CellKind::Tet4, vec![12, 13, 14, 15]),
            (40, CellKind::Tet4, vec![8, 9, 10, 11]),
            (3, CellKind::Tet4, vec![4, 5, 6, 7]),
            (9_007_199_254_740_993, CellKind::Tet4, vec![0, 2, 1, 3]),
            (55, CellKind::Tet4, vec![16, 17, 18, 19]),
            (99, CellKind::Triangle3, vec![24, 25, 26]),
        ];
        let cells = raw_cells
            .into_iter()
            .map(|(id, kind, connectivity)| Cell {
                id,
                kind,
                connectivity,
                property_id: None,
            })
            .collect();
        let mesh = Mesh {
            points,
            cells,
            node_sets: Vec::new(),
            cell_sets: Vec::new(),
        };
        mesh.validate().unwrap();
        let snapshot = mesh.clone();

        let (tetrahedra, inverted, collapsed) = tet4_offenders(&mesh);
        assert_eq!(mesh, snapshot);
        assert_eq!(tetrahedra, 7);
        assert_eq!(inverted, vec![12, 9_007_199_254_740_993]);
        assert_eq!(collapsed, vec![40, 55, 9_007_199_254_740_999]);

        let small_valid = [
            [0.0, 0.0, 0.0],
            [1.0e-5, 0.0, 0.0],
            [0.0, 1.0e-5, 0.0],
            [0.0, 0.0, 1.0e-5],
        ];
        assert!(signed_volume(&small_valid).abs() < 1e-12);
        assert!(!inverted.contains(&3));
        assert!(!collapsed.contains(&3));
    }

    #[test]
    fn empty_mesh_has_no_tetrahedra_or_findings() {
        let (count, inverted, collapsed) = tet4_offenders(&Mesh::default());
        assert_eq!(count, 0);
        assert!(inverted.is_empty());
        assert!(collapsed.is_empty());
    }
}
