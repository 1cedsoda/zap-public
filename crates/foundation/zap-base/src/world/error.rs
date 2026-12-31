use inception::Inceptioned;

/// A path text that cannot be a project-relative virtual path.
#[inception::error]
#[derive(Clone, PartialEq, Eq)]
pub enum PathError {
    #[code("world.path_backslash")]
    #[description("The path contains a backslash; virtual paths use forward slashes only.")]
    Backslash { path: String },
    #[code("world.path_nul")]
    #[description("The path contains a NUL character.")]
    Nul { path: String },
    #[code("world.path_escapes_root")]
    #[description("The path leaves its root through `..`.")]
    EscapesRoot { path: String },
}

/// A text that is not a valid package name, package version, date or content hash.
#[inception::error]
#[derive(Clone, PartialEq, Eq)]
pub enum ParseError {
    #[code("world.package_name")]
    #[description("A package name is `namespace/name` with lowercase ASCII letters, digits, `-` and `_`.")]
    PackageName { text: String },
    #[code("world.package_version")]
    #[description("A package version is `major.minor.patch` without leading zeros.")]
    PackageVersion { text: String },
    #[code("world.date")]
    #[description("A date is a valid calendar day written `YYYY-MM-DD`.")]
    Date { text: String },
    #[code("world.hash")]
    #[description("A content hash is 64 lowercase hexadecimal digits.")]
    Hash { text: String },
}

/// Failure to see something outside the compiler through a `World`.
#[inception::error]
pub enum WorldError {
    #[code("world.invalid_path")]
    #[description("The path is not a valid virtual path.")]
    InvalidPath {
        #[caused_by(inception)]
        #[from]
        source: PathError,
    },
    #[code("world.not_found")]
    #[description("The file does not exist.")]
    NotFound { path: String },
    #[code("world.case_mismatch")]
    #[description("A file exists but its name on disk differs in upper and lower case from the path.")]
    CaseMismatch { path: String },
    #[code("world.outside_root")]
    #[description("The path is a symbolic link to a file outside the project or package directory.")]
    OutsideRoot { path: String },
    #[code("world.is_directory")]
    #[description("The path names a directory, not a file.")]
    IsDirectory { path: String },
    #[code("world.not_utf8")]
    #[description("The file is not valid UTF-8 text.")]
    NotUtf8 { path: String, valid_up_to: usize },
    #[code("world.unknown_file")]
    #[description("The file id was not assigned by this world.")]
    UnknownFile { file: u32 },
    #[code("world.duplicate_path")]
    #[description("Two files normalize to the same path.")]
    DuplicatePath { path: String },
    #[code("world.too_many_files")]
    #[description("The world has no file ids left.")]
    TooManyFiles,
    #[code("world.package_not_locked")]
    #[description("The package has no entry in the lock file.")]
    PackageNotLocked { name: String },
    #[code("world.package_missing")]
    #[description("The locked package version is not available in this world.")]
    PackageMissing { package: String },
    #[code("world.io")]
    #[description("Reading from the file system failed.")]
    Io {
        path: String,
        #[caused_by(inception)]
        source: Inceptioned<std::io::Error>,
    },
}
