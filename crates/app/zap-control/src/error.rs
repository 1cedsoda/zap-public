use std::path::Path;

/// Why something about hosted sessions could not be done.
#[inception::error]
pub enum ControlError {
    #[code("control.unknown_session")]
    #[description("There is no such session.")]
    UnknownSession { id: String },
    #[code("control.repo_not_allowed")]
    #[description("The repository is not one this server opens (`--repo`).")]
    RepoNotAllowed { repo: String },
    #[code("control.bad_request")]
    #[description("The request cannot be carried out as it is.")]
    BadRequest { reason: String },
    #[code("control.too_many_sessions")]
    #[description("There are as many sessions as this server keeps; remove one first.")]
    TooManySessions { limit: usize },
    #[code("control.unauthorized")]
    #[description("Log in, or send a token of this server (Authorization: Bearer).")]
    Unauthorized {},
    #[code("control.forbidden")]
    #[description("This is not allowed.")]
    Forbidden { reason: String },
    /// What the other service of this server answered, passed on.
    #[code("control.refused")]
    #[description("The control service refused.")]
    Refused {
        status: u16,
        code: String,
        message: String,
    },
    #[code("control.limit")]
    #[description("Something took more time, memory or space than it may.")]
    Limit { reason: String },
    #[code("control.git")]
    #[description("Git failed.")]
    Git { command: String, output: String },
    #[code("control.git_refused")]
    #[description("The session's commits are not pushed.")]
    GitRefused { reason: String },
    #[code("control.backend")]
    #[description("The sandbox or process of the session failed.")]
    Backend { reason: String },
    #[code("control.e2b")]
    #[description("The sandbox service refused or did not answer.")]
    Sandbox {
        #[caused_by]
        source: e2b::Error,
    },
    #[code("control.editor")]
    #[description("The editor server of the session did not answer as expected.")]
    Editor { reason: String },
    #[code("control.store")]
    #[description("The session database failed.")]
    Store {
        #[caused_by]
        source: rusqlite::Error,
    },
    #[code("control.io")]
    #[description("Reading, writing or running something failed.")]
    Io {
        what: String,
        #[caused_by]
        source: std::io::Error,
    },
    #[code("control.config")]
    #[description("The configuration is not usable.")]
    Config { reason: String },
    #[code("control.request")]
    #[description("A service of this server could not be reached.")]
    Request {
        #[caused_by]
        source: reqwest::Error,
    },
}

pub type Result<T, E = ControlError> = std::result::Result<T, E>;

impl ControlError {
    #[track_caller]
    pub(crate) fn at(path: &Path, source: std::io::Error) -> ControlError {
        ControlError::io(path.display().to_string(), source)
    }

    /// The HTTP status it is answered with.
    pub fn status(&self) -> u16 {
        match self.kind() {
            ControlErrorKind::Unauthorized {} => 401,
            ControlErrorKind::Forbidden { .. } | ControlErrorKind::RepoNotAllowed { .. } => 403,
            ControlErrorKind::UnknownSession { .. } => 404,
            ControlErrorKind::BadRequest { .. } => 400,
            ControlErrorKind::TooManySessions { .. } | ControlErrorKind::GitRefused { .. } => 409,
            ControlErrorKind::Refused { status, .. } => *status,
            ControlErrorKind::Git { .. }
            | ControlErrorKind::Backend { .. }
            | ControlErrorKind::Sandbox { .. }
            | ControlErrorKind::Limit { .. }
            | ControlErrorKind::Editor { .. }
            | ControlErrorKind::Request { .. } => 502,
            ControlErrorKind::Store { .. }
            | ControlErrorKind::Io { .. }
            | ControlErrorKind::Config { .. } => 500,
        }
    }
    /// What people and programs are told: the code, the description and the detail that is not in it.
    pub fn answer(&self) -> (String, String) {
        if let ControlErrorKind::Refused { code, message, .. } = self.kind() {
            return (code.clone(), message.clone());
        }
        let detail = match self.kind() {
            ControlErrorKind::Unauthorized {} => return (self.code().to_owned(), self.to_string()),
            ControlErrorKind::Refused { message, .. } => message.clone(),
            ControlErrorKind::UnknownSession { id } => id.clone(),
            ControlErrorKind::RepoNotAllowed { repo } => repo.clone(),
            ControlErrorKind::TooManySessions { limit } => limit.to_string(),
            ControlErrorKind::Git { command, output } => format!("git {command}: {output}"),
            ControlErrorKind::Forbidden { reason } => reason.clone(),
            ControlErrorKind::BadRequest { reason }
            | ControlErrorKind::GitRefused { reason }
            | ControlErrorKind::Backend { reason }
            | ControlErrorKind::Limit { reason }
            | ControlErrorKind::Editor { reason }
            | ControlErrorKind::Config { reason } => reason.clone(),
            ControlErrorKind::Sandbox { source } => source.to_string(),
            ControlErrorKind::Store { source } => source.to_string(),
            ControlErrorKind::Io { what, source } => format!("{what}: {source}"),
            ControlErrorKind::Request { source } => source.to_string(),
        };
        (self.code().to_owned(), format!("{self} ({detail})"))
    }
}
