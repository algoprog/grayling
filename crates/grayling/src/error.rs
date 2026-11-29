/// What can go wrong.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The request was cancelled between two decoding steps.
    #[error("cancelled")]
    Cancelled,
    /// The language model gave no usable answer to this prompt (the next request asks it again).
    #[error("{0}")]
    Llm(String),
    /// The language model's server is not there: refused, closed, timed out, or an error status (it is left alone for a while).
    #[error("{0}")]
    LlmUnavailable(String),
    /// The model, or a file of the release, cannot be used.
    #[error("{0}")]
    Model(String),
    /// The request does not make sense.
    #[error("{0}")]
    Request(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

impl Error {
    /// The language model failed, in one way or the other.
    pub fn is_llm(&self) -> bool {
        matches!(self, Error::Llm(_) | Error::LlmUnavailable(_))
    }
}

pub type Result<T> = std::result::Result<T, Error>;
