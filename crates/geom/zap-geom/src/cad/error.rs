/// Why a STEP file did not become a model.
#[inception::error]
pub enum CadError {
    #[code("cad.schema")]
    #[description("The kernel's answer has a contract version this build does not read.")]
    Schema { found: u32 },
    #[code("cad.invalid")]
    #[description("The file or the tolerance cannot be given to the kernel.")]
    Invalid { detail: String },
    #[code("cad.engine_missing")]
    #[description("The CAD kernel is not installed, or its path is wrong.")]
    EngineMissing { program: String, detail: String },
    #[code("cad.engine_failed")]
    #[description("The CAD kernel could not read the file or stopped with an error.")]
    EngineFailed { detail: String },
    #[code("cad.timeout")]
    #[description("The import took longer than allowed and was stopped.")]
    Timeout { milliseconds: u64 },
    #[code("cad.bad_output")]
    #[description("The CAD kernel's answer could not be read.")]
    BadOutput { detail: String },
    #[code("cad.encode")]
    #[description("A message to the CAD kernel could not be written as JSON.")]
    Encode {
        #[caused_by]
        source: serde_json::Error,
    },
}

impl CadError {
    /// The values of the error as readable text, to follow the description.
    pub fn detail(&self) -> String {
        match self.kind() {
            CadErrorKind::Schema { found } => format!("version {found}, this build reads {}", super::SCHEMA),
            CadErrorKind::Invalid { detail }
            | CadErrorKind::EngineFailed { detail }
            | CadErrorKind::BadOutput { detail } => detail.clone(),
            CadErrorKind::EngineMissing { program, detail } => format!("`{program}`: {detail}"),
            CadErrorKind::Timeout { milliseconds } => format!("after {milliseconds} ms"),
            CadErrorKind::Encode { source } => source.to_string(),
        }
    }
}
