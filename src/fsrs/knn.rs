//! KNN difficulty database for FSRS Oracle.
//!
//! Stores (query_embedding, observed_difficulty) pairs and estimates
//! difficulty for new queries via cosine-distance-weighted averaging.

use crate::utils::now_secs;
use std::sync::atomic::{AtomicU64, Ordering};

/// A single entry in the KNN difficulty database.
#[derive(Debug, Clone)]
pub struct KnnEntry {
    /// Query embedding vector.
    pub embedding: Vec<f32>,
    /// Observed difficulty (D_task) from previous execution.
    pub difficulty: f32,
    /// When this was recorded.
    pub timestamp: f64,
}

/// Thread-safe KNN database with cosine-similarity lookup and oldest-eviction.
#[derive(Debug)]
pub struct KnnDatabase {
    entries: parking_lot::RwLock<Vec<KnnEntry>>,
    max_entries: usize,
    total_inserts: AtomicU64,
}

impl KnnDatabase {
    /// Create a new KNN database.
    pub fn new(max_entries: usize) -> Self {
        Self {
            entries: parking_lot::RwLock::new(Vec::with_capacity(1024)),
            max_entries,
            total_inserts: AtomicU64::new(0),
        }
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.entries.read().len()
    }

    /// Returns true if the database contains no entries.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Estimate difficulty for a query embedding using K-nearest neighbors.
    ///
    /// Finds the K most similar historical queries and computes a
    /// distance-weighted average of their observed difficulties.
    ///
    /// # Cold Start
    ///
    /// When no neighbors exist, returns 8.0 (→ DeepPath), consistent
    /// with the mitigation in `doc/appendices/known-defects.md` §八.
    pub fn estimate_difficulty(&self, query_emb: &[f32], k: usize) -> f32 {
        let db = self.entries.read();
        if db.is_empty() {
            return 8.0; // cold start → DeepPath
        }

        let mut scored: Vec<(f32, f32)> = db
            .iter()
            .map(|entry| {
                let sim = super::super::cache::intent_normalizer::cosine_similarity(
                    query_emb,
                    &entry.embedding,
                );
                (sim, entry.difficulty)
            })
            .collect();

        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

        let k = k.min(scored.len());
        let top: Vec<&(f32, f32)> = scored.iter().take(k).collect();

        let total_weight: f32 = top.iter().map(|(sim, _)| sim.max(0.0)).sum();
        if total_weight <= 0.0 {
            return 5.0; // fallback
        }

        let weighted_d: f32 =
            top.iter().map(|(sim, d)| sim.max(0.0) * d).sum::<f32>() / total_weight;

        weighted_d.clamp(1.0, 10.0)
    }

    /// Record a new entry after execution completes.
    ///
    /// If at capacity, evicts the oldest entry by timestamp.
    pub fn record(&self, query_emb: Vec<f32>, observed_difficulty: f32) {
        let mut db = self.entries.write();
        if db.len() >= self.max_entries {
            if let Some(oldest_idx) = db
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    a.timestamp
                        .partial_cmp(&b.timestamp)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|(i, _)| i)
            {
                db.remove(oldest_idx);
            }
        }
        db.push(KnnEntry {
            embedding: query_emb,
            difficulty: observed_difficulty.clamp(1.0, 10.0),
            timestamp: now_secs(),
        });
        self.total_inserts.fetch_add(1, Ordering::Relaxed);
    }
}
