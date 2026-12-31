/// Why a line could not be evaluated or solved.
#[inception::error]
pub enum SiError {
    #[code("si.geometry")]
    #[description("A dimension or a permittivity of the line is out of its domain.")]
    Geometry { field: &'static str },
    #[code("si.no_model")]
    #[description("No closed-form model covers this cross-section.")]
    NoModel,
    #[code("si.no_reference")]
    #[description("The signal layer has no reference plane above or below it.")]
    NoReference { layer: usize },
    #[code("si.layer")]
    #[description("The layer is not a copper layer of the list.")]
    Layer { layer: usize },
    #[code("si.not_in_line")]
    #[description("The line does not have the dimension or the mode asked for.")]
    NotInLine,
    /// `low` and `high` are the impedances reached within the bounds, in ohm.
    #[code("si.unreachable")]
    #[description("No value within the bounds reaches the target impedance.")]
    Unreachable { low: f64, high: f64 },
    #[code("si.section")]
    #[description("The cross-section for the field solver is malformed.")]
    Section { reason: &'static str },
}
