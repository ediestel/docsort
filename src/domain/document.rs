use serde::{Deserialize, Serialize};
use std::fmt;

/// Every document is always in exactly one stage.
/// Transitions are enforced by the state machine — see docsort/state.rs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentStage {
    Queued,
    Staged,
    OcrDone,
    ExtractDone,
    EmbedDone,
    Moved,
    Processed,
    Failed,
    Duplicate,
}

impl DocumentStage {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Staged => "staged",
            Self::OcrDone => "ocr_done",
            Self::ExtractDone => "extract_done",
            Self::EmbedDone => "embed_done",
            Self::Moved => "moved",
            Self::Processed => "processed",
            Self::Failed => "failed",
            Self::Duplicate => "duplicate",
        }
    }

    pub fn from_str_val(s: &str) -> Option<Self> {
        match s {
            "queued" => Some(Self::Queued),
            "staged" => Some(Self::Staged),
            "ocr_done" => Some(Self::OcrDone),
            "extract_done" => Some(Self::ExtractDone),
            "embed_done" => Some(Self::EmbedDone),
            "moved" => Some(Self::Moved),
            "processed" => Some(Self::Processed),
            "failed" => Some(Self::Failed),
            "duplicate" => Some(Self::Duplicate),
            _ => None,
        }
    }

    /// Stages that are resumable on restart.
    pub fn is_intermediate(&self) -> bool {
        matches!(
            self,
            Self::Staged | Self::OcrDone | Self::ExtractDone | Self::EmbedDone | Self::Moved
        )
    }
}

impl fmt::Display for DocumentStage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    StabilityTimeout,
    DuplicateSha256,
    NormalizationFailed,
    OcrFailed,
    OcrLowQuality,
    LlmFailed,
    LlmInvalidJson,
    EmbedFailed,
    MoveFailed,
    RecoveryMissingArtifact,
    Unknown,
}

impl ErrorCode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::StabilityTimeout => "STABILITY_TIMEOUT",
            Self::DuplicateSha256 => "DUPLICATE_SHA256",
            Self::NormalizationFailed => "NORMALIZATION_FAILED",
            Self::OcrFailed => "OCR_FAILED",
            Self::OcrLowQuality => "OCR_LOW_QUALITY",
            Self::LlmFailed => "LLM_FAILED",
            Self::LlmInvalidJson => "LLM_INVALID_JSON",
            Self::EmbedFailed => "EMBED_FAILED",
            Self::MoveFailed => "MOVE_FAILED",
            Self::RecoveryMissingArtifact => "RECOVERY_MISSING_ARTIFACT",
            Self::Unknown => "UNKNOWN",
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Full document record matching the SQLite schema.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Document {
    pub id: i64,
    pub ingest_path: String,
    pub sha256: String,
    pub original_ext: Option<String>,
    pub staged_path: Option<String>,
    pub normalized_pdf: Option<String>,
    pub ocr_pdf: Option<String>,
    pub ocr_sidecar: Option<String>,
    pub ocr_clean: Option<String>,
    pub llm_json: Option<String>,
    pub llm_raw_path: Option<String>,
    pub doc_type: Option<String>,
    pub sender: Option<String>,
    pub doc_date: Option<String>,
    pub key_id: Option<String>,
    pub title: Option<String>,
    pub filename_suggestion: Option<String>,
    pub template_sig: Option<String>,
    pub template_sig_version: Option<String>,
    pub cluster_key: Option<String>,
    pub final_filename: Option<String>,
    pub final_path: Option<String>,
    pub stage: DocumentStage,
    pub error_code: Option<String>,
    pub error_detail_path: Option<String>,
    pub prompt_version: Option<String>,
    pub extract_schema_version: Option<String>,
    pub llm_model: Option<String>,
    pub embed_model: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// Metadata extracted from a document by the LLM.
/// This is the JSON schema we request from Ollama.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentMetadata {
    pub doc_type: String,
    pub sender: String,
    #[serde(default)]
    pub doc_date: String,
    #[serde(default)]
    pub key_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub filename_suggestion: String,
}

/// Quality assessment result for OCR text.
#[derive(Debug, Clone)]
pub struct QualityReport {
    pub char_count: usize,
    pub alphabetic_ratio: f64,
    pub line_count: usize,
    pub is_acceptable: bool,
    pub reason: Option<String>,
}
