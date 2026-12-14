use thiserror::Error;

/// Errors returned by the core dictation library.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("missing API key for {0}")]
    MissingApiKey(&'static str),

    #[error("invalid configuration: {0}")]
    InvalidConfig(String),

    #[error("secret store error: {0}")]
    SecretStore(String),

    #[error("network request failed: {0}")]
    Network(#[from] reqwest::Error),

    #[error("provider {provider} returned error ({status}): {message}")]
    Provider {
        provider: &'static str,
        status: u16,
        message: String,
    },

    #[error("failed to parse provider response: {0}")]
    Parse(String),

    #[error("local command failed: {0}")]
    LocalCommand(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}
