use crate::{DocsortError, Result};
use std::path::{Path, PathBuf};
use tracing::{info, warn};

/// Run ocrmypdf on a normalized PDF, producing OCR PDF + sidecar text.
/// Returns (ocr_pdf_path, sidecar_txt_path).
pub async fn run_ocrmypdf(
    input_pdf: &Path,
    output_dir: &Path,
    languages: &str,
) -> Result<(PathBuf, PathBuf)> {
    let ocr_pdf = output_dir.join("ocr.pdf");
    let sidecar = output_dir.join("ocr.txt");

    let output = tokio::process::Command::new("ocrmypdf")
        .arg("-l")
        .arg(languages)
        .arg("--sidecar")
        .arg(&sidecar)
        .arg("--skip-text") // skip pages that already have text
        .arg("--force-ocr") // but force OCR on image-only pages
        .arg(input_pdf)
        .arg(&ocr_pdf)
        .output()
        .await
        .map_err(|e| DocsortError::OcrFailed(format!("Failed to spawn ocrmypdf: {e}")))?;

    // ocrmypdf exit codes:
    // 0 = success
    // 6 = already has text (with --skip-text this means text was found, still OK)
    let code = output.status.code().unwrap_or(-1);
    if code != 0 && code != 6 {
        let stderr = String::from_utf8_lossy(&output.stderr);
        warn!(exit_code = code, "ocrmypdf failed");
        return Err(DocsortError::OcrFailed(format!(
            "ocrmypdf exit code {code}: {stderr}"
        )));
    }

    // If sidecar wasn't created (shouldn't happen with --sidecar), create empty
    if !sidecar.exists() {
        tokio::fs::write(&sidecar, "").await.map_err(|e| {
            DocsortError::OcrFailed(format!("Failed to create empty sidecar: {e}"))
        })?;
    }

    // If OCR PDF wasn't created, the input might already be OCR'd — copy it
    if !ocr_pdf.exists() {
        tokio::fs::copy(input_pdf, &ocr_pdf).await.map_err(|e| {
            DocsortError::OcrFailed(format!("Failed to copy input as ocr.pdf: {e}"))
        })?;
    }

    info!("OCR completed successfully");
    Ok((ocr_pdf, sidecar))
}

/// Check that ocrmypdf is installed and tesseract language data is available.
pub async fn check_ocrmypdf(languages: &str) -> Result<()> {
    let output = tokio::process::Command::new("ocrmypdf")
        .arg("--version")
        .output()
        .await
        .map_err(|e| {
            DocsortError::StartupCheck(format!("ocrmypdf not found: {e}"))
        })?;

    if !output.status.success() {
        return Err(DocsortError::StartupCheck(
            "ocrmypdf --version failed".to_string(),
        ));
    }

    let version = String::from_utf8_lossy(&output.stdout);
    info!(version = %version.trim(), "ocrmypdf found");

    // Check tesseract language data by listing available languages
    let tess_output = tokio::process::Command::new("tesseract")
        .arg("--list-langs")
        .output()
        .await
        .map_err(|e| {
            DocsortError::StartupCheck(format!("tesseract not found: {e}"))
        })?;

    let langs_str = String::from_utf8_lossy(&tess_output.stdout);
    let stderr_str = String::from_utf8_lossy(&tess_output.stderr);
    let all_output = format!("{langs_str}{stderr_str}");

    for lang in languages.split('+') {
        if !all_output.contains(lang) {
            return Err(DocsortError::StartupCheck(format!(
                "Tesseract language '{lang}' not found. Available: {all_output}"
            )));
        }
    }

    info!(languages = languages, "Tesseract language data verified");
    Ok(())
}
