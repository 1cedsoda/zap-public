use crate::field::FieldError;

/// Misuse of the model builder: the elaborator asked for something the type checker should have ruled out.
/// Mistakes in a design (shorts, unconnected pins) are not errors; they are diagnostics of the netlist.
#[inception::error]
pub enum ModelError {
    #[code("model.invalid_segment")]
    #[description("A path segment has no text form that reads back as the same segment.")]
    InvalidSegment { segment: String },
    #[code("model.duplicate_definition")]
    #[description("A component or interface with this name is already defined.")]
    DuplicateDefinition { name: String },
    #[code("model.duplicate_member")]
    #[description("A definition declares two members with the same name.")]
    DuplicateMember { owner: String, name: String },
    #[code("model.unknown_component")]
    #[description("No component with this name is defined.")]
    UnknownComponent { name: String },
    #[code("model.unknown_interface")]
    #[description("No interface with this name is defined.")]
    UnknownInterface { name: String },
    #[code("model.duplicate_path")]
    #[description("An object with this path already exists.")]
    DuplicatePath { path: String },
    #[code("model.missing_scope")]
    #[description("The instance that would contain this object does not exist.")]
    MissingScope { path: String },
    #[code("model.unknown_object")]
    #[description("No port, net or interface exists at this path.")]
    UnknownObject { path: String },
    #[code("model.unknown_instance")]
    #[description("No instance exists at this path.")]
    UnknownInstance { path: String },
    #[code("model.unknown_field")]
    #[description("No field exists at this path.")]
    UnknownField { path: String },
    #[code("model.shape_mismatch")]
    #[description("The two sides of the connection have different shapes.")]
    ShapeMismatch { left: String, right: String },
    #[code("model.field_statement")]
    #[description("The statement does not fit the kind of the field.")]
    FieldStatement {
        #[caused_by(inception)]
        source: FieldError,
    },
}
