/// Bytes or values that are not what the ABI says.
#[inception::error]
#[derive(Clone, PartialEq, Eq)]
pub enum AbiError {
    /// The bytes are not one item of the core deterministic encoding (RFC 8949, section 4.2.1).
    #[code("abi.malformed")]
    #[description("The bytes are not deterministic CBOR.")]
    Malformed { offset: usize, reason: &'static str },
    #[code("abi.mismatch")]
    #[description("A value does not have the encoding of its type.")]
    Mismatch {
        /// From the outermost value inwards, `facts.0.fields.shape`; empty for that value itself.
        path: String,
        expected: &'static str,
        found: &'static str,
    },
}

impl AbiError {
    /// The error as seen from the value that has the failed one at `name`.
    pub fn within(self, name: &str) -> AbiError {
        match self.kind() {
            AbiErrorKind::Mismatch {
                path,
                expected,
                found,
            } => {
                let path = if path.is_empty() {
                    name.to_owned()
                } else {
                    format!("{name}.{path}")
                };
                AbiError::mismatch(path, expected, found)
            }
            AbiErrorKind::Malformed { .. } => self,
        }
    }

    /// The error with its values, as one line for the person who reads the finding.
    pub fn message(&self) -> String {
        match self.kind() {
            AbiErrorKind::Malformed { offset, reason } => format!("byte {offset}: {reason}"),
            AbiErrorKind::Mismatch {
                path,
                expected,
                found,
            } => {
                let place = if path.is_empty() {
                    "the value"
                } else {
                    path.as_str()
                };
                format!("{place}: expected {expected}, found {found}")
            }
        }
    }
}
