use crate::domain::DocumentStage;
use crate::{DocsortError, Result};

/// Pipeline events that drive state transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipelineEvent {
    Staged,
    OcrCompleted,
    ExtractionCompleted,
    EmbedCompleted,
    FileMoved,
    Finalized,
    Failed,
    MarkedDuplicate,
}

/// Pure function: given current stage and event, return next stage or error.
/// Exhaustive match ensures no transition is forgotten.
pub fn transition(current: DocumentStage, event: PipelineEvent) -> Result<DocumentStage> {
    match (current, event) {
        // Happy path
        (DocumentStage::Queued, PipelineEvent::Staged) => Ok(DocumentStage::Staged),
        (DocumentStage::Staged, PipelineEvent::OcrCompleted) => Ok(DocumentStage::OcrDone),
        (DocumentStage::OcrDone, PipelineEvent::ExtractionCompleted) => {
            Ok(DocumentStage::ExtractDone)
        }
        (DocumentStage::ExtractDone, PipelineEvent::EmbedCompleted) => {
            Ok(DocumentStage::EmbedDone)
        }
        // Phase 1: skip embed, go straight from extract to moved
        (DocumentStage::ExtractDone, PipelineEvent::FileMoved) => Ok(DocumentStage::Moved),
        (DocumentStage::EmbedDone, PipelineEvent::FileMoved) => Ok(DocumentStage::Moved),
        (DocumentStage::Moved, PipelineEvent::Finalized) => Ok(DocumentStage::Processed),

        // Failure from any intermediate stage
        (s, PipelineEvent::Failed) if s.is_intermediate() || s == DocumentStage::Queued => {
            Ok(DocumentStage::Failed)
        }

        // Duplicate detection (from queued or staged)
        (DocumentStage::Queued, PipelineEvent::MarkedDuplicate) => Ok(DocumentStage::Duplicate),
        (DocumentStage::Staged, PipelineEvent::MarkedDuplicate) => Ok(DocumentStage::Duplicate),

        (current, event) => Err(DocsortError::InvalidTransition(format!(
            "{current} + {event:?} is not a valid transition"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_happy_path_phase1() {
        // Phase 1: skip embed
        let s = DocumentStage::Queued;
        let s = transition(s, PipelineEvent::Staged).unwrap();
        assert_eq!(s, DocumentStage::Staged);
        let s = transition(s, PipelineEvent::OcrCompleted).unwrap();
        assert_eq!(s, DocumentStage::OcrDone);
        let s = transition(s, PipelineEvent::ExtractionCompleted).unwrap();
        assert_eq!(s, DocumentStage::ExtractDone);
        let s = transition(s, PipelineEvent::FileMoved).unwrap();
        assert_eq!(s, DocumentStage::Moved);
        let s = transition(s, PipelineEvent::Finalized).unwrap();
        assert_eq!(s, DocumentStage::Processed);
    }

    #[test]
    fn test_happy_path_with_embed() {
        let s = DocumentStage::Queued;
        let s = transition(s, PipelineEvent::Staged).unwrap();
        let s = transition(s, PipelineEvent::OcrCompleted).unwrap();
        let s = transition(s, PipelineEvent::ExtractionCompleted).unwrap();
        let s = transition(s, PipelineEvent::EmbedCompleted).unwrap();
        assert_eq!(s, DocumentStage::EmbedDone);
        let s = transition(s, PipelineEvent::FileMoved).unwrap();
        let s = transition(s, PipelineEvent::Finalized).unwrap();
        assert_eq!(s, DocumentStage::Processed);
    }

    #[test]
    fn test_failure_from_any_intermediate() {
        for stage in [
            DocumentStage::Queued,
            DocumentStage::Staged,
            DocumentStage::OcrDone,
            DocumentStage::ExtractDone,
            DocumentStage::EmbedDone,
            DocumentStage::Moved,
        ] {
            let result = transition(stage, PipelineEvent::Failed);
            assert_eq!(result.unwrap(), DocumentStage::Failed);
        }
    }

    #[test]
    fn test_duplicate_detection() {
        assert_eq!(
            transition(DocumentStage::Queued, PipelineEvent::MarkedDuplicate).unwrap(),
            DocumentStage::Duplicate
        );
    }

    #[test]
    fn test_invalid_transitions() {
        assert!(transition(DocumentStage::Processed, PipelineEvent::Staged).is_err());
        assert!(transition(DocumentStage::Failed, PipelineEvent::OcrCompleted).is_err());
        assert!(transition(DocumentStage::Queued, PipelineEvent::OcrCompleted).is_err());
    }
}
