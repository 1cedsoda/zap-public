use crate::field::FieldError;

/// Misuse of the propagation API. A contradiction or an exhausted budget is not an error: it is an
/// [`crate::resolve::Outcome`] with a diagnostic.
#[inception::error]
pub enum ResolveError {
    #[code("resolve.unknown_field")]
    #[description("The field id does not belong to this network.")]
    UnknownField { id: u32 },
    #[code("resolve.unknown_field_name")]
    #[description("No field with this name exists in the network.")]
    UnknownFieldName { name: String },
    #[code("resolve.duplicate_field")]
    #[description("A field with this name already exists in the network.")]
    DuplicateField { name: String },
    #[code("resolve.not_numeric")]
    #[description("An arithmetic relation mentions a field that is not a quantity.")]
    NotNumeric { field: String },
    #[code("resolve.dimension_mismatch")]
    #[description("The dimensions of the fields do not fit the relation.")]
    DimensionMismatch { relation: String },
    #[code("resolve.kind_mismatch")]
    #[description("The fields of the relation hold different kinds of values.")]
    KindMismatch { relation: String },
    #[code("resolve.coefficient_overflow")]
    #[description("A combined coefficient or exponent of the relation does not fit in 32 bits.")]
    CoefficientOverflow { relation: String },
    #[code("resolve.too_many")]
    #[description("The network has more fields, relations or events than an id can number.")]
    TooMany { what: String },
    #[code("resolve.field_statement")]
    #[description("The narrowing does not fit the kind of the field.")]
    FieldStatement {
        #[caused_by(inception)]
        source: FieldError,
    },
}
