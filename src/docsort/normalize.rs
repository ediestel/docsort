use crate::{DocsortError, Result};
use std::path::{Path, PathBuf};
use tracing::info;

/// Supported input file types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileType {
    Pdf,
    Tiff,
    Jpeg,
    Png,
    Unknown,
}

impl FileType {
    pub fn from_extension(ext: &str) -> Self {
        match ext.to_lowercase().as_str() {
            "pdf" => Self::Pdf,
            "tif" | "tiff" => Self::Tiff,
            "jpg" | "jpeg" => Self::Jpeg,
            "png" => Self::Png,
            _ => Self::Unknown,
        }
    }
}

/// Detect file type from extension.
pub fn detect_file_type(path: &Path) -> FileType {
    path.extension()
        .and_then(|e| e.to_str())
        .map(FileType::from_extension)
        .unwrap_or(FileType::Unknown)
}

/// Normalize input file to PDF.
/// - PDF: copy as-is
/// - TIFF/JPEG/PNG: convert to PDF using image + printpdf
/// Returns path to the normalized PDF.
pub async fn normalize_to_pdf(input: &Path, output_dir: &Path) -> Result<PathBuf> {
    let file_type = detect_file_type(input);
    let output_path = output_dir.join("normalized.pdf");

    match file_type {
        FileType::Pdf => {
            tokio::fs::copy(input, &output_path).await.map_err(|e| {
                DocsortError::NormalizationFailed(format!("Failed to copy PDF: {e}"))
            })?;
            info!(doc_path = %input.display(), "PDF copied as-is");
        }
        FileType::Tiff | FileType::Jpeg | FileType::Png => {
            let input = input.to_path_buf();
            let out = output_path.clone();
            tokio::task::spawn_blocking(move || convert_image_to_pdf(&input, &out))
                .await
                .map_err(|e| {
                    DocsortError::NormalizationFailed(format!("Join error: {e}"))
                })??;
            info!(file_type = ?file_type, "Image converted to PDF");
        }
        FileType::Unknown => {
            // Try treating as PDF
            tokio::fs::copy(input, &output_path).await.map_err(|e| {
                DocsortError::NormalizationFailed(format!(
                    "Unknown file type, copy failed: {e}"
                ))
            })?;
        }
    }

    Ok(output_path)
}

fn convert_image_to_pdf(input: &Path, output: &Path) -> Result<()> {
    use printpdf::*;

    let img = ::image::open(input).map_err(|e| {
        DocsortError::NormalizationFailed(format!("Failed to open image: {e}"))
    })?;

    let (width, height) = (img.width(), img.height());

    // Convert to mm at 72 DPI for PDF page size
    let width_mm = Mm(width as f32 * 25.4 / 72.0);
    let height_mm = Mm(height as f32 * 25.4 / 72.0);

    let (doc, page1, layer1) =
        PdfDocument::new("Converted Document", width_mm, height_mm, "Layer 1");

    let current_layer = doc.get_page(page1).get_layer(layer1);

    let rgb_image = img.to_rgba8();
    let raw_pixels = rgb_image.into_raw();

    let image_xobject = ImageXObject {
        width: Px(width as usize),
        height: Px(height as usize),
        color_space: ColorSpace::Rgba,
        bits_per_component: ColorBits::Bit8,
        interpolate: true,
        image_data: raw_pixels,
        image_filter: None,
        clipping_bbox: None,
        smask: None,
    };

    let image = Image::from(image_xobject);
    image.add_to_layer(
        current_layer,
        ImageTransform {
            translate_x: Some(Mm(0.0)),
            translate_y: Some(Mm(0.0)),
            scale_x: Some(width_mm.0 / width as f32),
            scale_y: Some(height_mm.0 / height as f32),
            ..Default::default()
        },
    );

    let pdf_bytes = doc.save_to_bytes().map_err(|e| {
        DocsortError::NormalizationFailed(format!("Failed to save PDF: {e}"))
    })?;

    std::fs::write(output, pdf_bytes).map_err(|e| {
        DocsortError::NormalizationFailed(format!("Failed to write PDF: {e}"))
    })?;

    Ok(())
}
