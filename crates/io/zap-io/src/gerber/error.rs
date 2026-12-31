/// Why an export could not produce its bytes. Design findings (unplaced parts, missing layers) are
/// `zap_base::diag::Diagnostic`s instead.
#[inception::error]
#[derive(Clone, PartialEq, Eq)]
pub enum FabError {
    #[code("fab.zip_too_large")]
    #[description("The archive exceeds the classic ZIP limits of 4 GiB and 65535 entries.")]
    ZipTooLarge { size: u64 },
}
