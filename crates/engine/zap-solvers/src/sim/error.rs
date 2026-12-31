/// Why there is no simulation result. A failed assertion about a result is not one of these.
#[inception::error]
pub enum SimError {
    #[code("sim.schema")]
    #[description("The simulation message has a contract version this build does not read.")]
    Schema { found: u64 },
    #[code("sim.invalid")]
    #[description("The simulation request is not valid.")]
    Invalid { detail: String },
    #[code("sim.model_refused")]
    #[description("The model text holds more than definitions, or the definitions do not fit their use.")]
    ModelRefused { detail: String },
    #[code("sim.engine_missing")]
    #[description("The simulation engine is not installed, or its path is wrong.")]
    EngineMissing { program: String, detail: String },
    #[code("sim.engine_failed")]
    #[description("The simulation engine found no solution or stopped with an error.")]
    EngineFailed { detail: String },
    #[code("sim.timeout")]
    #[description("The simulation took longer than allowed and was stopped.")]
    Timeout { milliseconds: u64 },
    #[code("sim.bad_output")]
    #[description("The simulation engine's answer could not be read.")]
    BadOutput { detail: String },
    #[code("sim.encode")]
    #[description("A simulation message could not be written as JSON.")]
    Encode {
        #[caused_by]
        source: serde_json::Error,
    },
}

impl SimError {
    /// The values of the error as readable text, to follow the description.
    pub fn detail(&self) -> String {
        match self.kind() {
            SimErrorKind::Schema { found } => format!("version {found}, this build reads {}", super::SCHEMA),
            SimErrorKind::Invalid { detail }
            | SimErrorKind::ModelRefused { detail }
            | SimErrorKind::EngineFailed { detail }
            | SimErrorKind::BadOutput { detail } => detail.clone(),
            SimErrorKind::EngineMissing { program, detail } => format!("`{program}`: {detail}"),
            SimErrorKind::Timeout { milliseconds } => format!("after {milliseconds} ms"),
            SimErrorKind::Encode { source } => source.to_string(),
        }
    }
}
