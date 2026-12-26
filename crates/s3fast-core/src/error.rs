use thiserror::Error;

#[derive(Debug, Error)]
pub enum S3FastError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Config error: {0}")]
    Config(String),

    #[error("S3 error: {0}")]
    S3(String),

    #[error("Account not found: {0}")]
    AccountNotFound(String),

    #[error("Operation cancelled")]
    Cancelled,

    #[error("Invalid path: {0}")]
    InvalidPath(String),

    #[error("Update error: {0}")]
    Update(String),
}

pub type Result<T> = std::result::Result<T, S3FastError>;
