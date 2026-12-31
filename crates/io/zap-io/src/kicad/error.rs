/// Why a KiCad file could not be read at all. What the import cannot carry over is a [`crate::kicad::Loss`]
/// instead; a design that is merely odd (an unannotated reference, a dangling wire) imports.
#[inception::error]
#[derive(Clone, PartialEq, Eq)]
pub enum KicadError {
    #[code("kicad.syntax")]
    #[description("The file is not a well-formed S-expression.")]
    Syntax { offset: usize, expected: String },
    #[code("kicad.format")]
    #[description("The S-expression is not the KiCad file kind that was expected.")]
    Format { expected: String, found: String },
    #[code("kicad.missing_sheet")]
    #[description("A hierarchical sheet names a file that the loader does not have.")]
    MissingSheet { file: String },
}
