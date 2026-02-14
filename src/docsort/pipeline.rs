use crate::docsort::config::DocsortConfig;
use crate::docsort::filename;
use crate::docsort::llm::OllamaClient;
use crate::docsort::normalize;
use crate::docsort::ocr;
use crate::docsort::quality;
use crate::docsort::recovery;
use crate::docsort::watcher;
use crate::domain::ErrorCode;
use crate::persistence::DocumentRepository;
use crate::Result;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::{mpsc, Semaphore};
use tracing::{error, info, warn};

pub struct Pipeline {
    config: Arc<DocsortConfig>,
    repo: Arc<DocumentRepository>,
    llm: Arc<OllamaClient>,
    ocr_semaphore: Arc<Semaphore>,
    llm_semaphore: Arc<Semaphore>,
}

impl Pipeline {
    pub fn new(
        config: DocsortConfig,
        repo: DocumentRepository,
        llm: OllamaClient,
    ) -> Self {
        let ocr_sem = Arc::new(Semaphore::new(config.ocr_concurrency));
        let llm_sem = Arc::new(Semaphore::new(config.llm_concurrency));
        Self {
            config: Arc::new(config),
            repo: Arc::new(repo),
            llm: Arc::new(llm),
            ocr_semaphore: ocr_sem,
            llm_semaphore: llm_sem,
        }
    }

    /// Run startup recovery then start the inbox watcher pipeline.
    pub async fn run(&self) -> Result<()> {
        // Recovery
        let plan = recovery::recover(&self.repo, &self.config)?;
        if plan.total() > 0 {
            info!(
                staged = plan.staged.len(),
                ocr_done = plan.ocr_done.len(),
                extract_done = plan.extract_done.len(),
                moved = plan.moved.len(),
                failed = plan.failed,
                "Recovery plan"
            );
            self.execute_recovery(plan).await;
        }

        // Start inbox watcher
        let (tx, mut rx) = mpsc::channel::<PathBuf>(32); // bounded backpressure

        let config = self.config.clone();
        tokio::spawn(async move {
            if let Err(e) = watcher::watch_inbox(&config, tx).await {
                error!("Inbox watcher error: {e}");
            }
        });

        info!("Pipeline running, waiting for documents...");

        // Process incoming files
        while let Some(file_path) = rx.recv().await {
            let pipeline = self.clone_refs();
            tokio::spawn(async move {
                if let Err(e) = pipeline.process_file(file_path.clone()).await {
                    error!(file = %file_path.display(), error = %e, "Pipeline error");
                }
            });
        }

        Ok(())
    }

    fn clone_refs(&self) -> PipelineHandle {
        PipelineHandle {
            config: self.config.clone(),
            repo: self.repo.clone(),
            llm: self.llm.clone(),
            ocr_semaphore: self.ocr_semaphore.clone(),
            llm_semaphore: self.llm_semaphore.clone(),
        }
    }

    async fn execute_recovery(&self, plan: recovery::RecoveryPlan) {
        for doc in plan.staged {
            let handle = self.clone_refs();
            tokio::spawn(async move {
                if let Err(e) = handle.resume_from_staged(doc.id).await {
                    error!(doc_id = doc.id, error = %e, "Recovery from staged failed");
                }
            });
        }
        for doc in plan.ocr_done {
            let handle = self.clone_refs();
            tokio::spawn(async move {
                if let Err(e) = handle.resume_from_ocr_done(doc.id).await {
                    error!(doc_id = doc.id, error = %e, "Recovery from ocr_done failed");
                }
            });
        }
        for doc in plan.extract_done {
            let handle = self.clone_refs();
            tokio::spawn(async move {
                if let Err(e) = handle.resume_from_extract_done(doc.id).await {
                    error!(doc_id = doc.id, error = %e, "Recovery from extract_done failed");
                }
            });
        }
        for doc in plan.moved {
            let handle = self.clone_refs();
            tokio::spawn(async move {
                if let Err(e) = handle.finalize(doc.id).await {
                    error!(doc_id = doc.id, error = %e, "Recovery finalize failed");
                }
            });
        }
    }
}

/// Cloneable handle for spawning pipeline tasks.
struct PipelineHandle {
    config: Arc<DocsortConfig>,
    repo: Arc<DocumentRepository>,
    llm: Arc<OllamaClient>,
    ocr_semaphore: Arc<Semaphore>,
    llm_semaphore: Arc<Semaphore>,
}

impl PipelineHandle {
    /// Full pipeline: file -> OCR -> extract -> move -> done.
    async fn process_file(&self, inbox_path: PathBuf) -> Result<()> {
        let span = tracing::info_span!("process_file", file = %inbox_path.display());
        let _enter = span.enter();

        // 1. Atomic move to processing/
        let ext = inbox_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("pdf")
            .to_string();
        let uuid = uuid::Uuid::new_v4().to_string();
        let processing_path = self.config.processing_dir().join(format!("{uuid}.{ext}"));

        tokio::fs::rename(&inbox_path, &processing_path)
            .await
            .map_err(|e| {
                crate::DocsortError::MoveFailed(format!(
                    "Failed to move to processing: {e}"
                ))
            })?;

        info!(uuid = %uuid, "Moved to processing");

        // 2. SHA256
        let sha = compute_sha256(&processing_path).await?;
        info!(sha256_prefix = &sha[..12], "SHA256 computed");

        // 3. Check duplicate
        if let Some(existing) = self.repo.get_by_sha256(&sha)? {
            info!(
                existing_id = existing.id,
                "Duplicate detected, moving to _duplicates"
            );
            let dup_path = self
                .config
                .duplicates_dir()
                .join(format!("{sha}.{ext}"));
            tokio::fs::rename(&processing_path, &dup_path)
                .await
                .ok();
            return Ok(());
        }

        // 4. Insert into DB
        let doc_id = self.repo.insert(
            inbox_path.to_str().unwrap_or(""),
            &sha,
            Some(&ext),
            processing_path.to_str().unwrap_or(""),
        )?;
        info!(doc_id = doc_id, "Document inserted");

        // 5. Create tmp dir for this document
        let doc_tmp = self.config.doc_tmp_dir(doc_id);
        tokio::fs::create_dir_all(&doc_tmp).await?;

        // Copy to staged
        let staged_path = doc_tmp.join(format!("staged.{ext}"));
        tokio::fs::copy(&processing_path, &staged_path).await?;

        // 6. Normalize to PDF
        let normalized = match normalize::normalize_to_pdf(&staged_path, &doc_tmp).await {
            Ok(p) => p,
            Err(e) => {
                self.fail_document(doc_id, ErrorCode::NormalizationFailed, &e.to_string())
                    .await;
                return Ok(());
            }
        };
        self.repo.update_normalized(doc_id, normalized.to_str().unwrap_or(""))?;

        // Continue pipeline
        self.resume_from_staged(doc_id).await
    }

    async fn resume_from_staged(&self, doc_id: i64) -> Result<()> {
        let doc = self
            .repo
            .get_by_id(doc_id)?
            .ok_or_else(|| crate::DocsortError::Other(format!("Doc {doc_id} not found")))?;

        let doc_tmp = self.config.doc_tmp_dir(doc_id);
        let normalized = doc
            .normalized_pdf
            .as_deref()
            .unwrap_or("");
        let normalized_path = PathBuf::from(normalized);

        if !normalized_path.exists() {
            self.fail_document(doc_id, ErrorCode::RecoveryMissingArtifact, "normalized PDF missing")
                .await;
            return Ok(());
        }

        // 7. OCR (bounded concurrency)
        let _permit = self.ocr_semaphore.acquire().await.map_err(|e| {
            crate::DocsortError::OcrFailed(format!("Semaphore error: {e}"))
        })?;

        let languages = self.config.ocr_languages.clone();
        let (ocr_pdf, sidecar) =
            match ocr::run_ocrmypdf(&normalized_path, &doc_tmp, &languages).await {
                Ok(paths) => paths,
                Err(e) => {
                    self.fail_document(doc_id, ErrorCode::OcrFailed, &e.to_string())
                        .await;
                    return Ok(());
                }
            };
        drop(_permit);

        // 8. Clean text + quality gate
        let raw_text = tokio::fs::read_to_string(&sidecar).await.unwrap_or_default();
        let clean = quality::clean_text(&raw_text);

        let clean_path = doc_tmp.join("clean.txt");
        tokio::fs::write(&clean_path, &clean).await?;

        let report = quality::assess_quality(
            &clean,
            self.config.quality_min_alpha_ratio,
            self.config.quality_min_chars,
        );

        if !report.is_acceptable {
            let reason = report.reason.unwrap_or_default();
            self.fail_document(doc_id, ErrorCode::OcrLowQuality, &reason)
                .await;
            return Ok(());
        }

        self.repo.update_ocr_fields(
            doc_id,
            ocr_pdf.to_str().unwrap_or(""),
            sidecar.to_str().unwrap_or(""),
            clean_path.to_str().unwrap_or(""),
        )?;

        self.resume_from_ocr_done(doc_id).await
    }

    async fn resume_from_ocr_done(&self, doc_id: i64) -> Result<()> {
        let doc = self
            .repo
            .get_by_id(doc_id)?
            .ok_or_else(|| crate::DocsortError::Other(format!("Doc {doc_id} not found")))?;

        let doc_tmp = self.config.doc_tmp_dir(doc_id);

        // Read clean text
        let clean_path = doc
            .ocr_clean
            .as_deref()
            .unwrap_or("");
        let clean_text = tokio::fs::read_to_string(clean_path)
            .await
            .unwrap_or_default();

        // 9. LLM extraction (bounded concurrency)
        let _permit = self.llm_semaphore.acquire().await.map_err(|e| {
            crate::DocsortError::LlmFailed(format!("Semaphore error: {e}"))
        })?;

        let raw_path = doc_tmp.join("llm_raw.txt");
        let (metadata, raw_json) = match self.llm.extract_metadata(&clean_text, &raw_path).await {
            Ok(m) => m,
            Err(_e) => {
                // Retry once with minimal prompt
                warn!(doc_id = doc_id, "LLM extraction failed, retrying");
                match self.llm.extract_metadata(&clean_text, &raw_path).await {
                    Ok(m) => m,
                    Err(e2) => {
                        self.fail_document(doc_id, ErrorCode::LlmFailed, &e2.to_string())
                            .await;
                        return Ok(());
                    }
                }
            }
        };
        drop(_permit);

        // Compute template sig + cluster key
        let template_sig = filename::compute_template_sig(&clean_text);
        let cluster_key = filename::compute_cluster_key(&metadata, &template_sig);

        // Build filename
        let fname = filename::build_filename(&metadata);
        let final_filename = filename::resolve_collision(&self.config.output_dir(), &fname);

        self.repo.update_llm_fields(
            doc_id,
            &metadata,
            &raw_json,
            raw_path.to_str().unwrap_or(""),
            &template_sig,
            &cluster_key,
            &final_filename,
            self.llm.prompt_version(),
            self.llm.model_name(),
        )?;

        self.resume_from_extract_done(doc_id).await
    }

    async fn resume_from_extract_done(&self, doc_id: i64) -> Result<()> {
        let doc = self
            .repo
            .get_by_id(doc_id)?
            .ok_or_else(|| crate::DocsortError::Other(format!("Doc {doc_id} not found")))?;

        let ocr_pdf = doc
            .ocr_pdf
            .as_deref()
            .ok_or_else(|| crate::DocsortError::MoveFailed("No OCR PDF path".to_string()))?;
        let final_filename = doc
            .final_filename
            .as_deref()
            .ok_or_else(|| crate::DocsortError::MoveFailed("No final filename".to_string()))?;

        // 10. Phase 1: skip embed, go straight to move

        // 11. Atomic move OCR PDF to output/
        let final_path = self.config.output_dir().join(final_filename);
        tokio::fs::copy(ocr_pdf, &final_path).await.map_err(|e| {
            crate::DocsortError::MoveFailed(format!("Failed to copy to output: {e}"))
        })?;

        self.repo
            .update_final_path(doc_id, final_path.to_str().unwrap_or(""))?;

        self.finalize(doc_id).await
    }

    async fn finalize(&self, doc_id: i64) -> Result<()> {
        self.repo.mark_processed(doc_id)?;
        info!(doc_id = doc_id, "Document processed successfully");

        // Clean up processing file if it exists
        // (tmp dir kept for audit/debugging, cleaned by gc)

        Ok(())
    }

    async fn fail_document(&self, doc_id: i64, code: ErrorCode, detail: &str) {
        error!(doc_id = doc_id, error_code = code.as_str(), "Document failed");

        // Create failure bundle
        let failed_dir = self.config.failed_dir().join(doc_id.to_string());
        if let Err(e) = tokio::fs::create_dir_all(&failed_dir).await {
            warn!(doc_id = doc_id, error = %e, "Failed to create failure dir");
        }

        let error_path = failed_dir.join("error_report.txt");
        let report = format!("Error Code: {}\nDetail: {}\n", code, detail);
        let _ = tokio::fs::write(&error_path, &report).await;

        // Copy artifacts to failure bundle
        let doc_tmp = self.config.doc_tmp_dir(doc_id);
        if doc_tmp.exists() {
            if let Ok(entries) = std::fs::read_dir(&doc_tmp) {
                for entry in entries.flatten() {
                    let dest = failed_dir.join(entry.file_name());
                    let _ = std::fs::copy(entry.path(), dest);
                }
            }
        }

        let _ = self.repo.mark_failed(
            doc_id,
            code.as_str(),
            error_path.to_str(),
        );
    }
}

async fn compute_sha256(path: &Path) -> Result<String> {
    let data = tokio::fs::read(path).await?;
    let hash = Sha256::digest(&data);
    Ok(hex::encode(hash))
}
