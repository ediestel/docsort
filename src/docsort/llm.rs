use crate::domain::DocumentMetadata;
use crate::{DocsortError, Result};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

const PROMPT_VERSION: &str = "v1";

const EXTRACTION_PROMPT: &str = r#"You are a document metadata extractor. Analyze the following OCR text from a scanned document (German or English) and extract structured metadata.

Return ONLY a valid JSON object with these fields:
- "doc_type": The document type (e.g., "invoice", "letter", "contract", "tax_notice", "bank_statement", "insurance", "receipt", "medical", "utility_bill", "other")
- "sender": The organization or person who sent/created the document
- "doc_date": The primary date on the document in ISO format (YYYY-MM-DD), or empty string if not found
- "key_id": Any key identifier like invoice number, reference number, policy number, or empty string
- "title": A brief descriptive title for the document
- "filename_suggestion": A suggested filename without extension (use underscores, lowercase, no special chars)

OCR Text (first 3000 characters):
"#;

pub const EXTRACT_SCHEMA_VERSION: &str = "v1";

#[derive(Debug, Serialize)]
struct OllamaGenerateRequest {
    model: String,
    prompt: String,
    stream: bool,
    format: &'static str,
}

#[derive(Debug, Deserialize)]
struct OllamaGenerateResponse {
    response: String,
}

#[derive(Debug, Deserialize)]
struct OllamaTagsResponse {
    models: Vec<OllamaModel>,
}

#[derive(Debug, Deserialize)]
struct OllamaModel {
    #[allow(dead_code)]
    name: String,
}

pub struct OllamaClient {
    client: reqwest::Client,
    base_url: String,
    model: String,
}

impl OllamaClient {
    pub fn new(base_url: &str, model: &str) -> Self {
        Self {
            client: reqwest::Client::new(),
            base_url: base_url.trim_end_matches('/').to_string(),
            model: model.to_string(),
        }
    }

    /// Check Ollama is reachable.
    pub async fn check_health(&self) -> Result<()> {
        let url = format!("{}/api/tags", self.base_url);
        let resp = self
            .client
            .get(&url)
            .send()
            .await
            .map_err(|e| DocsortError::StartupCheck(format!("Ollama not reachable: {e}")))?;

        if !resp.status().is_success() {
            return Err(DocsortError::StartupCheck(format!(
                "Ollama /api/tags returned {}",
                resp.status()
            )));
        }

        let tags: OllamaTagsResponse = resp.json().await.map_err(|e| {
            DocsortError::StartupCheck(format!("Failed to parse Ollama tags: {e}"))
        })?;

        info!(
            models_count = tags.models.len(),
            "Ollama is reachable"
        );
        Ok(())
    }

    /// Extract metadata from OCR text using LLM.
    /// Privacy: never logs the OCR text or LLM response content.
    pub async fn extract_metadata(
        &self,
        ocr_text: &str,
        raw_output_path: &std::path::Path,
    ) -> Result<(DocumentMetadata, String)> {
        // Truncate to first 3000 chars to stay within context
        let truncated: String = ocr_text.chars().take(3000).collect();
        let prompt = format!("{EXTRACTION_PROMPT}{truncated}");

        let request = OllamaGenerateRequest {
            model: self.model.clone(),
            prompt,
            stream: false,
            format: "json",
        };

        let url = format!("{}/api/generate", self.base_url);

        let response = self
            .client
            .post(&url)
            .json(&request)
            .send()
            .await
            .map_err(|e| DocsortError::LlmFailed(format!("HTTP request failed: {e}")))?;

        if !response.status().is_success() {
            let status = response.status();
            return Err(DocsortError::LlmFailed(format!(
                "Ollama returned {status}"
            )));
        }

        let body: OllamaGenerateResponse = response.json().await.map_err(|e| {
            DocsortError::LlmFailed(format!("Failed to parse Ollama response: {e}"))
        })?;

        // Save raw response to disk (for debugging/audit)
        if let Err(e) = tokio::fs::write(raw_output_path, &body.response).await {
            warn!("Failed to write LLM raw output: {e}");
        }

        // Parse the JSON response into metadata
        let metadata: DocumentMetadata =
            serde_json::from_str(&body.response).map_err(|e| {
                DocsortError::LlmInvalidJson(format!(
                    "Failed to parse LLM JSON: {e}"
                ))
            })?;

        info!(
            doc_type = %metadata.doc_type,
            sender_len = metadata.sender.len(),
            has_date = !metadata.doc_date.is_empty(),
            "LLM extraction completed"
        );

        Ok((metadata, body.response))
    }

    pub fn prompt_version(&self) -> &'static str {
        PROMPT_VERSION
    }

    pub fn model_name(&self) -> &str {
        &self.model
    }
}
