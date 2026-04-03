//! Pattern extraction for dictionary training.
//!
//! Extracts statistical patterns from user data without storing raw content.
//! Patterns include n-grams, templates, and frequency maps that improve
//! compression without compromising privacy.

use std::{collections::HashMap, fmt::Display, str};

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
pub fn extract_chat_pattern(sender: &str, content: &str, msg_type: impl Display) -> ChatPattern {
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

/// Extract emojis from text.
///
/// Handles common emoji patterns including:
/// - Unicode emojis (😀, 🎉, etc.)
/// - Emoji sequences with skin tone modifiers
/// - ZWJ sequences (family emojis, etc.)
fn extract_emojis(text: &str) -> Vec<&str> {
    let mut emojis = Vec::new();
    let chars: Vec<char> = text.chars().collect();

    // Precompute cumulative byte offsets for O(1) char→byte lookups.
    let byte_offsets: Vec<usize> = {
        let mut offsets = Vec::with_capacity(chars.len() + 1);
        let mut offset = 0;
        for c in &chars {
            offsets.push(offset);
            offset += c.len_utf8();
        }
        offsets.push(offset);
        offsets
    };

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
                    // After ZWJ, skip up to 2 non-emoji modifiers (e.g. variation
                    // selectors) but only if followed by an actual emoji char.
                    let mut skip_count = 0;
                    while i < chars.len()
                        && !is_emoji_char(chars[i])
                        && !is_emoji_modifier(chars[i])
                        && skip_count < 2
                    {
                        i += 1;
                        skip_count += 1;
                    }
                    // If we didn't land on an emoji, the ZWJ sequence is broken;
                    // rewind the skipped non-emoji chars so they aren't included.
                    if i < chars.len() && !is_emoji_char(chars[i]) && !is_emoji_modifier(chars[i]) {
                        i -= skip_count;
                        break;
                    }
                    if i >= chars.len() {
                        i -= skip_count;
                        break;
                    }
                } else if is_emoji_char(next) {
                    // Might be part of a sequence
                    i += 1;
                } else {
                    break;
                }
            }

            // Extract the emoji slice using precomputed byte offsets
            if let Some(emoji) = text.get(byte_offsets[start]..byte_offsets[i]) {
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

/// Extract a structured pattern from field names.
///
/// # Privacy
/// - Records only field names (keys), never values
/// - Generates a structural template from the sorted key set
pub fn extract_structured_pattern(keys: &[&str]) -> StructuredPattern {
    let mut sorted_keys: Vec<String> = keys.iter().map(ToString::to_string).collect();
    sorted_keys.sort();
    StructuredPattern {
        template: sorted_keys.join(":"),
        keys: sorted_keys,
    }
}
