use crate::domain::DocumentMetadata;
use regex::Regex;
use sha2::Digest;

// Re-use sha2 crate's Sha256 to produce a template signature (we don't need SHA1 specifically)
type Sha1 = sha2::Sha256;
use std::path::Path;
use unicode_normalization::UnicodeNormalization;

/// Normalize a string for use in cluster keys and filenames:
/// lowercase, NFC normalized, strip non-alphanumeric (keep underscores/hyphens).
pub fn normalize_string(s: &str) -> String {
    s.nfc()
        .collect::<String>()
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '-' {
                c
            } else if c.is_whitespace() {
                '_'
            } else {
                '_'
            }
        })
        .collect::<String>()
        .split('_')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("_")
}

/// Compute template_sig: SHA1 of the first ~40 normalized lines of OCR text.
/// This creates a structural fingerprint of the document layout.
pub fn compute_template_sig(ocr_clean: &str) -> String {
    let lines: Vec<&str> = ocr_clean.lines().take(40).collect();
    let normalized: String = lines
        .iter()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .map(|l| normalize_string(l))
        .collect::<Vec<_>>()
        .join("\n");

    let mut hasher = Sha1::new();
    hasher.update(normalized.as_bytes());
    hex::encode(hasher.finalize())
}

/// Build cluster_key: normalized(sender) + "::" + normalized(doc_type) + "::" + template_sig
pub fn compute_cluster_key(metadata: &DocumentMetadata, template_sig: &str) -> String {
    format!(
        "{}::{}::{}",
        normalize_string(&metadata.sender),
        normalize_string(&metadata.doc_type),
        template_sig
    )
}

/// Build a deterministic filename from metadata.
/// Format: {date}_{sender}_{doc_type}_{title_or_key}.pdf
pub fn build_filename(metadata: &DocumentMetadata) -> String {
    let mut parts: Vec<String> = Vec::new();

    // Date prefix
    if !metadata.doc_date.is_empty() {
        parts.push(sanitize_filename_part(&metadata.doc_date));
    }

    // Sender
    if !metadata.sender.is_empty() {
        parts.push(sanitize_filename_part(&metadata.sender));
    }

    // Doc type
    if !metadata.doc_type.is_empty() {
        parts.push(sanitize_filename_part(&metadata.doc_type));
    }

    // Title or key_id
    if !metadata.title.is_empty() {
        parts.push(sanitize_filename_part(&metadata.title));
    } else if !metadata.key_id.is_empty() {
        parts.push(sanitize_filename_part(&metadata.key_id));
    }

    let base = if parts.is_empty() {
        "document".to_string()
    } else {
        parts.join("_")
    };

    // Truncate to reasonable length
    let truncated = if base.len() > 120 {
        base[..120].to_string()
    } else {
        base
    };

    format!("{truncated}.pdf")
}

/// Sanitize a string for use as a filename part.
fn sanitize_filename_part(s: &str) -> String {
    let re = Regex::new(r"[^a-zA-Z0-9äöüÄÖÜß\-]").unwrap();
    let result = re.replace_all(&s.trim().replace(' ', "-"), "").to_string();
    result
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// Resolve filename collisions by appending __v2, __v3, etc.
pub fn resolve_collision(output_dir: &Path, filename: &str) -> String {
    let target = output_dir.join(filename);
    if !target.exists() {
        return filename.to_string();
    }

    let stem = filename.trim_end_matches(".pdf");
    for i in 2..1000 {
        let candidate = format!("{stem}__v{i}.pdf");
        if !output_dir.join(&candidate).exists() {
            return candidate;
        }
    }

    // Fallback: append UUID fragment
    let uuid_frag = &uuid::Uuid::new_v4().to_string()[..8];
    format!("{stem}__{uuid_frag}.pdf")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_string() {
        assert_eq!(normalize_string("Hello World!"), "hello_world");
        assert_eq!(normalize_string("Ärztekammer Berlin"), "ärztekammer_berlin");
        assert_eq!(normalize_string("  multiple   spaces  "), "multiple_spaces");
    }

    #[test]
    fn test_template_sig_deterministic() {
        let text = "Line 1\nLine 2\nLine 3";
        let sig1 = compute_template_sig(text);
        let sig2 = compute_template_sig(text);
        assert_eq!(sig1, sig2);
    }

    #[test]
    fn test_build_filename() {
        let meta = DocumentMetadata {
            doc_type: "invoice".to_string(),
            sender: "Telekom".to_string(),
            doc_date: "2024-01-15".to_string(),
            key_id: "INV-12345".to_string(),
            title: "Monthly Bill".to_string(),
            filename_suggestion: "".to_string(),
        };
        let name = build_filename(&meta);
        assert!(name.ends_with(".pdf"));
        assert!(name.contains("2024-01-15"));
        assert!(name.contains("Telekom"));
    }

    #[test]
    fn test_resolve_collision_no_conflict() {
        let dir = std::env::temp_dir();
        let name = resolve_collision(&dir, "nonexistent_test_file.pdf");
        assert_eq!(name, "nonexistent_test_file.pdf");
    }
}
