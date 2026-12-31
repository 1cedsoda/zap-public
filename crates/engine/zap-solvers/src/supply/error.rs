/// Why supply data or a lock file could not be read, or an adapter could not answer. A design that no
/// longer fits its lock is not one of these: it is a diagnostic (`lock.stale`, `lock.violated`).
#[inception::error]
pub enum SupplyError {
    #[code("supply.snapshot_syntax")]
    #[description("The supply snapshot is not valid snapshot JSON.")]
    SnapshotSyntax {
        #[caused_by]
        source: serde_json::Error,
    },
    #[code("supply.snapshot_version")]
    #[description("The supply snapshot has a format version this build does not read.")]
    SnapshotVersion { version: u32 },
    #[code("supply.lock_syntax")]
    #[description("The lock file is not valid lock TOML.")]
    LockSyntax {
        #[caused_by]
        source: toml::de::Error,
    },
    #[code("supply.lock_write")]
    #[description("The lock could not be written as TOML.")]
    LockWrite {
        #[caused_by]
        source: toml::ser::Error,
    },
    #[code("supply.lock_version")]
    #[description("The lock file has a format version this build does not read.")]
    LockVersion { version: u32 },
    #[code("supply.lock_unknown")]
    #[description("The lock file has entries this build does not know.")]
    LockUnknown,
    #[code("supply.source")]
    #[description("A supply source could not answer the query.")]
    Source { source_name: String, detail: String },
    #[code("supply.inventory_syntax")]
    #[description("The inventory file is not valid inventory CSV.")]
    InventorySyntax { line: usize, detail: String },
    #[code("supply.account_syntax")]
    #[description("The parts list of the account cannot be read.")]
    AccountSyntax { line: usize, detail: String },
}

impl SupplyError {
    /// The error for a person: what a source said about itself, which the description leaves out.
    pub fn told(&self) -> String {
        match self.kind() {
            SupplyErrorKind::Source { source_name, detail } => format!("{source_name}: {detail}"),
            _ => self.to_string(),
        }
    }
}
