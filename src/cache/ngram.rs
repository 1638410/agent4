use crate::utils::now_secs;
use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};

/// N-gram fingerprint for fast text matching
#[derive(Debug, Clone, Hash, Eq, PartialEq)]
pub struct NgramFingerprint(u64);

/// N-gram cache entry
#[derive(Debug)]
pub struct CacheEntry {
    pub query_fingerprint: u64,
    pub response: String,
    pub created_at: f64,
    pub ttl_secs: u64,
    pub access_count: AtomicU64,
    pub model_id: String,
}

impl Clone for CacheEntry {
    fn clone(&self) -> Self {
        Self {
            query_fingerprint: self.query_fingerprint,
            response: self.response.clone(),
            created_at: self.created_at,
            ttl_secs: self.ttl_secs,
            access_count: AtomicU64::new(self.access_count.load(Ordering::Relaxed)),
            model_id: self.model_id.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheStats {
    pub l0_entries: usize,
    pub l1_entries: usize,
    pub l0_hits: u64,
    pub l1_hits: u64,
    pub l0_misses: u64,
    pub l1_misses: u64,
    pub hit_rate: f64,
    pub max_l0: usize,
    pub max_l1: usize,
}

/// Multi-level n-gram cache
#[derive(Debug)]
pub struct NgramCache {
    /// L0: exact n-gram match, short TTL
    l0: DashMap<u64, CacheEntry>,
    /// L1: semantic-ish n-gram match, longer TTL
    l1: DashMap<u64, CacheEntry>,
    /// Configuration
    ngram_n: usize,
    l0_ttl_secs: u64,
    l1_ttl_secs: u64,
    max_l0: usize,
    max_l1: usize,
    /// Stats
    l0_hits: AtomicU64,
    l1_hits: AtomicU64,
    l0_misses: AtomicU64,
    l1_misses: AtomicU64,
}

impl NgramCache {
    pub fn new(
        ngram_n: usize,
        l0_ttl_secs: u64,
        l1_ttl_secs: u64,
        max_l0: usize,
        max_l1: usize,
    ) -> Self {
        Self {
            l0: DashMap::new(),
            l1: DashMap::new(),
            ngram_n,
            l0_ttl_secs,
            l1_ttl_secs,
            max_l0,
            max_l1,
            l0_hits: AtomicU64::new(0),
            l1_hits: AtomicU64::new(0),
            l0_misses: AtomicU64::new(0),
            l1_misses: AtomicU64::new(0),
        }
    }

    /// Compute n-gram fingerprint for a text
    pub fn fingerprint(&self, text: &str) -> u64 {
        let clean: String = text
            .chars()
            .filter(|c| c.is_alphanumeric() || c.is_whitespace())
            .collect();
        let lower = clean.to_lowercase();
        let words: Vec<&str> = lower.split_whitespace().collect();

        if words.len() < self.ngram_n {
            return djb2_hash(&lower);
        }

        let mut hash: u64 = 0;
        for window in words.windows(self.ngram_n) {
            let ngram = window.join(" ");
            hash = hash.wrapping_mul(31).wrapping_add(djb2_hash(&ngram));
        }
        hash
    }

    /// L0 lookup: exact fingerprint match within TTL
    /// Check a single fingerprint slot for TTL-valid cache hit
    fn check_slot(
        &self,
        cache: &DashMap<u64, CacheEntry>,
        fp: u64,
        hits: &AtomicU64,
    ) -> Option<String> {
        let now = now_secs();
        if let Some(entry) = cache.get(&fp) {
            if now - entry.created_at < entry.ttl_secs as f64 {
                entry.access_count.fetch_add(1, Ordering::Relaxed);
                hits.fetch_add(1, Ordering::Relaxed);
                return Some(entry.response.clone());
            } else {
                drop(entry);
                cache.remove(&fp);
            }
        }
        None
    }

    pub fn l0_get(&self, text: &str) -> Option<String> {
        let fp = self.fingerprint(text);
        if let Some(resp) = self.check_slot(&self.l0, fp, &self.l0_hits) {
            return Some(resp);
        }
        self.l0_misses.fetch_add(1, Ordering::Relaxed);
        None
    }

    /// L1 lookup: broader match with fingerprint permutation
    pub fn l1_get(&self, text: &str) -> Option<String> {
        let fp = self.fingerprint(text);
        let now = now_secs();

        if let Some(resp) = self.check_slot(&self.l1, fp, &self.l1_hits) {
            return Some(resp);
        }

        // Also try nearby fingerprints (substring n-gram match)
        for entry in self.l1.iter() {
            if now - entry.created_at < entry.ttl_secs as f64 {
                let entry_fp = *entry.key();
                if entry_fp == fp.wrapping_mul(3) || entry_fp == fp.wrapping_div(3).max(1) {
                    entry.access_count.fetch_add(1, Ordering::Relaxed);
                    self.l1_hits.fetch_add(1, Ordering::Relaxed);
                    return Some(entry.response.clone());
                }
            }
        }

        self.l1_misses.fetch_add(1, Ordering::Relaxed);
        None
    }

    /// Insert a cache entry, evicting oldest if at capacity
    fn insert_cached(
        &self,
        cache: &DashMap<u64, CacheEntry>,
        max: usize,
        ttl: u64,
        fp: u64,
        response: String,
        model_id: &str,
    ) {
        if cache.len() >= max {
            if let Some(oldest) = cache.iter().min_by_key(|e| e.created_at as u64) {
                let key = *oldest.key();
                drop(oldest);
                cache.remove(&key);
            }
        }
        cache.insert(
            fp,
            CacheEntry {
                query_fingerprint: fp,
                response,
                created_at: now_secs(),
                ttl_secs: ttl,
                access_count: AtomicU64::new(1),
                model_id: model_id.to_string(),
            },
        );
    }

    /// Set L0 cache entry
    pub fn l0_set(&self, text: &str, response: String, model_id: &str) {
        let fp = self.fingerprint(text);
        self.insert_cached(
            &self.l0,
            self.max_l0,
            self.l0_ttl_secs,
            fp,
            response,
            model_id,
        );
    }

    /// Set L1 cache entry
    pub fn l1_set(&self, text: &str, response: String, model_id: &str) {
        let fp = self.fingerprint(text);
        self.insert_cached(
            &self.l1,
            self.max_l1,
            self.l1_ttl_secs,
            fp,
            response,
            model_id,
        );
    }

    /// Cache lookup: L0 then L1
    pub fn get(&self, text: &str) -> Option<String> {
        self.l0_get(text).or_else(|| self.l1_get(text))
    }

    /// Cache set: L0 (fast, short TTL)
    pub fn set(&self, text: &str, response: String, model_id: &str) {
        self.l0_set(text, response, model_id);
    }

    pub fn stats(&self) -> CacheStats {
        let l0_h = self.l0_hits.load(Ordering::Relaxed);
        let l1_h = self.l1_hits.load(Ordering::Relaxed);
        let l0_m = self.l0_misses.load(Ordering::Relaxed);
        let l1_m = self.l1_misses.load(Ordering::Relaxed);
        let total = l0_h + l1_h + l0_m + l1_m;
        CacheStats {
            l0_entries: self.l0.len(),
            l1_entries: self.l1.len(),
            l0_hits: l0_h,
            l1_hits: l1_h,
            l0_misses: l0_m,
            l1_misses: l1_m,
            hit_rate: if total > 0 {
                (l0_h + l1_h) as f64 / total as f64
            } else {
                0.0
            },
            max_l0: self.max_l0,
            max_l1: self.max_l1,
        }
    }
}

/// DJB2 hash function
fn djb2_hash(text: &str) -> u64 {
    let mut hash: u64 = 5381;
    for byte in text.bytes() {
        hash = hash.wrapping_mul(33).wrapping_add(byte as u64);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache() -> NgramCache {
        NgramCache::new(3, 100, 86400, 3600, 8192)
    }

    #[test]
    fn l0_set_and_get() {
        let c = cache();
        c.l0_set("hello world", "response_a".into(), "model1");
        let result = c.l0_get("hello world");
        assert_eq!(result.as_deref(), Some("response_a"));
    }

    #[test]
    fn l0_get_miss() {
        let c = cache();
        let result = c.l0_get("never inserted");
        assert_eq!(result, None);
    }

    #[test]
    fn l1_get_returns_l1_hit() {
        let c = cache();
        c.l1_set("hello world", "response_l1".into(), "model1");
        let result = c.l1_get("hello world");
        assert_eq!(result.as_deref(), Some("response_l1"));
    }

    #[test]
    fn composite_get_tries_l0_first() {
        let c = cache();
        c.l0_set("key", "l0_value".into(), "m");
        c.l1_set("key", "l1_value".into(), "m");
        let result = c.get("key");
        assert_eq!(
            result.as_deref(),
            Some("l0_value"),
            "should return L0 first"
        );
    }

    #[test]
    fn composite_get_falls_back_to_l1() {
        let c = cache();
        c.l1_set("key", "l1_value".into(), "m");
        let result = c.get("key");
        assert_eq!(result.as_deref(), Some("l1_value"));
    }

    #[test]
    fn l0_eviction_on_full() {
        let c = NgramCache::new(3, 1, 86400, 1, 8192); // max_l0 = 1
        c.l0_set("a", "resp_a".into(), "m");
        c.l0_set("b", "resp_b".into(), "m");
        // "a" should be evicted since max_l0=1
        assert_eq!(c.l0_get("a"), None);
        assert_eq!(c.l0_get("b").as_deref(), Some("resp_b"));
    }

    #[test]
    fn stats_track_hits_and_misses() {
        let c = cache();
        c.l0_get("key"); // miss
        c.l0_set("key", "val".into(), "m");
        c.l0_get("key"); // hit
        let s = c.stats();
        assert_eq!(s.l0_hits, 1);
        assert_eq!(s.l0_misses, 1);
    }

    #[test]
    fn fingerprint_is_deterministic() {
        let c = cache();
        let fp1 = c.fingerprint("hello");
        let fp2 = c.fingerprint("hello");
        assert_eq!(fp1, fp2);
    }
}
