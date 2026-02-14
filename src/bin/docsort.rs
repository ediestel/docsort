use clap::Parser;
use docsort::docsort::cli::{Cli, Command};
use docsort::docsort::config::DocsortConfig;
use docsort::docsort::llm::OllamaClient;
use docsort::docsort::ocr;
use docsort::docsort::pipeline::Pipeline;
use docsort::docsort::web;
use docsort::persistence::repository::{create_pool, DocumentRepository};
use std::time::Duration;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;
use walkdir::WalkDir;

#[tokio::main]
async fn main() {
    let cli = Cli::parse();

    // Build config from CLI args
    let config = DocsortConfig {
        base_dir: cli.base_dir.clone(),
        ollama_url: cli.ollama_url.clone(),
        llm_model: cli.llm_model.clone(),
        ocr_languages: cli.ocr_languages.clone(),
        ocr_concurrency: cli.ocr_concurrency,
        llm_concurrency: cli.llm_concurrency,
        ..DocsortConfig::default()
    };

    // Setup tracing
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(true)
        .json()
        .init();

    // Ensure directories
    if let Err(e) = config.ensure_dirs() {
        error!("Failed to create directories: {e}");
        std::process::exit(1);
    }

    // Create DB pool and repository
    let pool = match create_pool(&config.db_path()) {
        Ok(p) => p,
        Err(e) => {
            error!("Failed to initialize database: {e}");
            std::process::exit(1);
        }
    };
    let port = cli.port;
    let repo = DocumentRepository::new(pool.clone());

    match cli.command {
        Command::Daemon => run_daemon(config, repo, pool, port).await,
        Command::Status => run_status(&repo),
        Command::Retry { id, all } => run_retry(&repo, id, all),
        Command::Reocr { id, all } => run_reocr(&repo, id, all),
        Command::Reextract { id, all } => run_reextract(&repo, id, all),
        Command::Gc { max_age_days } => run_gc(&config, max_age_days),
    }
}

async fn run_daemon(
    config: DocsortConfig,
    repo: DocumentRepository,
    pool: docsort::persistence::repository::DbPool,
    port: u16,
) {
    info!("Starting docsort daemon");

    // Startup checks
    info!("Running startup checks...");

    // Check ocrmypdf
    if let Err(e) = ocr::check_ocrmypdf(&config.ocr_languages).await {
        error!("Startup check failed: {e}");
        std::process::exit(1);
    }

    // Check Ollama
    let llm = OllamaClient::new(&config.ollama_url, &config.llm_model);
    if let Err(e) = llm.check_health().await {
        error!("Startup check failed: {e}");
        std::process::exit(1);
    }

    info!("All startup checks passed");

    // Start web dashboard
    if port > 0 {
        let web_pool = pool.clone();
        tokio::spawn(async move {
            web::start_web_server(web_pool, port).await;
        });
        info!(port = port, url = %format!("http://localhost:{port}"), "Web dashboard started");
    }

    // Run pipeline
    let pipeline = Pipeline::new(config, repo, llm);
    if let Err(e) = pipeline.run().await {
        error!("Pipeline error: {e}");
        std::process::exit(1);
    }
}

fn run_status(repo: &DocumentRepository) {
    match repo.count_by_stage() {
        Ok(counts) => {
            println!("=== Docsort Pipeline Status ===");
            println!();
            let mut total = 0i64;
            for (stage, count) in &counts {
                println!("  {:<15} {}", stage, count);
                total += count;
            }
            println!("  {:<15} {}", "TOTAL", total);
            println!();

            // Recent errors
            match repo.recent_errors(5) {
                Ok(errors) if !errors.is_empty() => {
                    println!("=== Recent Errors ===");
                    for doc in errors {
                        println!(
                            "  [{}] id={} code={} path={}",
                            doc.updated_at,
                            doc.id,
                            doc.error_code.as_deref().unwrap_or("?"),
                            doc.ingest_path,
                        );
                    }
                }
                _ => {}
            }
        }
        Err(e) => {
            error!("Failed to get status: {e}");
        }
    }
}

fn run_retry(repo: &DocumentRepository, id: Option<i64>, all: bool) {
    if let Some(id) = id {
        match repo.retry(id) {
            Ok(()) => println!("Document {id} queued for retry"),
            Err(e) => error!("Retry failed: {e}"),
        }
    } else if all {
        match repo.list_by_stage(docsort::domain::DocumentStage::Failed) {
            Ok(docs) => {
                for doc in &docs {
                    if let Err(e) = repo.retry(doc.id) {
                        error!(doc_id = doc.id, "Retry failed: {e}");
                    }
                }
                println!("Queued {} documents for retry", docs.len());
            }
            Err(e) => error!("Failed to list failed docs: {e}"),
        }
    } else {
        println!("Specify --id <id> or --all");
    }
}

fn run_reocr(repo: &DocumentRepository, id: Option<i64>, all: bool) {
    if let Some(id) = id {
        match repo.reset_to_staged(id) {
            Ok(()) => println!("Document {id} reset to staged for re-OCR"),
            Err(e) => error!("Reset failed: {e}"),
        }
    } else if all {
        println!("Re-OCR --all not yet implemented (specify --id)");
    } else {
        println!("Specify --id <id> or --all");
    }
}

fn run_reextract(repo: &DocumentRepository, id: Option<i64>, all: bool) {
    if let Some(id) = id {
        match repo.reset_to_ocr_done(id) {
            Ok(()) => println!("Document {id} reset to ocr_done for re-extraction"),
            Err(e) => error!("Reset failed: {e}"),
        }
    } else if all {
        println!("Re-extract --all not yet implemented (specify --id)");
    } else {
        println!("Specify --id <id> or --all");
    }
}

fn run_gc(config: &DocsortConfig, max_age_days: u64) {
    let tmp_dir = config.tmp_dir();
    let max_age = Duration::from_secs(max_age_days * 86400);
    let now = std::time::SystemTime::now();
    let mut removed = 0;

    for entry in WalkDir::new(&tmp_dir).min_depth(1).max_depth(1) {
        if let Ok(entry) = entry {
            if entry.file_type().is_dir() {
                if let Ok(meta) = entry.metadata() {
                    if let Ok(modified) = meta.modified() {
                        if let Ok(age) = now.duration_since(modified) {
                            if age > max_age {
                                if let Err(e) = std::fs::remove_dir_all(entry.path()) {
                                    error!(path = %entry.path().display(), "GC remove failed: {e}");
                                } else {
                                    removed += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    println!("GC: removed {removed} tmp directories older than {max_age_days} days");
}
