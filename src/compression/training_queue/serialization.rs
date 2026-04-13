//! Cap'n Proto serialization for training queue models.

use std::collections::HashMap;

use anyhow::{Context, Result};

use crate::{
    helpers::capnp::{pack, unpack},
    models::generated::learned_samples_capnp,
};

use super::{
    AggregatedPatterns, TrainingMetadata, CHAT_PATTERNS_SCHEMA_VERSION,
    STRUCTURED_PATTERNS_SCHEMA_VERSION, TRAINING_METADATA_SCHEMA_VERSION,
};

pub(super) fn sorted_freq_entries(map: &HashMap<String, u64>) -> Vec<(&String, &u64)> {
    let mut entries: Vec<_> = map.iter().collect();
    entries.sort_unstable_by(|a, b| a.0.cmp(b.0));
    entries
}

pub(super) fn serialize_chat_patterns(patterns: &AggregatedPatterns) -> Result<Vec<u8>> {
    let word_entries = sorted_freq_entries(&patterns.word_freq);
    let word_len =
        u32::try_from(word_entries.len()).context("chat word frequency entry count exceeds u32")?;
    let templates_len =
        u32::try_from(patterns.templates.len()).context("chat template count exceeds u32")?;
    let emoji_entries = sorted_freq_entries(&patterns.emoji_freq);
    let emoji_len = u32::try_from(emoji_entries.len())
        .context("chat emoji frequency entry count exceeds u32")?;

    pack::<learned_samples_capnp::ChatPatterns>(|mut root| {
        root.schema_version().set(CHAT_PATTERNS_SCHEMA_VERSION);
        root.last_updated().set(patterns.last_updated);

        let mut words = root.word_freq().init(word_len);
        for (index, (key, count)) in (0..word_len).zip(word_entries.iter()) {
            let mut entry = words.at(index).get();
            entry.key().set_str(key);
            entry.count().set(**count);
        }

        let mut templates = root.templates().init(templates_len);
        for (index, template) in (0..templates_len).zip(patterns.templates.iter()) {
            templates.at(index).set_str(template);
        }

        let mut emojis = root.emoji_freq().init(emoji_len);
        for (index, (key, count)) in (0..emoji_len).zip(emoji_entries.iter()) {
            let mut entry = emojis.at(index).get();
            entry.key().set_str(key);
            entry.count().set(**count);
        }

        root.type_freq().init(0); // Reserved field — always empty; see typeFreq in learned_samples.capnp.
    })
}

pub(super) fn deserialize_chat_patterns(bytes: &[u8]) -> Result<(AggregatedPatterns, u32)> {
    unpack::<learned_samples_capnp::ChatPatterns, _>(bytes, |root| {
        let words = root.word_freq().get();
        let mut word_freq = HashMap::with_capacity(words.len() as usize);
        for i in 0..words.len() {
            let entry = words.at(i);
            word_freq.insert(entry.key().get().as_str()?.to_string(), entry.count());
        }

        let templates_reader = root.templates().get();
        let mut templates = Vec::with_capacity(templates_reader.len() as usize);
        for i in 0..templates_reader.len() {
            templates.push(templates_reader.at(i).get().as_str()?.to_string());
        }

        let emojis = root.emoji_freq().get();
        let mut emoji_freq = HashMap::with_capacity(emojis.len() as usize);
        for i in 0..emojis.len() {
            let entry = emojis.at(i);
            emoji_freq.insert(entry.key().get().as_str()?.to_string(), entry.count());
        }

        Ok((
            AggregatedPatterns {
                word_freq,
                emoji_freq,
                templates,
                last_updated: root.last_updated(),
            },
            root.schema_version(),
        ))
    })
}

pub(super) fn split_structured_freq(
    words: &HashMap<String, u64>,
) -> (HashMap<String, u64>, HashMap<String, u64>) {
    let mut template_freq = HashMap::new();
    let mut key_freq = HashMap::new();

    for (entry, count) in words {
        if let Some(template) = entry.strip_prefix("template:") {
            *template_freq.entry(template.to_string()).or_default() += count;
        } else if let Some(key) = entry.strip_prefix("key:") {
            *key_freq.entry(key.to_string()).or_default() += count;
        } else {
            *template_freq.entry(entry.clone()).or_default() += count;
        }
    }

    (template_freq, key_freq)
}

pub(super) fn serialize_structured_patterns(patterns: &AggregatedPatterns) -> Result<Vec<u8>> {
    let (template_freq, key_freq) = split_structured_freq(&patterns.word_freq);
    let template_entries = sorted_freq_entries(&template_freq);
    let template_len = u32::try_from(template_entries.len())
        .context("structured template frequency entry count exceeds u32")?;
    let key_entries = sorted_freq_entries(&key_freq);
    let key_len = u32::try_from(key_entries.len())
        .context("structured key frequency entry count exceeds u32")?;

    pack::<learned_samples_capnp::StructuredPatterns>(|mut root| {
        root.schema_version()
            .set(STRUCTURED_PATTERNS_SCHEMA_VERSION);
        root.last_updated().set(patterns.last_updated);

        let mut templates = root.template_freq().init(template_len);
        for (index, (key, count)) in (0..template_len).zip(template_entries.iter()) {
            let mut entry = templates.at(index).get();
            entry.key().set_str(key);
            entry.count().set(**count);
        }

        let mut keys = root.key_freq().init(key_len);
        for (index, (key, count)) in (0..key_len).zip(key_entries.iter()) {
            let mut entry = keys.at(index).get();
            entry.key().set_str(key);
            entry.count().set(**count);
        }
    })
}

pub(super) fn deserialize_structured_patterns(bytes: &[u8]) -> Result<(AggregatedPatterns, u32)> {
    unpack::<learned_samples_capnp::StructuredPatterns, _>(bytes, |root| {
        let templates = root.template_freq().get();
        let keys = root.key_freq().get();
        let mut word_freq = HashMap::with_capacity((templates.len() + keys.len()) as usize);

        for i in 0..templates.len() {
            let entry = templates.at(i);
            let key = entry.key().get().as_str()?.to_string();
            word_freq.insert(format!("template:{key}"), entry.count());
        }
        for i in 0..keys.len() {
            let entry = keys.at(i);
            let key = entry.key().get().as_str()?.to_string();
            word_freq.insert(format!("key:{key}"), entry.count());
        }

        Ok((
            AggregatedPatterns {
                word_freq,
                emoji_freq: HashMap::new(),
                templates: Vec::new(),
                last_updated: root.last_updated(),
            },
            root.schema_version(),
        ))
    })
}

pub(super) fn serialize_metadata(metadata: &TrainingMetadata) -> Result<Vec<u8>> {
    pack::<learned_samples_capnp::TrainingMetadata>(|mut root| {
        root.schema_version().set(TRAINING_METADATA_SCHEMA_VERSION);
        root.last_training().set(metadata.last_training);
    })
}

pub(super) fn deserialize_metadata(bytes: &[u8]) -> Result<(TrainingMetadata, u32)> {
    unpack::<learned_samples_capnp::TrainingMetadata, _>(bytes, |root| {
        Ok((
            TrainingMetadata {
                last_training: root.last_training(),
            },
            root.schema_version(),
        ))
    })
}
