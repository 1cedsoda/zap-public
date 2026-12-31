use inception::Inceptioned;

/// Why the language server stopped. A broken design is never one of these: it is diagnostics.
#[inception::error]
pub enum ServerError {
    #[code("lsp.protocol")]
    #[description("The exchange with the client broke the language server protocol.")]
    Protocol {
        #[caused_by]
        source: lsp_server::ProtocolError,
    },
    #[code("lsp.json")]
    #[description("A message could not be converted to or from JSON.")]
    Json {
        #[caused_by]
        source: serde_json::Error,
    },
    #[code("lsp.disconnected")]
    #[description("The client closed the connection while the server was sending.")]
    Disconnected,
    #[code("lsp.io")]
    #[description("Reading the project or talking over standard input and output failed.")]
    Io {
        path: String,
        #[caused_by(inception)]
        source: Inceptioned<std::io::Error>,
    },
    #[code("lsp.project")]
    #[description("The project or a project it depends on could not be read.")]
    Project {
        #[caused_by(inception)]
        source: zap_build::project::ProjectError,
    },
    #[code("lsp.date")]
    #[description("The date of the session is not known.")]
    Date {
        #[caused_by(inception)]
        source: crate::date::DateError,
    },
    #[code("lsp.world")]
    #[description("The project files could not be put into a world.")]
    World {
        #[caused_by(inception)]
        source: zap_base::world::WorldError,
    },
}
