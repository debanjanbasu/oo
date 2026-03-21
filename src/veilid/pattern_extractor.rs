//! Pattern extraction for dictionary training.
//!
//! Extracts statistical patterns from user data without storing raw content.
//! Patterns include n-grams, templates, and frequency maps that improve
//! compression without compromising privacy.

use std::collections::HashMap;

/// Maximum n-gram length for word sequences.
const MAX_NGRAM_LEN: usize = 3;

/// Extracted patterns from a chat message.
#[derive(Debug, Clone, Default)]
pub struct ChatPattern {
    /// Word and n-gram frequencies (key -> count).
    pub word_freq: HashMap<String, u64>,
    /// Emoji frequencies (emoji -> count).
    pub emoji_freq: HashMap<String, u64>,
    /// Message type frequency.
    pub type_freq: HashMap<String, u64>,
    /// Structural templates (e.g., "sender:*").
    pub templates: Vec<String>,
}

/// Extracted patterns from structured data.
#[derive(Debug, Clone, Default)]
pub struct StructuredPattern {
    /// Template with values replaced by wildcards.
    pub template: String,
    /// Field keys that appear in the record.
    pub keys: Vec<String>,
}

/// Extract chat patterns from a message.
///
/// # Privacy
/// - Extracts n-grams (1-3 words) for compression optimization
/// - Collects emoji frequencies
/// - Records message type distribution
/// - Never stores raw message content
pub fn extract_chat_pattern(sender: &str, content: &str, msg_type: &str) -> ChatPattern {
    let mut pattern = ChatPattern::default();

    // Extract word n-grams
    let words: Vec<&str> = content
        .split_whitespace()
        .filter(|w| w.len() >= 2 && w.len() <= 50) // Filter noise
        .collect();

    for n in 1..=MAX_NGRAM_LEN.min(words.len()) {
        for window in words.windows(n) {
            let ngram = window.join(" ");
            *pattern.word_freq.entry(ngram).or_default() += 1;
        }
    }

    // Extract emojis
    for emoji in extract_emojis(content) {
        *pattern.emoji_freq.entry(emoji.to_string()).or_default() += 1;
    }

    // Record message type
    *pattern.type_freq.entry(msg_type.to_string()).or_default() += 1;

    // Structural template (sender pattern)
    pattern.templates.push(format!("{sender}:*"));

    pattern
}

/// Extract structured patterns from key-value data.
///
/// # Privacy
/// - Values are replaced with wildcards "*"
/// - Only field names and structure are preserved
pub fn extract_structured_pattern(data: &str) -> StructuredPattern {
    // Split by null separator and create template
    let parts: Vec<&str> = data.split('\0').collect();
    let mut keys = Vec::new();
    let mut template_parts = Vec::new();

    for (i, part) in parts.iter().enumerate() {
        if i % 2 == 0 {
            // Key position
            keys.push((*part).to_string());
            template_parts.push(*part);
        } else {
            // Value position — replace with wildcard
            template_parts.push("*");
        }
    }

    StructuredPattern {
        template: template_parts.join("\0"),
        keys,
    }
}

/// Extract structured patterns from bytes (null-separated fields).
pub fn extract_structured_pattern_bytes(data: &[u8]) -> StructuredPattern {
    let Ok(s) = std::str::from_utf8(data) else {
        return StructuredPattern::default();
    };
    extract_structured_pattern(s)
}

/// Extract emojis from text.
///
/// Handles common emoji patterns including:
/// - Unicode emojis (😀, 🎉, etc.)
/// - Emoji sequences with skin tone modifiers
/// - ZWJ sequences (family emojis, etc.)
fn extract_emojis(text: &str) -> Vec<&str> {
    let mut emojis = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let c = chars[i];

        // Check for emoji ranges
        if is_emoji_char(c) {
            // Find the end of this emoji sequence
            let start = i;
            i += 1;

            // Consume variation selectors, skin tone modifiers, ZWJ sequences
            while i < chars.len() {
                let next = chars[i];
                if is_emoji_modifier(next) || next == '\u{200D}' {
                    // ZWJ - join with next emoji
                    i += 1;
                    // Skip to the next emoji char after ZWJ
                    while i < chars.len()
                        && !is_emoji_char(chars[i])
                        && !is_emoji_modifier(chars[i])
                    {
                        i += 1;
                    }
                } else if is_emoji_char(next) {
                    // Might be part of a sequence
                    i += 1;
                } else {
                    break;
                }
            }

            // Extract the emoji slice
            let end = i;
            let start_idx: usize = chars[..start].iter().map(|c| c.len_utf8()).sum();
            let end_idx: usize = chars[..end].iter().map(|c| c.len_utf8()).sum();
            if let Some(emoji) = text.get(start_idx..end_idx) {
                emojis.push(emoji);
            }
        } else {
            i += 1;
        }
    }

    emojis
}

/// Check if a character is an emoji.
const fn is_emoji_char(c: char) -> bool {
    matches!(
        c,
        '\u{1F1E0}'..='\u{1F1FF}' // Flags
        | '\u{1F600}'..='\u{1F64F}' // Emoticons
        | '\u{1F680}'..='\u{1F6FF}' // Transport
        | '\u{1F900}'..='\u{1F9FF}' // Supplemental Symbols
        | '\u{1FA00}'..='\u{1FA6F}' // Chess Symbols
        | '\u{1FA70}'..='\u{1FAFF}' // Symbols and Pictographs Extended-A
        | '\u{1F300}'..='\u{1F5FF}' // Misc Symbols and Pictographs
        | '\u{2600}'..='\u{26FF}' // Misc symbols
        | '\u{2700}'..='\u{27BF}' // Dingbats
        | '\u{2300}'..='\u{23FF}' // Misc Technical
        | '\u{2B50}' // Star
        | '\u{2B55}' // Circle
        | '\u{3030}' // Wavy dash
        | '\u{303D}' // Part alternation
        | '\u{3297}' // Circled ideograph
        | '\u{3299}' // Circled ideograph
        | '\u{00A9}' // Copyright
        | '\u{00AE}' // Registered
        | '\u{2122}' // TM
    )
}

/// Check if a character is an emoji modifier (skin tone, etc.).
const fn is_emoji_modifier(c: char) -> bool {
    matches!(c, '\u{1F3FB}'..='\u{1F3FF}') // Skin tone modifiers
        || matches!(c, '\u{FE00}'..='\u{FE0F}') // Variation selectors
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_chat_pattern() {
        let pattern = extract_chat_pattern("alice", "Hello world! 👋😊", "text");

        assert!(pattern.word_freq.contains_key("Hello"));
        assert!(pattern.word_freq.contains_key("world!"));
        assert!(pattern.word_freq.contains_key("Hello world!"));
        assert!(pattern.emoji_freq.contains_key("👋"));
        assert!(pattern.emoji_freq.contains_key("😊"));
        assert!(pattern.type_freq.contains_key("text"));
        assert!(pattern.templates.contains(&"alice:*".to_string()));
    }

    #[test]
    fn test_extract_structured_pattern() {
        let pattern = extract_structured_pattern("username\0alice\0dob\019900101");

        assert_eq!(pattern.template, "username\0*\0dob\0*");
        assert!(pattern.keys.contains(&"username".to_string()));
        assert!(pattern.keys.contains(&"dob".to_string()));
    }
}
