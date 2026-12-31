/// Misuse of the SDK: a path that does not parse, an unknown unit, a parameter a code component cannot
/// read. A mistake in a design (a contradiction, an unknown component instantiated, a short) is never an
/// error: the compiler reports it as a diagnostic of [`crate::sdk::Resolved`].
#[inception::error]
#[derive(Clone, PartialEq, Eq)]
pub enum SdkError {
    #[code("sdk.invalid_path")]
    #[description("The text is not a path, or not the plain name a declaration needs.")]
    InvalidPath { text: String },
    #[code("sdk.invalid_name")]
    #[description("The name is not a Zap identifier, or the keys of a collection mix kinds.")]
    InvalidName { name: String },
    #[code("sdk.unknown_unit")]
    #[description("The compiler knows no unit with this spelling.")]
    UnknownUnit { suffix: String },
    #[code("sdk.mixed_dimensions")]
    #[description("A range or choice combines values of different dimensions.")]
    MixedDimensions { text: String },
    #[code("sdk.not_numeric")]
    #[description("A number with a decimal form was expected.")]
    NotNumeric { what: String, value: String },
    #[code("sdk.missing_top")]
    #[description("The top component of the design is not defined.")]
    MissingTop { name: String },
    #[code("sdk.unknown_component")]
    #[description("A code component is placed with a declaration the design does not define.")]
    UnknownComponent { name: String },
    #[code("sdk.not_a_port")]
    #[description(
        "Only a port of an instance of the same body, or of the component itself, can stay unconnected."
    )]
    NotAPort { path: String },
    #[code("sdk.missing_param")]
    #[description("The parameter has no value.")]
    MissingParam { name: String },
    #[code("sdk.wrong_param")]
    #[description("The parameter value has the wrong kind or dimension.")]
    WrongParam { name: String, value: String },
    #[code("sdk.recursion")]
    #[description("Code components nest deeper than the limit; a component probably places itself.")]
    Recursion { def: String, depth: u32 },
    #[code("sdk.world")]
    #[description("The generated source and the standard library could not be put into a world.")]
    World { message: String },
}
