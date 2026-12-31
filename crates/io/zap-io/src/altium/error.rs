/// Why an Altium file could not be read at all. What the import cannot carry over is a [`crate::kicad::Loss`] instead.
#[inception::error]
#[derive(Clone, PartialEq, Eq)]
pub enum AltiumError {
    #[code("altium.container")]
    #[description("The file is no OLE compound file, or a damaged one.")]
    Container { why: String },
    #[code("altium.format")]
    #[description("The file is not the Altium document that was expected.")]
    Format { expected: String },
    #[code("altium.record")]
    #[description("A record runs past the end of its stream.")]
    Record { stream: String, offset: usize },
}
