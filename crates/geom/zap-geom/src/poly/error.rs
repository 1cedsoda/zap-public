/// Why the polygon kernel refused an operation. These are contract violations by the caller (a value that
/// the compiler should have checked); design findings are `zap_base::diag::Diagnostic`s instead.
#[inception::error]
#[derive(Clone, PartialEq, Eq)]
pub enum PolyError {
    #[code("poly.coordinate_out_of_range")]
    #[description("A coordinate lies outside the kernel range of plus or minus 2^60 nm.")]
    CoordinateOutOfRange { x: i64, y: i64 },
    #[code("poly.offset_out_of_range")]
    #[description("An offset, width or radius lies outside the kernel range of plus or minus 2^60 nm.")]
    OffsetOutOfRange { offset: i64 },
    #[code("poly.mesh_out_of_range")]
    #[description("The geometry grown by the offset or stroke would leave the polygon engine's range.")]
    MeshOutOfRange,
    #[code("poly.invalid_tolerance")]
    #[description("A chord tolerance must be at least 1 nm.")]
    InvalidTolerance { tolerance: i64 },
    #[code("poly.too_many_segments")]
    #[description("The chord tolerance is too fine for the radius; the arc would need too many segments.")]
    TooManySegments { radius: i64, tolerance: i64 },
    #[code("poly.invalid_radius")]
    #[description("A radius must be positive.")]
    InvalidRadius { radius: i64 },
    #[code("poly.invalid_width")]
    #[description("A width must be positive.")]
    InvalidWidth { width: i64 },
    #[code("poly.invalid_sweep")]
    #[description("An arc sweep must be non-zero and at most one full turn in either direction.")]
    InvalidSweep { sweep: i64 },
    #[code("poly.empty_path")]
    #[description("A path to stroke has no points.")]
    EmptyPath,
}
