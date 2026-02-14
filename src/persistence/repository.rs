use crate::domain::{Document, DocumentMetadata, DocumentStage};
use crate::{DocsortError, Result};
use r2d2::Pool;
use r2d2_sqlite::SqliteConnectionManager;
use rusqlite::params;
use tracing::debug;

pub type DbPool = Pool<SqliteConnectionManager>;

pub fn create_pool(db_path: &std::path::Path) -> Result<DbPool> {
    let manager = SqliteConnectionManager::file(db_path);
    let pool = Pool::builder()
        .max_size(4)
        .build(manager)
        .map_err(|e| DocsortError::Other(format!("Failed to create DB pool: {e}")))?;

    // Run migrations on first connection
    {
        let conn = pool.get()?;
        crate::persistence::migrations::run_migrations(&conn)?;
    }

    Ok(pool)
}

pub struct DocumentRepository {
    pool: DbPool,
}

impl DocumentRepository {
    pub fn new(pool: DbPool) -> Self {
        Self { pool }
    }

    /// Insert a new document. Returns the assigned row ID.
    pub fn insert(
        &self,
        ingest_path: &str,
        sha256: &str,
        original_ext: Option<&str>,
        staged_path: &str,
    ) -> Result<i64> {
        let conn = self.pool.get()?;
        conn.execute(
            "INSERT INTO documents (ingest_path, sha256, original_ext, staged_path, stage)
             VALUES (?1, ?2, ?3, ?4, 'queued')",
            params![ingest_path, sha256, original_ext, staged_path],
        )?;
        let id = conn.last_insert_rowid();
        debug!(doc_id = id, "Document inserted");
        Ok(id)
    }

    /// Check if a document with this SHA256 already exists.
    pub fn get_by_sha256(&self, sha256: &str) -> Result<Option<Document>> {
        let conn = self.pool.get()?;
        let mut stmt = conn.prepare(
            "SELECT * FROM documents WHERE sha256 = ?1",
        )?;
        let result = stmt
            .query_row(params![sha256], |row| Ok(row_to_document(row)))
            .optional()?;
        match result {
            Some(doc) => Ok(Some(doc)),
            None => Ok(None),
        }
    }

    /// Get a document by ID.
    pub fn get_by_id(&self, id: i64) -> Result<Option<Document>> {
        let conn = self.pool.get()?;
        let mut stmt = conn.prepare("SELECT * FROM documents WHERE id = ?1")?;
        let result = stmt
            .query_row(params![id], |row| Ok(row_to_document(row)))
            .optional()?;
        match result {
            Some(doc) => Ok(Some(doc)),
            None => Ok(None),
        }
    }

    /// Update document stage.
    pub fn update_stage(&self, id: i64, stage: DocumentStage) -> Result<()> {
        let conn = self.pool.get()?;
        conn.execute(
            "UPDATE documents SET stage = ?1, updated_at = CURRENT_TIMESTAMP WHERE id = ?2",
            params![stage.as_str(), id],
        )?;
        debug!(doc_id = id, stage = stage.as_str(), "Stage updated");
        Ok(())
    }

    /// Update normalized PDF path and stage to staged.
    pub fn update_normalized(&self, id: i64, normalized_pdf: &str) -> Result<()> {
        let conn = self.pool.get()?;
        conn.execute(
            "UPDATE documents SET normalized_pdf = ?1, stage = 'staged', updated_at = CURRENT_TIMESTAMP WHERE id = ?2",
            params![normalized_pdf, id],
        )?;
        Ok(())
    }

    /// Update OCR fields after successful OCR.
    pub fn update_ocr_fields(
        &self,
        id: i64,
        ocr_pdf: &str,
        ocr_sidecar: &str,
        ocr_clean: &str,
    ) -> Result<()> {
        let conn = self.pool.get()?;
        conn.execute(
            "UPDATE documents SET ocr_pdf = ?1, ocr_sidecar = ?2, ocr_clean = ?3,
             stage = 'ocr_done', updated_at = CURRENT_TIMESTAMP WHERE id = ?4",
            params![ocr_pdf, ocr_sidecar, ocr_clean, id],
        )?;
        Ok(())
    }

    /// Update LLM extraction fields.
    pub fn update_llm_fields(
        &self,
        id: i64,
        metadata: &DocumentMetadata,
        llm_json: &str,
        llm_raw_path: &str,
        template_sig: &str,
        cluster_key: &str,
        final_filename: &str,
        prompt_version: &str,
        llm_model: &str,
    ) -> Result<()> {
        let conn = self.pool.get()?;
        conn.execute(
            "UPDATE documents SET
                llm_json = ?1, llm_raw_path = ?2, doc_type = ?3, sender = ?4,
                doc_date = ?5, key_id = ?6, title = ?7, filename_suggestion = ?8,
                template_sig = ?9, template_sig_version = 'v1', cluster_key = ?10,
                final_filename = ?11, stage = 'extract_done',
                prompt_version = ?12, extract_schema_version = ?13, llm_model = ?14,
                updated_at = CURRENT_TIMESTAMP
             WHERE id = ?15",
            params![
                llm_json,
                llm_raw_path,
                metadata.doc_type,
                metadata.sender,
                metadata.doc_date,
                metadata.key_id,
                metadata.title,
                metadata.filename_suggestion,
                template_sig,
                cluster_key,
                final_filename,
                prompt_version,
                crate::docsort::llm::EXTRACT_SCHEMA_VERSION,
                llm_model,
                id,
            ],
        )?;
        Ok(())
    }

    /// Mark document as moved to final location.
    pub fn update_final_path(&self, id: i64, final_path: &str) -> Result<()> {
        let conn = self.pool.get()?;
        conn.execute(
            "UPDATE documents SET final_path = ?1, stage = 'moved', updated_at = CURRENT_TIMESTAMP WHERE id = ?2",
            params![final_path, id],
        )?;
        Ok(())
    }

    /// Mark document as fully processed.
    pub fn mark_processed(&self, id: i64) -> Result<()> {
        self.update_stage(id, DocumentStage::Processed)
    }

    /// Mark document as failed.
    pub fn mark_failed(
        &self,
        id: i64,
        error_code: &str,
        error_detail_path: Option<&str>,
    ) -> Result<()> {
        let conn = self.pool.get()?;
        conn.execute(
            "UPDATE documents SET stage = 'failed', error_code = ?1, error_detail_path = ?2,
             updated_at = CURRENT_TIMESTAMP WHERE id = ?3",
            params![error_code, error_detail_path, id],
        )?;
        Ok(())
    }

    /// Mark document as duplicate.
    pub fn mark_duplicate(&self, id: i64) -> Result<()> {
        self.update_stage(id, DocumentStage::Duplicate)
    }

    /// List all documents in a given stage.
    pub fn list_by_stage(&self, stage: DocumentStage) -> Result<Vec<Document>> {
        let conn = self.pool.get()?;
        let mut stmt =
            conn.prepare("SELECT * FROM documents WHERE stage = ?1 ORDER BY id")?;
        let rows = stmt.query_map(params![stage.as_str()], |row| Ok(row_to_document(row)))?;
        let mut docs = Vec::new();
        for row in rows {
            docs.push(row?);
        }
        Ok(docs)
    }

    /// Get documents in intermediate stages (for recovery).
    pub fn list_intermediate(&self) -> Result<Vec<Document>> {
        let conn = self.pool.get()?;
        let mut stmt = conn.prepare(
            "SELECT * FROM documents WHERE stage IN ('staged', 'ocr_done', 'extract_done', 'embed_done', 'moved') ORDER BY id",
        )?;
        let rows = stmt.query_map([], |row| Ok(row_to_document(row)))?;
        let mut docs = Vec::new();
        for row in rows {
            docs.push(row?);
        }
        Ok(docs)
    }

    /// Count documents by stage.
    pub fn count_by_stage(&self) -> Result<Vec<(String, i64)>> {
        let conn = self.pool.get()?;
        let mut stmt =
            conn.prepare("SELECT stage, COUNT(*) FROM documents GROUP BY stage ORDER BY stage")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        let mut counts = Vec::new();
        for row in rows {
            counts.push(row?);
        }
        Ok(counts)
    }

    /// Get recent errors.
    pub fn recent_errors(&self, limit: usize) -> Result<Vec<Document>> {
        let conn = self.pool.get()?;
        let mut stmt = conn.prepare(
            "SELECT * FROM documents WHERE stage = 'failed' ORDER BY updated_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| Ok(row_to_document(row)))?;
        let mut docs = Vec::new();
        for row in rows {
            docs.push(row?);
        }
        Ok(docs)
    }

    /// Reset a failed document back to queued for retry.
    pub fn retry(&self, id: i64) -> Result<()> {
        let conn = self.pool.get()?;
        conn.execute(
            "UPDATE documents SET stage = 'queued', error_code = NULL, error_detail_path = NULL,
             updated_at = CURRENT_TIMESTAMP WHERE id = ?1 AND stage = 'failed'",
            params![id],
        )?;
        Ok(())
    }

    /// Reset a document to staged for re-OCR.
    pub fn reset_to_staged(&self, id: i64) -> Result<()> {
        let conn = self.pool.get()?;
        conn.execute(
            "UPDATE documents SET stage = 'staged', ocr_pdf = NULL, ocr_sidecar = NULL,
             ocr_clean = NULL, llm_json = NULL, llm_raw_path = NULL, doc_type = NULL,
             sender = NULL, doc_date = NULL, key_id = NULL, title = NULL,
             filename_suggestion = NULL, template_sig = NULL, cluster_key = NULL,
             final_filename = NULL, final_path = NULL, error_code = NULL,
             updated_at = CURRENT_TIMESTAMP WHERE id = ?1",
            params![id],
        )?;
        Ok(())
    }

    /// Reset a document to ocr_done for re-extraction.
    pub fn reset_to_ocr_done(&self, id: i64) -> Result<()> {
        let conn = self.pool.get()?;
        conn.execute(
            "UPDATE documents SET stage = 'ocr_done', llm_json = NULL, llm_raw_path = NULL,
             doc_type = NULL, sender = NULL, doc_date = NULL, key_id = NULL, title = NULL,
             filename_suggestion = NULL, template_sig = NULL, cluster_key = NULL,
             final_filename = NULL, final_path = NULL, error_code = NULL,
             updated_at = CURRENT_TIMESTAMP WHERE id = ?1",
            params![id],
        )?;
        Ok(())
    }
}

/// Helper: use .optional() on rusqlite results.
trait OptionalExt<T> {
    fn optional(self) -> std::result::Result<Option<T>, rusqlite::Error>;
}

impl<T> OptionalExt<T> for std::result::Result<T, rusqlite::Error> {
    fn optional(self) -> std::result::Result<Option<T>, rusqlite::Error> {
        match self {
            Ok(val) => Ok(Some(val)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

fn row_to_document(row: &rusqlite::Row) -> Document {
    let stage_str: String = row.get_unwrap(22);
    let stage = DocumentStage::from_str_val(&stage_str).unwrap_or(DocumentStage::Failed);

    Document {
        id: row.get_unwrap(0),
        ingest_path: row.get_unwrap(1),
        sha256: row.get_unwrap(2),
        original_ext: row.get_unwrap(3),
        staged_path: row.get_unwrap(4),
        normalized_pdf: row.get_unwrap(5),
        ocr_pdf: row.get_unwrap(6),
        ocr_sidecar: row.get_unwrap(7),
        ocr_clean: row.get_unwrap(8),
        llm_json: row.get_unwrap(9),
        llm_raw_path: row.get_unwrap(10),
        doc_type: row.get_unwrap(11),
        sender: row.get_unwrap(12),
        doc_date: row.get_unwrap(13),
        key_id: row.get_unwrap(14),
        title: row.get_unwrap(15),
        filename_suggestion: row.get_unwrap(16),
        template_sig: row.get_unwrap(17),
        template_sig_version: row.get_unwrap(18),
        cluster_key: row.get_unwrap(19),
        final_filename: row.get_unwrap(20),
        final_path: row.get_unwrap(21),
        stage,
        error_code: row.get_unwrap(23),
        error_detail_path: row.get_unwrap(24),
        prompt_version: row.get_unwrap(25),
        extract_schema_version: row.get_unwrap(26),
        llm_model: row.get_unwrap(27),
        embed_model: row.get_unwrap(28),
        created_at: row.get_unwrap(29),
        updated_at: row.get_unwrap(30),
    }
}
