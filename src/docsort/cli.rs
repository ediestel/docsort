use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "docsort", about = "Offline document sorting daemon with OCR + LLM")]
pub struct Cli {
    /// Base directory for docsort data (default: ./docsort)
    #[arg(long, default_value = "docsort")]
    pub base_dir: PathBuf,

    /// Ollama URL
    #[arg(long, default_value = "http://localhost:11434")]
    pub ollama_url: String,

    /// LLM model name
    #[arg(long, default_value = "llama3.2")]
    pub llm_model: String,

    /// OCR languages
    #[arg(long, default_value = "deu+eng")]
    pub ocr_languages: String,

    /// OCR concurrency
    #[arg(long, default_value = "2")]
    pub ocr_concurrency: usize,

    /// LLM concurrency
    #[arg(long, default_value = "1")]
    pub llm_concurrency: usize,

    /// Web dashboard port (0 to disable)
    #[arg(long, default_value = "8484")]
    pub port: u16,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Run the daemon (watch inbox and process documents)
    Daemon,

    /// Show pipeline status
    Status,

    /// Retry a failed document
    Retry {
        /// Document ID (or --all)
        #[arg(long)]
        id: Option<i64>,
        #[arg(long)]
        all: bool,
    },

    /// Re-run OCR on a document
    Reocr {
        #[arg(long)]
        id: Option<i64>,
        #[arg(long)]
        all: bool,
    },

    /// Re-run LLM extraction (reuses existing OCR text)
    Reextract {
        #[arg(long)]
        id: Option<i64>,
        #[arg(long)]
        all: bool,
    },

    /// Clean up old tmp/ directories
    Gc {
        /// Max age in days
        #[arg(long, default_value = "7")]
        max_age_days: u64,
    },
}
