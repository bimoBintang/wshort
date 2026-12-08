//! Process-wide transpile cache.
//!
//! The specifier is part of the key because source maps store the original file
//! name. Two identical sources at different paths must not share an entry.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use deno_ast::MediaType;

/// Bump when transpile options or the emit pipeline changes.
const TRANSPILER_VERSION: u32 = 1;
const DEFAULT_CAPACITY: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct CacheKey {
    specifier: String,
    source_hash: [u8; 32],
    media_type: String,
    transpiler_version: u32,
}

impl CacheKey {
    pub(crate) fn new(specifier: &str, source: &str, media_type: MediaType) -> Self {
        Self {
            specifier: specifier.to_owned(),
            source_hash: *blake3::hash(source.as_bytes()).as_bytes(),
            media_type: format!("{media_type:?}"),
            transpiler_version: TRANSPILER_VERSION,
        }
    }
}

struct CacheInner {
    map: HashMap<CacheKey, Arc<str>>,
    order: VecDeque<CacheKey>,
}

/// Bounded, process-wide cache shared by every plugin isolate.
pub struct ModuleCache {
    inner: Mutex<CacheInner>,
    capacity: usize,
}

impl Default for ModuleCache {
    fn default() -> Self {
        Self::new(DEFAULT_CAPACITY)
    }
}

impl ModuleCache {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            inner: Mutex::new(CacheInner {
                map: HashMap::new(),
                order: VecDeque::new(),
            }),
            capacity: capacity.max(1),
        }
    }

    pub(crate) fn get(&self, key: &CacheKey) -> Option<Arc<str>> {
        let inner = self.inner.lock().ok()?;
        inner.map.get(key).cloned()
    }

    pub(crate) fn insert(&self, key: CacheKey, code: Arc<str>) {
        let Ok(mut inner) = self.inner.lock() else {
            return;
        };

        if inner.map.insert(key.clone(), code).is_none() {
            inner.order.push_back(key);
        }

        while inner.map.len() > self.capacity {
            let Some(old) = inner.order.pop_front() else {
                break;
            };
            inner.map.remove(&old);
        }
    }
}
