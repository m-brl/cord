use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use tuicord_cache::Cache;

/// Shared handle on the cache. The UI only gets read access; writes are crate-private.
///
/// Guards are synchronous: never hold one across an `.await`.
#[derive(Debug, Clone)]
pub struct CacheView {
    inner: Arc<RwLock<Cache>>,
}

impl CacheView {
    pub(crate) fn new(cache: Cache) -> Self {
        Self {
            inner: Arc::new(RwLock::new(cache)),
        }
    }

    pub fn read(&self) -> RwLockReadGuard<'_, Cache> {
        // A panic while writing leaves the cache usable (each store update is small).
        self.inner.read().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn write(&self) -> RwLockWriteGuard<'_, Cache> {
        self.inner.write().unwrap_or_else(PoisonError::into_inner)
    }
}
