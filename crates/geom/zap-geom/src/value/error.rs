/// Why there is no such geometry. What a design writes wrongly is reported with the description of the error.
#[inception::error]
#[derive(Clone, PartialEq, Eq)]
pub enum GeomError {
    #[code("geom.out_of_range")]
    #[description("the geometry lies outside of plus or minus 2^60 nm")]
    OutOfRange,
    #[code("geom.too_few_points")]
    #[description("this needs more points that differ from each other")]
    TooFewPoints,
    #[code("geom.not_positive")]
    #[description("this size has to be larger than zero")]
    NotPositive,
    #[code("geom.radius_too_large")]
    #[description("the radius has to be between zero and half the shorter side")]
    RadiusTooLarge,
    #[code("geom.no_area")]
    #[description("the outline encloses no area")]
    NoArea,
    #[code("geom.many_outlines")]
    #[description("the area does not have exactly one outline")]
    ManyOutlines,
    #[code("geom.not_on_circle")]
    #[description("both ends of an arc have the same distance from its center, which is not zero")]
    NotOnCircle,
    #[code("geom.not_closed")]
    #[description("the outline does not end where it starts")]
    NotClosed,
    #[code("geom.tilted")]
    #[description("a solid that is swept along x or y turns by quarter turns only")]
    Tilted,
    #[code("geom.outside_curve")]
    #[description("a position on a curve is between 0 and 1")]
    OutsideCurve,
    #[code("geom.too_fine")]
    #[description("the geometry needs too many points")]
    TooFine,
    #[code("geom.model_mirrored")]
    #[description("an imported solid has no mirror image")]
    ModelMirrored,
    #[code("geom.model_without_coordinates")]
    #[description("a precompiled module cannot take an imported solid")]
    ModelWithoutCoordinates,
}

impl From<crate::poly::PolyError> for GeomError {
    fn from(error: crate::poly::PolyError) -> GeomError {
        use crate::poly::PolyErrorKind as P;
        match error.kind() {
            P::TooManySegments { .. } => GeomError::too_fine(),
            P::InvalidRadius { .. } | P::InvalidWidth { .. } => GeomError::not_positive(),
            P::EmptyPath => GeomError::too_few_points(),
            _ => GeomError::out_of_range(),
        }
    }
}
