//! Pattern aggregation and training data generation.

use std::collections::HashSet;

use crate::compression::patterns::{ChatPattern, StructuredPattern};

use super::AggregatedPatterns;

/// Merge a chat pattern into aggregated patterns.
pub(super) fn merge_chat_pattern(
    aggregated: &mut AggregatedPatterns,
    pattern: &ChatPattern,
    existing_templates: &mut HashSet<String>,
) {
    for (word, count) in &pattern.word_freq {
        *aggregated.word_freq.entry(word.clone()).or_default() += count;
    }
    for (emoji, count) in &pattern.emoji_freq {
        *aggregated.emoji_freq.entry(emoji.clone()).or_default() += count;
    }
    for template in &pattern.templates {
        if existing_templates.insert(template.clone()) {
            aggregated.templates.push(template.clone());
        }
    }
}

/// Merge a structured pattern into aggregated patterns.
pub(super) fn merge_structured_pattern(
    aggregated: &mut AggregatedPatterns,
    pattern: &StructuredPattern,
) {
    let template_key = format!("template:{}", pattern.template);
    *aggregated.word_freq.entry(template_key).or_default() += 1;
    for key in &pattern.keys {
        let key_entry = format!("key:{key}");
        *aggregated.word_freq.entry(key_entry).or_default() += 1;
    }
}

// SAFETY: Truncation is handled by try_from fallback to usize::MAX, then clamped by cap.
#[allow(clippy::cast_possible_truncation)]
fn capped_repetitions(count: u64, cap: usize) -> usize {
    usize::try_from(count).unwrap_or(usize::MAX).min(cap)
}

fn estimate_sample_capacity(
    aggregated: &AggregatedPatterns,
    weighted_words: &[(&String, &u64)],
) -> usize {
    let word_slots: usize = weighted_words
        .iter()
        .take(5000)
        .map(|(_, count)| capped_repetitions(**count, 10))
        .sum();
    let emoji_slots: usize = aggregated
        .emoji_freq
        .values()
        .take(1000)
        .map(|count| capped_repetitions(*count, 5))
        .sum();
    word_slots
        .saturating_add(emoji_slots)
        .saturating_add(aggregated.templates.len().min(500))
}

/// Convert aggregated patterns to training samples for zstd.
pub fn patterns_to_training_samples(aggregated: &AggregatedPatterns) -> Vec<Vec<u8>> {
    let mut weighted_words: Vec<_> = aggregated.word_freq.iter().collect();
    weighted_words.sort_by(|a, b| b.1.cmp(a.1));

    let mut samples = Vec::with_capacity(estimate_sample_capacity(aggregated, &weighted_words));

    for (word, count) in weighted_words.iter().take(5000) {
        for _ in 0..capped_repetitions(**count, 10) {
            samples.push(word.as_bytes().to_vec());
        }
    }

    for (emoji, count) in aggregated.emoji_freq.iter().take(1000) {
        for _ in 0..capped_repetitions(*count, 5) {
            samples.push(emoji.as_bytes().to_vec());
        }
    }

    for template in aggregated.templates.iter().take(500) {
        samples.push(template.as_bytes().to_vec());
    }

    samples
}
