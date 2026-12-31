//! The JSON Schema of `zap.toml` ([`manifest_schema`]): what the project form of the editor shows, with the choices
//! of this build (lints, rule codes).
//!
//! Written here and not derived from the readers' types: those are read key by key to put a warning at the
//! offending text ([`zap_lang::project::Manifest`]), and most of what a form needs (which lints and design rules
//! exist) is data of several crates. A test holds the schema and the readers together.
//!
//! The text keeps the order written here, which is the order a form shows.

use zap_base::files::{FileKind, Renderer};
use zap_base::grid::{GridStyle, LengthUnit};
use zap_lang::code::CodeLimits;
use zap_lang::lint::{Group, Level};
use zap_lang::project::PackageKind;
use zap_lang::query::eval::Steps;

/// A JSON value as text.
struct Json(String);

fn text(value: &str) -> Json {
    Json(serde_json::Value::from(value).to_string())
}

fn list(items: impl IntoIterator<Item = Json>) -> Json {
    let items: Vec<String> = items.into_iter().map(|j| j.0).collect();
    Json(format!("[{}]", items.join(",")))
}

fn object<'a>(entries: impl IntoIterator<Item = (&'a str, Json)>) -> Json {
    let entries: Vec<String> = entries
        .into_iter()
        .map(|(key, value)| format!("{}:{}", text(key).0, value.0))
        .collect();
    Json(format!("{{{}}}", entries.join(",")))
}

fn string(description: &str) -> Json {
    object([("type", text("string")), ("description", text(description))])
}

fn string_or(description: &str, default: &str) -> Json {
    object([
        ("type", text("string")),
        ("description", text(description)),
        ("default", text(default)),
    ])
}

fn whole(description: &str, default: u64, most: u64) -> Json {
    object([
        ("type", text("integer")),
        ("description", text(description)),
        ("default", Json(default.to_string())),
        ("minimum", Json("1".to_owned())),
        ("maximum", Json(most.to_string())),
    ])
}
fn choice<'a>(description: &str, default: Option<&str>, values: impl IntoIterator<Item = &'a str>) -> Json {
    let mut entries = vec![
        ("type", text("string")),
        ("description", text(description)),
        ("enum", list(values.into_iter().map(text))),
    ];
    entries.extend(default.map(|d| ("default", text(d))));
    object(entries)
}

/// A table with these keys and no others.
fn table<'a>(description: &str, properties: impl IntoIterator<Item = (&'a str, Json)>) -> Json {
    object([
        ("type", text("object")),
        ("description", text(description)),
        ("properties", object(properties)),
        ("additionalProperties", Json("false".to_owned())),
    ])
}

/// A table whose keys the user names.
fn map(description: &str, value: Json) -> Json {
    object([
        ("type", text("object")),
        ("description", text(description)),
        ("additionalProperties", value),
    ])
}

fn kinds() -> Json {
    let kind = || {
        choice(
            "What the package brings.",
            None,
            PackageKind::ALL.map(PackageKind::name),
        )
    };
    object([(
        "oneOf",
        list([kind(), object([("type", text("array")), ("items", kind())])]),
    )])
}

/// Each way says which one commit or directory it is, so each needs all of its keys.
fn dependency() -> Json {
    let variant = |title: &str, keys: &[(&'static str, &str, &str)]| {
        let property = |(key, about, example): &(&'static str, &str, &str)| {
            let value = object([
                ("type", text("string")),
                ("description", text(about)),
                ("examples", list([text(example)])),
            ]);
            (*key, value)
        };
        object([
            ("title", text(title)),
            ("type", text("object")),
            ("properties", object(keys.iter().map(property))),
            ("required", list(keys.iter().map(|(key, ..)| text(key)))),
            ("additionalProperties", Json("false".to_owned())),
        ])
    };
    let git = (
        "git",
        "The address of a Git repository.",
        "https://example.org/radio.git",
    );
    object([(
        "oneOf",
        list([
            variant(
                "Path",
                &[("path", "A project on disk, relative to this one.", "../shared")],
            ),
            variant(
                "Git tag",
                &[git, ("tag", "The tag to use; the lock keeps its commit.", "v1.4")],
            ),
            variant(
                "Git commit",
                &[
                    git,
                    (
                        "rev",
                        "The commit to use: seven or more of its digits.",
                        "4f2c9e1",
                    ),
                ],
            ),
        ]),
    )])
}

fn levels() -> impl Iterator<Item = &'static str> {
    Level::ALL.iter().map(Level::as_str)
}

/// The level of a finding: allowing one needs a reason.
fn code_level(description: &str) -> Json {
    let reason = object([
        ("title", text("With a reason")),
        ("type", text("object")),
        (
            "properties",
            object([
                ("level", choice("What a finding is.", None, levels())),
                ("reason", string("Why; needed to allow it.")),
            ]),
        ),
        ("required", list([text("level")])),
        ("additionalProperties", Json("false".to_owned())),
    ]);
    let plain = object([
        ("title", text("Level")),
        ("type", text("string")),
        ("enum", list(["warn", "deny"].map(text))),
    ]);
    object([
        ("description", text(description)),
        ("oneOf", list([plain, reason])),
    ])
}

fn lints() -> Json {
    let mut entries = vec![("all", choice("Every lint.", None, levels()))];
    for group in Group::ALL {
        let about = match group {
            Group::Style => "How the source is written.",
        };
        entries.push((group.as_str(), choice(about, None, levels())));
    }
    for lint in zap_lang::lint::registry::ALL {
        entries.push((
            lint.name,
            choice(lint.description, Some(lint.default.as_str()), levels()),
        ));
    }
    for code in zap_lang::lint::registry::LEVELED {
        entries.push((code.as_str(), code_level("A finding about the design.")));
    }
    for code in &zap_rules::drc::codes::ALL {
        entries.push((code.as_str(), code_level("A design rule of the board.")));
    }
    table(
        "How findings are reported: `allow`, `warn` or `deny`, for all lints, a group or one.",
        entries,
    )
}

/// What the canvases of a view start with. The defaults of the steps are the editor's own
/// (`zap_client::grid::GridSettings::built_in`).
fn grid(description: &str, step: &str, snap: &str) -> Json {
    table(
        description,
        [
            ("step", string_or("The finest step of the grid.", step)),
            ("snap", string_or("What positions are rounded to.", snap)),
            (
                "style",
                choice(
                    "How the grid is drawn.",
                    Some(GridStyle::Dots.name()),
                    [GridStyle::Dots, GridStyle::Lines].map(GridStyle::name),
                ),
            ),
            (
                "unit",
                choice(
                    "The unit of the rulers.",
                    Some(LengthUnit::Mm.name()),
                    LengthUnit::ALL.map(LengthUnit::name),
                ),
            ),
            (
                "visible",
                object([
                    ("type", text("boolean")),
                    ("description", text("Whether the grid is shown.")),
                    ("default", Json("true".to_owned())),
                ]),
            ),
        ],
    )
}

fn editor() -> Json {
    let general = ["preview", "code"];
    let mut kinds = vec![(
        "default",
        choice("Files of every other kind.", Some("preview"), general),
    )];
    for kind in FileKind::ALL {
        let Some(key) = kind.key() else { continue };
        let names = general.into_iter().chain(
            kind.renderers(true)
                .iter()
                .filter(|r| **r != Renderer::Code)
                .map(|r| r.name()),
        );
        kinds.push((key, choice(&format!("How {} open.", kind.plural()), None, names)));
    }
    let every = object([
        ("title", text("Every file")),
        ("type", text("string")),
        ("enum", list(general.map(text))),
    ]);
    let per_kind = object([
        ("title", text("Per kind")),
        ("type", text("object")),
        ("properties", object(kinds)),
        ("additionalProperties", Json("false".to_owned())),
    ]);
    table(
        "Editor preferences.",
        [
            (
                "open",
                object([
                    ("description", text("What a click on a file opens.")),
                    ("default", text("preview")),
                    ("oneOf", list([every, per_kind])),
                ]),
            ),
            (
                "grid",
                table(
                    "What the canvases start with; a window may choose otherwise.",
                    [
                        ("schematic", grid("The schematic.", "2.54mm", "1.27mm")),
                        ("board", grid("The board.", "0.1mm", "0.1mm")),
                    ],
                ),
            ),
        ],
    )
}

/// The JSON Schema (draft 2020-12) of `zap.toml`, as JSON text.
pub fn manifest_schema() -> String {
    object([
        ("$schema", text("https://json-schema.org/draft/2020-12/schema")),
        ("title", text("zap.toml")),
        ("type", text("object")),
        (
            "properties",
            object([
                (
                    "default_context",
                    string("The context a build uses when none is named."),
                ),
                (
                    "package",
                    table(
                        "The package.",
                        [
                                ("name", string("The name of the project.")),
                                (
                                    "main",
                                    string_or(
                                        "The file the project is built from.",
                                        zap_lang::project::DEFAULT_MAIN,
                                    ),
                                ),
                                ("version", string("The version of the package.")),
                                ("kind", kinds()),
                        ],
                    ),
                ),
                (
                    "dependencies",
                    map("Projects whose files `use` reads, by name.", dependency()),
                ),
                (
                    "std",
                    table(
                        "The standard library.",
                        [(
                            "path",
                            string("A directory of std files instead of the built-in ones."),
                        )],
                    ),
                ),
                (
                    "style",
                    table(
                        "How the source is written.",
                        [(
                            "spelling",
                            choice(
                                "Whether symbols such as `Ω` and `±` are written as ASCII.",
                                Some("keep"),
                                ["keep", "ascii", "unicode"],
                            ),
                        )],
                    ),
                ),
                ("lints", lints()),
                (
                    "limits",
                    table(
                        "What the build may use.",
                        [
                            (
                                "steps",
                                whole("Steps of the design, and of each check over it.", Steps::DEFAULT, Steps::MAX),
                            ),
                            (
                                "wasm_fuel",
                                whole("What one call of a WebAssembly module may work, about one unit per instruction.", CodeLimits::DEFAULT_FUEL, CodeLimits::MAX_FUEL),
                            ),
                            (
                                "wasm_memory",
                                whole("Bytes of memory of one call of a WebAssembly module.", CodeLimits::DEFAULT_MEMORY, CodeLimits::MAX_MEMORY),
                            ),
                        ],
                    ),
                ),
                (
                    "trust",
                    map(
                        "The WebAssembly modules that may run: the file and the SHA-256 that people accepted.",
                        object([("type", text("string")), ("pattern", text("^[0-9a-f]{64}$"))]),
                    ),
                ),
                ("editor", editor()),
                (
                    "supply",
                    table(
                        "Offers of parts.",
                        [(
                            "commit",
                            object([
                                (
                                    "description",
                                    text("Sources whose snapshots may be committed although their terms restrict it."),
                                ),
                                ("type", text("array")),
                                ("items", object([("type", text("string"))])),
                            ]),
                        )],
                    ),
                ),
            ]),
        ),
    ])
    .0
}
