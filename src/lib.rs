pub mod domain;
pub mod docsort;
pub mod persistence;

use thiserror::Error;

#[derive(Error, Debug)]
pub enum DocsortError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Database error: {0}")]
    Database(#[from] rusqlite::Error),

    #[error("Database pool error: {0}")]
    Pool(#[from] r2d2::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("OCR failed: {0}")]
    OcrFailed(String),

    #[error("OCR low quality: {0}")]
    OcrLowQuality(String),

    #[error("LLM request failed: {0}")]
    LlmFailed(String),

    #[error("LLM returned invalid JSON: {0}")]
    LlmInvalidJson(String),

    #[error("Normalization failed: {0}")]
    NormalizationFailed(String),

    #[error("Embed failed: {0}")]
    EmbedFailed(String),

    #[error("File move failed: {0}")]
    MoveFailed(String),

    #[error("Recovery missing artifact: {0}")]
    RecoveryMissingArtifact(String),

    #[error("Invalid state transition: {0}")]
    InvalidTransition(String),

    #[error("Startup check failed: {0}")]
    StartupCheck(String),

    #[error("Duplicate document (sha256): {0}")]
    Duplicate(String),

    #[error("Configuration error: {0}")]
    Config(String),

    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, DocsortError>;
