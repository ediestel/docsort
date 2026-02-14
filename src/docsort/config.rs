use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocsortConfig {
    pub base_dir: PathBuf,
    pub ocr_languages: String,
    pub ollama_url: String,
    pub llm_model: String,
    pub embed_model: String,
    pub ocr_concurrency: usize,
    pub llm_concurrency: usize,
    pub stability_checks: u32,
    pub stability_interval_secs: u64,
    pub gc_max_age_days: u64,
    /// Minimum alphabetic ratio for OCR quality gate.
    pub quality_min_alpha_ratio: f64,
    /// Minimum character count for OCR quality gate.
    pub quality_min_chars: usize,
}

impl Default for DocsortConfig {
    fn default() -> Self {
        Self {
            base_dir: PathBuf::from("docsort"),
            ocr_languages: "deu+eng".to_string(),
            ollama_url: "http://localhost:11434".to_string(),
            llm_model: "llama3.2".to_string(),
            embed_model: "nomic-embed-text".to_string(),
            ocr_concurrency: 2,
            llm_concurrency: 1,
            stability_checks: 3,
            stability_interval_secs: 2,
            gc_max_age_days: 7,
            quality_min_alpha_ratio: 0.3,
            quality_min_chars: 50,
        }
    }
}

impl DocsortConfig {
    pub fn inbox_dir(&self) -> PathBuf {
        self.base_dir.join("inbox")
    }

    pub fn processing_dir(&self) -> PathBuf {
        self.base_dir.join("processing")
    }

    pub fn tmp_dir(&self) -> PathBuf {
        self.base_dir.join("tmp")
    }

    pub fn output_dir(&self) -> PathBuf {
        self.base_dir.join("output")
    }

    pub fn duplicates_dir(&self) -> PathBuf {
        self.base_dir.join("output").join("_duplicates")
    }

    pub fn failed_dir(&self) -> PathBuf {
        self.base_dir.join("failed")
    }

    pub fn db_dir(&self) -> PathBuf {
        self.base_dir.join("db")
    }

    pub fn db_path(&self) -> PathBuf {
        self.base_dir.join("db").join("docsort.sqlite")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.base_dir.join("logs")
    }

    pub fn doc_tmp_dir(&self, doc_id: i64) -> PathBuf {
        self.tmp_dir().join(doc_id.to_string())
    }

    /// Ensure all required directories exist.
    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        let dirs = [
            self.inbox_dir(),
            self.processing_dir(),
            self.tmp_dir(),
            self.output_dir(),
            self.duplicates_dir(),
            self.failed_dir(),
            self.db_dir(),
            self.logs_dir(),
        ];
        for dir in &dirs {
            std::fs::create_dir_all(dir)?;
        }
        Ok(())
    }

    /// Load config from TOML file, falling back to defaults.
    pub fn load(path: &Path) -> crate::Result<Self> {
        if path.exists() {
            let content = std::fs::read_to_string(path)
                .map_err(|e| crate::DocsortError::Config(e.to_string()))?;
            toml_from_str(&content)
        } else {
            Ok(Self::default())
        }
    }
}

fn toml_from_str(s: &str) -> crate::Result<DocsortConfig> {
    // Simple TOML parsing using serde — we'll use a minimal approach
    // For now, fall back to default if parsing fails
    // In production, add toml crate as dependency
    let _ = s;
    Ok(DocsortConfig::default())
}
