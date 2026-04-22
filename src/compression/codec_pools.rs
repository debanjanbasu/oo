use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};

use zstd::bulk::{Compressor, Decompressor};

use super::{MAX_IDLE_CONTEXTS_PER_POOL, PoolKey, sync_lock};

pub(super) struct ContextPool<T> {
    items: sync_lock::Mutex<Vec<T>>,
}

impl<T> Default for ContextPool<T> {
    fn default() -> Self {
        Self {
            items: sync_lock::Mutex::new(Vec::new()),
        }
    }
}

impl<T> ContextPool<T> {
    pub(super) fn take(&self) -> Option<T> {
        sync_lock::lock(&self.items).pop()
    }

    pub(super) fn put(&self, value: T) {
        let mut items = sync_lock::lock(&self.items);
        if items.len() < MAX_IDLE_CONTEXTS_PER_POOL {
            items.push(value);
        }
    }
}

pub(super) struct CodecPools {
    compressors: sync_lock::RwLock<HashMap<PoolKey, Arc<ContextPool<Compressor<'static>>>>>,
    decompressors: sync_lock::RwLock<HashMap<PoolKey, Arc<ContextPool<Decompressor<'static>>>>>,
}

impl Default for CodecPools {
    fn default() -> Self {
        Self {
            compressors: sync_lock::RwLock::new(HashMap::new()),
            decompressors: sync_lock::RwLock::new(HashMap::new()),
        }
    }
}

impl CodecPools {
    pub(super) fn compressor_pool(&self, key: PoolKey) -> Arc<ContextPool<Compressor<'static>>> {
        if let Some(pool) = sync_lock::read(&self.compressors).get(&key).cloned() {
            return pool;
        }

        let mut pools = sync_lock::write(&self.compressors);
        pools
            .entry(key)
            .or_insert_with(|| Arc::new(ContextPool::default()))
            .clone()
    }

    pub(super) fn decompressor_pool(
        &self,
        key: PoolKey,
    ) -> Arc<ContextPool<Decompressor<'static>>> {
        if let Some(pool) = sync_lock::read(&self.decompressors).get(&key).cloned() {
            return pool;
        }

        let mut pools = sync_lock::write(&self.decompressors);
        pools
            .entry(key)
            .or_insert_with(|| Arc::new(ContextPool::default()))
            .clone()
    }

    pub(super) fn clear(&self) {
        sync_lock::write(&self.compressors).clear();
        sync_lock::write(&self.decompressors).clear();
    }

    pub(super) fn prune_structured_versions(&self, valid_versions: &[u64]) {
        sync_lock::write(&self.compressors).retain(|key, _| match *key {
            PoolKey::Plain => true,
            PoolKey::Structured(version) => valid_versions.contains(&version),
        });
        sync_lock::write(&self.decompressors).retain(|key, _| match *key {
            PoolKey::Plain => true,
            PoolKey::Structured(version) => valid_versions.contains(&version),
        });
    }
}

static CODEC_POOLS: OnceLock<CodecPools> = OnceLock::new();

pub(super) fn codec_pools() -> &'static CodecPools {
    CODEC_POOLS.get_or_init(CodecPools::default)
}
