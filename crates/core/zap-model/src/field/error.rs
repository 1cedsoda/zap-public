/// Misuse of the field API. Contradictions between statements are not errors (see [`crate::field::Conflict`]).
#[inception::error]
pub enum FieldError {
    #[code("field.kind_mismatch")]
    #[description("The two value sets are of different kinds and cannot be combined.")]
    KindMismatch { left: String, right: String },
    #[code("field.dim_mismatch")]
    #[description("The two quantities have different dimensions.")]
    DimMismatch { left: String, right: String },
    #[code("field.prefer_kind")]
    #[description("This preference applies only to quantities.")]
    PreferKind { set: String },
    #[code("field.empty_candidate")]
    #[description("An empty set cannot be scored.")]
    EmptyCandidate,
}
