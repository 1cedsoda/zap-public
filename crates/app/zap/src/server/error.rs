use std::path::Path;

/// Why the editor server could not run.
#[inception::error]
pub enum ServerError {
    #[code("server.io")]
    #[description("Reading or writing a file or directory failed.")]
    Io {
        path: String,
        #[caused_by]
        source: std::io::Error,
    },
    #[code("server.bind")]
    #[description("The address could not be listened on.")]
    Bind {
        address: String,
        #[caused_by]
        source: std::io::Error,
    },
    #[code("server.watch")]
    #[description("The project directory could not be watched.")]
    Watch {
        #[caused_by]
        source: notify::Error,
    },
    #[code("server.too_many_files")]
    #[description(
        "The project directory has more files than the server takes in; open the project's own directory."
    )]
    TooManyFiles { dir: String, limit: usize },
    #[code("server.random")]
    #[description("The system gave no random bytes for a token.")]
    Random {
        #[caused_by]
        source: getrandom::Error,
    },
    #[code("server.project")]
    #[description("The project or a project it depends on could not be read.")]
    Project {
        #[caused_by(inception)]
        source: zap_build::project::ProjectError,
    },
    #[code("server.date")]
    #[description("The date of the session is not known.")]
    Date {
        #[caused_by(inception)]
        source: crate::date::DateError,
    },
    #[code("server.editor")]
    #[description("The project could not be opened.")]
    Editor {
        #[caused_by(inception)]
        source: zap_session::editor::EditorError,
    },
}

impl ServerError {
    /// An I/O failure at `path`.
    #[track_caller]
    pub(crate) fn at(path: &Path, error: std::io::Error) -> ServerError {
        ServerError::io(path.display().to_string(), error)
    }
}
