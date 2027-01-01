# Rust library guide

`caexfer` is one Rust package with a library and a CLI. It requires Rust 1.86
or newer. Add the published library with `cargo add caexfer`.

The public library has four file operations:

| Operation | Result |
| --- | --- |
| `caexfer::validate(input, &options)` | Source subset counts, source notices, and a `passed` verdict |
| `caexfer::convert(input, output, &options)` | A newly installed output file and a typed conversion report |
| `caexfer::preview(input, output, &options)` | Destination-specific dry projection or a grid work estimate; no output file |
| `caexfer::check_tet4_volumes(input, &options)` | `Tet4` count, sorted element IDs of inverted and collapsed tetrahedra, and source notices |

The `core`, `conversion`, and format adapter modules are implementation details.
All four operations infer formats from filename extensions; set `Options.input_format`
when the input suffix is ambiguous. The output suffix chooses the writer.
`Format`, `MshVersion`, `Options`, report types, and `Error` are public support
types. See [format limits](SUPPORT.md) for what each route can carry.

## Validate a file

```rust
use caexfer::{Options, Result, validate};

fn main() -> Result<()> {
    let report = validate("model.bdf", &Options::default())?;
    println!("{} points, {} cells, {} fields", report.points, report.cells, report.fields);
    for omission in &report.omissions {
        eprintln!("Omission: {}", omission.detail);
    }
    Ok(())
}
```

Ordinary validation passes when the source can be projected into caexfer's
supported mesh-and-fields subset, even if the report lists omissions or
assumptions. For OP2/PCH with a non-BDF companion mesh, validation reports an
unverified basic-frame assumption without requiring acceptance. Set
`Options.strict = true` to make any notice set `report.passed = false`.
Parse, I/O, size-limit, and unsafe-projection failures return an `Error`. A
passing report does not validate a full solver model or establish that a
particular destination can represent the source. Use `preview(input, output,
&options)` for a proposed route.

## Check Tet4 signed volumes

`check_tet4_volumes(input, &options)` inspects only linear tetrahedra (`Tet4`)
and leaves `validate` and CLI output unchanged. It reads the source through
the same supported-subset reader and `Options` handling as `validate`.

```rust
use caexfer::{Options, Result, check_tet4_volumes};

fn main() -> Result<()> {
    let report = check_tet4_volumes("volume.bdf", &Options::default())?;
    println!("{} Tet4 cells", report.tetrahedra);
    println!("inverted: {:?}", report.inverted_ids);
    println!("collapsed: {:?}", report.collapsed_ids);
    Ok(())
}
```

Node order is the source corner order (`CTETRA` `G1..G4`, VTK type 10, Gmsh
type 4), giving positions `p0, p1, p2, p3`. Signed volume is
`V = det([p1 - p0, p2 - p0, p3 - p0]) / 6`, so `(0,0,0), (1,0,0), (0,1,0), (0,0,1)`
has `V = 1/6` and swapping any two corners negates `V`. A cell is collapsed
when `|V| <= TET4_COLLAPSE_TOLERANCE * L_max^3` (`TET4_COLLAPSE_TOLERANCE` is
`1e-12` and `L_max` is the longest of its six edge lengths). Because the rule
is scale-invariant, a small but well-shaped tetrahedron is not mistaken for a
collapsed one. Collapse is tested first, so `inverted_ids` (`V < 0` outside the
collapse band) and `collapsed_ids` never share an ID.

The report sorts the projected `u64` element IDs in ascending numeric order.
Supported source IDs are preserved exactly. For sources without supported
original IDs, such as VTK or VTU without an original cell ID array, the reader
assigns one-based IDs and records the fallback in `report.omissions`. Other
cell types are excluded from `tetrahedra` and both findings lists.
The check is read-only: it never modifies connectivity or coordinates, and
never creates or replaces a file. Structural projection errors (such as a
repeated node index inside one cell) still return `Err(Error)`. An empty
finding only means no checked `Tet4` cell met the collapsed or inverted
criteria above; it does not label the mesh good. The exact criterion is in
the [format support contract](SUPPORT.md#tet4-signed-volume-diagnostic).

## Convert a file

```rust
use caexfer::{Options, Result, convert};

fn main() -> Result<()> {
    let report = convert("results.frd", "results.vtu", &Options {
        accept_omissions: true,
        ..Options::default()
    })?;
    for item in &report.omissions {
        eprintln!("{}: {}", item.stage.name(), item.detail);
    }
    Ok(())
}
```

Conversion writes to an exclusive temporary file beside the destination,
flushes and syncs it, then installs a new destination name. It never overwrites
an existing path. Source, conversion, or acceptance failures leave no output
file. The destination filesystem must support hard links. `Error.code` is the
stable machine-readable failure identifier; message wording is not stable.

The report records source and destination omissions and explicit assumptions.
The default refuses to install a conversion with any unaccepted notice.
`accept_omissions` accepts source and destination losses. A specific assumption
requires its matching option: `assume_basic_frame`, `zero_missing_rotations`, or
`accept_synthetic_zero`. `accept_all` accepts every notice. These options do not
override parsing, coordinate-system, representability, or I/O errors.

For voxel output, `ConversionReport.voxel_grid` contains the grid dimensions
and occupied cell count. Mesh or STL input needs `infill_shape: Some(InfillShape::Hex8)`
and an explicit `infill_unit_size`;
VTI/VOX input already defines a grid. For example:

```rust
use caexfer::{InfillShape, Options, Result, convert};

fn main() -> Result<()> {
    let report = convert("examples/donut.stl", "donut.vti", &Options {
        infill_shape: Some(InfillShape::Hex8),
        infill_unit_size: Some(0.25),
        accept_omissions: true,
        ..Options::default()
    })?;
    assert_eq!(report.voxel_grid, Some(([26, 26, 7], 1859)));
    convert("donut.vti", "donut-roundtrip.stl", &Options {
        accept_omissions: true,
        ..Options::default()
    })?;
    Ok(())
}
```

Voxel grids carry occupancy, not interpolated solver values. Converting to VOX
also omits physical origin and spacing; check `report.omissions` before using
the output as geometry at a particular scale.

`Options.match_grid` can name a supported VTI occupancy file. Its origin,
spacing, and dimensions become the mesh voxelization grid; infill flags must
be omitted. The source surface must fit entirely within the reference bounds.
The reference occupancy values are not copied. `preview` checks this geometry
and estimates cell count and maximum sampling work without building occupancy:

```rust
use caexfer::{InfillShape, Options, Result, preview};

fn main() -> Result<()> {
    let plan = preview("examples/donut.stl", "donut.vti", &Options {
        infill_shape: Some(InfillShape::Hex8),
        infill_unit_size: Some(0.25),
        ..Options::default()
    })?;
    let grid = plan.voxel_estimate.expect("voxel plan");
    println!("{} cells, up to {} triangle checks", grid.cells, grid.triangle_checks);
    Ok(())
}
```

For other conversion routes, preview runs the same writer into a discard
stream and returns exact source and destination notices without installing a
file. Voxel previews stop before ray sampling and return source notices only;
`PreviewReport.complete` distinguishes these cases. Check
`PreviewReport.limit` for resolution or VOX-axis limits.

## Options for special routes

| Option | Purpose |
| --- | --- |
| `input_format` | Override source extension detection with a `Format` value |
| `mesh` | Matching mesh path for OP2 or PCH input; original node IDs are required |
| `assume_basic_frame` | Accept basic-frame coordinates and displacements for conversion with a non-BDF companion |
| `subcase`, `step` | Select an OP2/PCH result; `step` also selects an FRD or Exodus step |
| `msh_version` | Select MSH 2.2 output; default is 4.1 |
| `infill_shape`, `infill_unit_size` | Paired meshing options: `InfillShape::{Tet4, Hex8, Wedge6, Pyramid5}` and a positive size in source units. Tet4 uses Gmsh; the others split occupied cubes on a size-spaced grid. Mesh-to-VTI/VOX requires `Hex8`. |
| `match_grid` | Existing VTI grid to supply origin, spacing, and dimensions for Hex8 mesh voxelization |
| `smooth_iterations` | Number of surface smoothing cycles (1–50) for VTI/VOX to STL; default 0 leaves voxel faces exact |
| `surface` | Extract external triangles from a volume mesh before writing a mesh format |
| `gmsh` | Optional path to the Gmsh executable; default is `gmsh` on `PATH` |
| `max_bytes` | Bound the input and companion mesh reads; default is 256 MiB |
| `zero_missing_rotations` | Accept float zero for missing OP2 R1/R2/R3 components |
| `accept_synthetic_zero` | Accept a labeled all-zero OP2 result from result-free BDF or INP geometry |
| `mesh_output` | Write a separate geometry companion for OP2 output at the requested path |

For example, PCH results need a matching BDF mesh and may need result selection:

```rust
use caexfer::{Options, Result, convert};

fn main() -> Result<()> {
    let report = convert("results.pch", "displacements.vtu", &Options {
        mesh: Some("model.bdf".into()),
        subcase: Some(1),
        accept_omissions: true,
        ..Options::default()
    })?;
    println!("{} fields", report.fields);
    Ok(())
}
```

When `mesh_output` is set for OP2 output, both files are staged before either
is installed. The returned `ConversionReport.mesh_output` contains the companion
path, format, and separate omissions. Two file installs cannot be atomic: an
error during the second install can leave the first completed OP2 file in place.
The error names that file and the retained, completed companion file. Check
the destination before installing or deleting the retained file.

BDF output and INP output are geometry exchange decks, not complete runnable
solver models. No units are inferred. Keep the source file whenever omitted
solver data, precision, metadata, or frame information matters.
