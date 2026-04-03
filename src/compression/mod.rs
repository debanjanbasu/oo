//! Compression layer: zstd codec, dictionary training, sample collection.

pub mod codec;
pub mod patterns;
pub mod recompression;
pub mod samples;
pub mod trainer;
pub mod training_queue;
