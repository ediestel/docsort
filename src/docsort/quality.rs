use crate::domain::QualityReport;

/// Collapse whitespace, normalize page separators, trim.
pub fn clean_text(raw: &str) -> String {
    let mut result = String::with_capacity(raw.len());
    let mut prev_was_whitespace = false;

    for ch in raw.chars() {
        if ch == '\x0C' {
            // Form feed = page break -> normalize to double newline
            if !result.ends_with('\n') {
                result.push('\n');
            }
            result.push_str("\n--- PAGE BREAK ---\n\n");
            prev_was_whitespace = true;
        } else if ch.is_whitespace() {
            if ch == '\n' {
                // Preserve single newlines but collapse multiple
                if !prev_was_whitespace {
                    result.push('\n');
                }
            } else if !prev_was_whitespace {
                result.push(' ');
            }
            prev_was_whitespace = true;
        } else {
            result.push(ch);
            prev_was_whitespace = false;
        }
    }

    result.trim().to_string()
}

/// Assess OCR text quality. Returns a report indicating whether the text
/// meets minimum thresholds for further processing.
pub fn assess_quality(text: &str, min_alpha_ratio: f64, min_chars: usize) -> QualityReport {
    let char_count = text.chars().count();
    let alphabetic_count = text.chars().filter(|c| c.is_alphabetic()).count();
    let alphabetic_ratio = if char_count > 0 {
        alphabetic_count as f64 / char_count as f64
    } else {
        0.0
    };
    let line_count = text.lines().count();

    let (is_acceptable, reason) = if char_count < min_chars {
        (
            false,
            Some(format!(
                "Too few characters: {char_count} < {min_chars}"
            )),
        )
    } else if alphabetic_ratio < min_alpha_ratio {
        (
            false,
            Some(format!(
                "Low alphabetic ratio: {alphabetic_ratio:.2} < {min_alpha_ratio}"
            )),
        )
    } else {
        (true, None)
    };

    QualityReport {
        char_count,
        alphabetic_ratio,
        line_count,
        is_acceptable,
        reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_clean_text_collapses_whitespace() {
        let input = "Hello    World\n\n\n\nTest";
        let result = clean_text(input);
        assert_eq!(result, "Hello World\nTest");
    }

    #[test]
    fn test_clean_text_page_breaks() {
        let input = "Page 1\x0CPage 2";
        let result = clean_text(input);
        assert!(result.contains("--- PAGE BREAK ---"));
        assert!(result.contains("Page 1"));
        assert!(result.contains("Page 2"));
    }

    #[test]
    fn test_quality_acceptable() {
        let text = "Dies ist ein deutscher Text mit genug Buchstaben.";
        let report = assess_quality(text, 0.3, 10);
        assert!(report.is_acceptable);
    }

    #[test]
    fn test_quality_too_short() {
        let text = "Hi";
        let report = assess_quality(text, 0.3, 50);
        assert!(!report.is_acceptable);
    }

    #[test]
    fn test_quality_low_alpha() {
        let text = "12345678901234567890!!!!!!!!!!!!!!!!!!!!";
        let report = assess_quality(text, 0.3, 10);
        assert!(!report.is_acceptable);
    }
}
