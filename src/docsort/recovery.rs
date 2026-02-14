use crate::domain::{Document, DocumentStage};
use crate::persistence::DocumentRepository;
use crate::Result;
use std::path::Path;
use tracing::{info, warn};

/// On startup, find all documents in intermediate stages and verify their artifacts.
/// Returns documents that can be resumed, grouped by which pipeline stage to re-enter.
pub fn recover(
    repo: &DocumentRepository,
    config: &crate::docsort::config::DocsortConfig,
) -> Result<RecoveryPlan> {
    let intermediates = repo.list_intermediate()?;
    let mut plan = RecoveryPlan::default();

    if intermediates.is_empty() {
        info!("No documents need recovery");
        return Ok(plan);
    }

    info!(
        count = intermediates.len(),
        "Found documents in intermediate stages"
    );

    for doc in intermediates {
        match recover_document(&doc, config) {
            Ok(action) => {
                info!(
                    doc_id = doc.id,
                    stage = doc.stage.as_str(),
                    action = ?action,
                    "Recovery action determined"
                );
                match action {
                    RecoveryAction::ResumeFromStaged => plan.staged.push(doc),
                    RecoveryAction::ResumeFromOcrDone => plan.ocr_done.push(doc),
                    RecoveryAction::ResumeFromExtractDone => plan.extract_done.push(doc),
                    RecoveryAction::ResumeFromMoved => plan.moved.push(doc),
                    RecoveryAction::Fail(reason) => {
                        warn!(doc_id = doc.id, reason = %reason, "Recovery failed");
                        repo.mark_failed(doc.id, "RECOVERY_MISSING_ARTIFACT", None)?;
                        plan.failed += 1;
                    }
                }
            }
            Err(e) => {
                warn!(doc_id = doc.id, error = %e, "Recovery check error");
                repo.mark_failed(doc.id, "RECOVERY_MISSING_ARTIFACT", None)?;
                plan.failed += 1;
            }
        }
    }

    Ok(plan)
}

#[derive(Debug, Default)]
pub struct RecoveryPlan {
    pub staged: Vec<Document>,
    pub ocr_done: Vec<Document>,
    pub extract_done: Vec<Document>,
    pub moved: Vec<Document>,
    pub failed: usize,
}

impl RecoveryPlan {
    pub fn total(&self) -> usize {
        self.staged.len() + self.ocr_done.len() + self.extract_done.len() + self.moved.len()
    }
}

#[derive(Debug)]
enum RecoveryAction {
    ResumeFromStaged,
    ResumeFromOcrDone,
    ResumeFromExtractDone,
    ResumeFromMoved,
    Fail(String),
}

fn recover_document(
    doc: &Document,
    config: &crate::docsort::config::DocsortConfig,
) -> Result<RecoveryAction> {
    let doc_tmp = config.doc_tmp_dir(doc.id);

    match doc.stage {
        DocumentStage::Staged => {
            // Need normalized PDF to exist
            if let Some(ref path) = doc.normalized_pdf {
                if Path::new(path).exists() {
                    return Ok(RecoveryAction::ResumeFromStaged);
                }
            }
            // Check if staged file exists to redo normalization
            if let Some(ref path) = doc.staged_path {
                if Path::new(path).exists() {
                    return Ok(RecoveryAction::ResumeFromStaged);
                }
            }
            Ok(RecoveryAction::Fail(
                "Missing normalized PDF and staged file".to_string(),
            ))
        }
        DocumentStage::OcrDone => {
            // Need clean text
            if let Some(ref path) = doc.ocr_clean {
                if Path::new(path).exists() {
                    return Ok(RecoveryAction::ResumeFromOcrDone);
                }
            }
            // Check sidecar
            let sidecar = doc_tmp.join("ocr.txt");
            if sidecar.exists() {
                return Ok(RecoveryAction::ResumeFromOcrDone);
            }
            Ok(RecoveryAction::Fail(
                "Missing OCR clean text and sidecar".to_string(),
            ))
        }
        DocumentStage::ExtractDone => {
            // Need OCR PDF and final filename
            if let Some(ref path) = doc.ocr_pdf {
                if Path::new(path).exists() && doc.final_filename.is_some() {
                    return Ok(RecoveryAction::ResumeFromExtractDone);
                }
            }
            Ok(RecoveryAction::Fail(
                "Missing OCR PDF or final filename".to_string(),
            ))
        }
        DocumentStage::EmbedDone => {
            // Same as ExtractDone for Phase 1
            if let Some(ref path) = doc.ocr_pdf {
                if Path::new(path).exists() && doc.final_filename.is_some() {
                    return Ok(RecoveryAction::ResumeFromExtractDone);
                }
            }
            Ok(RecoveryAction::Fail(
                "Missing OCR PDF or final filename".to_string(),
            ))
        }
        DocumentStage::Moved => {
            // Just needs to be finalized
            if let Some(ref path) = doc.final_path {
                if Path::new(path).exists() {
                    return Ok(RecoveryAction::ResumeFromMoved);
                }
            }
            Ok(RecoveryAction::Fail("Missing final path".to_string()))
        }
        _ => Ok(RecoveryAction::Fail(format!(
            "Unexpected stage: {}",
            doc.stage
        ))),
    }
}
