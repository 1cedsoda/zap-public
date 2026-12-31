use serde::Serialize;

/// An engine result as a prop: pages show the error next to the rest instead of failing the whole page.
#[derive(Debug, Serialize)]
pub struct Outcome<T> {
    pub data: Option<T>,
    pub error: Option<String>,
}

impl<T> From<Result<T, String>> for Outcome<T> {
    fn from(result: Result<T, String>) -> Self {
        match result {
            Ok(data) => Outcome {
                data: Some(data),
                error: None,
            },
            Err(error) => Outcome {
                data: None,
                error: Some(error),
            },
        }
    }
}
