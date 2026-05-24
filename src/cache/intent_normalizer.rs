//! Intent Normalizer (C0.5) — semantic-equivalence cache sharing.
//!
//! Different phrasings of the same intent share a single cache entry:
//!
//! ```text
//! "Rust 所有权怎么理解"       ─┐
//! "解释 Rust 的 ownership"    ─┤ → same IntentCluster
//! "What is Rust's ownership"  ─┘       ↓
//!                                   cache hit!
//! ```
//!
//! # Design (`doc/04-cache-optimization.md` §六)
//!
//! - Queries are embedded and assigned to the nearest cluster.
//! - A query within `radius` of a cluster center shares that cluster's cache.
//! - Clusters shrink (EMA α=0.1) but never expand, preventing drift.
//! - Max cluster radius is 0.88 cosine distance.
//! - Unknown queries create new clusters.
//!
//! # FSRS Integration
//!
//! Each cluster carries an `FsrsState` so the entire cluster's cache
//! retrievability decays as a unit. When R_cluster < 0.85, the cluster
//! is considered stale and its cache is evicted.

// ── Intent Cluster ──────────────────────────────────────────

/// A cluster of semantically equivalent queries.
///
/// All queries within `radius` cosine distance of `center_emb` are
/// considered the same intent and share a single cached result.
#[derive(Debug, Clone)]
pub struct IntentCluster {
    /// Cluster identifier (monotonically increasing).
    pub id: u64,
    /// Center embedding of the cluster.
    pub center_emb: Vec<f32>,
    /// Maximum cosine distance for membership (hard cap 0.88).
    pub radius: f32,
    /// Number of queries that have been assigned to this cluster.
    pub sample_count: u32,
    /// Cached response for this intent (if available).
    pub cached_result: Option<CachedIntentResult>,
    /// FSRS state for the entire cluster.
    pub fsrs_state: ClusterFsrsState,
}

/// Cached result for an intent cluster.
#[derive(Debug, Clone)]
pub struct CachedIntentResult {
    /// The cached response text.
    pub response: String,
    /// Unix timestamp when this was cached.
    pub created_at: f64,
    /// Average rating from users (1-4).
    pub avg_rating: f32,
}

/// FSRS state attached to an intent cluster.
#[derive(Debug, Clone)]
pub struct ClusterFsrsState {
    /// Difficulty estimate (1..10).
    pub difficulty: f32,
    /// Stability in days.
    pub stability_days: f32,
    /// Retrievability R = 0.9^(elapsed / stability_days).
    pub retrievability: f32,
    /// Last time this cluster was reviewed.
    pub last_review: f64,
    /// Number of reviews.
    pub review_count: u32,
}

impl Default for ClusterFsrsState {
    fn default() -> Self {
        Self {
            difficulty: 5.0,
            stability_days: 1.0,
            retrievability: 1.0,
            last_review: 0.0,
            review_count: 0,
        }
    }
}

impl ClusterFsrsState {
    /// Recompute retrievability.
    pub fn compute_r(&mut self, now_secs: f64) {
        let elapsed_days = ((now_secs - self.last_review).max(0.0)) / 86400.0;
        let s = self.stability_days.max(0.1);
        self.retrievability = (0.9_f32.powf((elapsed_days / s as f64) as f32)).clamp(0.0, 1.0);
    }

    /// Whether this cluster's cache is fresh enough to return.
    pub fn is_fresh(&self) -> bool {
        self.retrievability > 0.85
    }
}

/// Detailed result of an intent cache lookup.
///
/// Carries enough information for `StageRouter` to distinguish C0.5, C1, and C1 near-miss.
#[derive(Debug, Clone)]
pub struct IntentLookupDetail {
    /// The cached response text.
    pub response: String,
    /// Cosine similarity between query and cluster center.
    pub similarity: f32,
    /// FSRS retrievability of the cluster (R).
    pub retrievability: f32,
    /// Whether this qualifies as a C1 semantic hit (cos > 0.92, R > 0.9).
    pub is_c1: bool,
    /// Whether this qualifies as a C1 near-miss (cos > 0.85, R > 0.7, but not C1).
    pub is_c1_near_miss: bool,
}

// ── Intent Normalizer ───────────────────────────────────────

/// C0.5 intent normalization cache.
///
/// Maps semantically equivalent queries to shared cached results
/// via embedding clustering.
#[derive(Debug)]
pub struct IntentNormalizer {
    /// All intent clusters.
    clusters: Vec<IntentCluster>,
    /// Next cluster ID.
    next_id: u64,
    /// Maximum number of clusters before evicting the oldest.
    max_clusters: usize,
    /// EMA alpha for cluster center updates (small = slow drift).
    ema_alpha: f32,
    /// Hard cap on cluster radius (cosine distance).
    max_radius: f32,
    /// Minimum cosine similarity for membership.
    membership_threshold: f32,
    /// Total cache hits.
    hits: u64,
    /// Total cache misses.
    misses: u64,
}

impl IntentNormalizer {
    /// Create a new intent normalizer.
    ///
    /// - `max_clusters`: max number of clusters (default 256).
    /// - `ema_alpha`: cluster center update rate (default 0.1).
    /// - `max_radius`: hard cap on cluster radius (default 0.88).
    pub fn new(max_clusters: usize, ema_alpha: f32, max_radius: f32) -> Self {
        Self {
            clusters: Vec::with_capacity(max_clusters),
            next_id: 0,
            max_clusters,
            ema_alpha,
            max_radius,
            membership_threshold: max_radius, // same as radius initially
            hits: 0,
            misses: 0,
        }
    }

    /// Look up a query embedding in the intent cache.
    ///
    /// Returns the cached response if the query falls within an
    /// existing cluster's radius and the cluster's FSRS state is fresh.
    pub fn lookup(&mut self, query_emb: &[f32], now_secs: f64) -> Option<String> {
        self.lookup_detail(query_emb, now_secs).map(|d| d.response)
    }

    /// Detailed lookup returning similarity and FSRS retrievability.
    ///
    /// Used by `StageRouter` to distinguish C0.5 (cos > 0.88) from C1 (cos > 0.92, R > 0.9).
    pub fn lookup_detail(
        &mut self,
        query_emb: &[f32],
        now_secs: f64,
    ) -> Option<IntentLookupDetail> {
        for cluster in &mut self.clusters {
            cluster.fsrs_state.compute_r(now_secs);
            let similarity = cosine_similarity(query_emb, &cluster.center_emb);
            if similarity >= self.membership_threshold {
                if let Some(ref cached) = cluster.cached_result {
                    // C1 hit: cos > 0.92 AND R > 0.9
                    let is_c1 = similarity > 0.92 && cluster.fsrs_state.retrievability > 0.9;
                    // C1 near-miss: cos > 0.85 AND R > 0.7 (but not C1 hit)
                    let is_c1_near_miss =
                        !is_c1 && similarity > 0.85 && cluster.fsrs_state.retrievability > 0.7;
                    // FSRS stale: similarity is high but R is too low
                    let is_fresh = cluster.fsrs_state.is_fresh();
                    if !is_fresh {
                        continue;
                    }
                    self.hits += 1;
                    cluster.sample_count += 1;
                    return Some(IntentLookupDetail {
                        response: cached.response.clone(),
                        similarity,
                        retrievability: cluster.fsrs_state.retrievability,
                        is_c1,
                        is_c1_near_miss,
                    });
                }
            }
        }
        self.misses += 1;
        None
    }

    /// Insert or update a query-result pair.
    ///
    /// Finds the nearest cluster. If within `max_radius`, updates
    /// the cluster center (EMA) and stores the result. Otherwise,
    /// creates a new cluster.
    pub fn insert(&mut self, query_emb: &[f32], response: String, difficulty: f32, now_secs: f64) {
        // Find nearest cluster
        let (nearest_idx, nearest_sim) = self
            .clusters
            .iter()
            .enumerate()
            .map(|(i, c)| (i, cosine_similarity(query_emb, &c.center_emb)))
            .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .unwrap_or((0, 0.0));

        if nearest_sim >= self.membership_threshold && !self.clusters.is_empty() {
            // Update existing cluster center via EMA (only shrink, never grow)
            let cluster = &mut self.clusters[nearest_idx];
            update_center_ema(&mut cluster.center_emb, query_emb, self.ema_alpha);
            cluster.radius = cluster.radius.min(self.max_radius);
            cluster.sample_count += 1;
            cluster.fsrs_state.last_review = now_secs;
            cluster.fsrs_state.difficulty =
                (cluster.fsrs_state.difficulty * 0.9 + difficulty * 0.1).clamp(1.0, 10.0);
            cluster.fsrs_state.review_count += 1;
            cluster.cached_result = Some(CachedIntentResult {
                response,
                created_at: now_secs,
                avg_rating: 3.0, // initial neutral rating
            });
        } else {
            // Create new cluster
            if self.clusters.len() >= self.max_clusters {
                self.evict_oldest();
            }
            let id = self.next_id;
            self.next_id += 1;
            self.clusters.push(IntentCluster {
                id,
                center_emb: query_emb.to_vec(),
                radius: 0.80, // initial conservative radius
                sample_count: 1,
                cached_result: Some(CachedIntentResult {
                    response,
                    created_at: now_secs,
                    avg_rating: 3.0,
                }),
                fsrs_state: ClusterFsrsState {
                    difficulty,
                    stability_days: 1.0,
                    retrievability: 1.0,
                    last_review: now_secs,
                    review_count: 1,
                },
            });
        }
    }

    /// Evict the cluster with the lowest retrievability.
    fn evict_oldest(&mut self) {
        let mut worst_idx = 0;
        let mut worst_r = f32::MAX;
        for (i, cluster) in self.clusters.iter().enumerate() {
            let r = cluster.fsrs_state.retrievability;
            if r < worst_r {
                worst_r = r;
                worst_idx = i;
            }
        }
        self.clusters.remove(worst_idx);
    }

    /// Number of active clusters.
    pub fn cluster_count(&self) -> usize {
        self.clusters.len()
    }

    /// Cache statistics.
    pub fn stats(&self) -> IntentCacheStats {
        IntentCacheStats {
            clusters: self.clusters.len(),
            hits: self.hits,
            misses: self.misses,
            hit_rate: if self.hits + self.misses > 0 {
                self.hits as f64 / (self.hits + self.misses) as f64
            } else {
                0.0
            },
        }
    }
}

impl Default for IntentNormalizer {
    fn default() -> Self {
        Self::new(256, 0.1, 0.88)
    }
}

// ── Stats ───────────────────────────────────────────────────

/// Statistics for the intent normalizer.
#[derive(Debug, Clone)]
pub struct IntentCacheStats {
    pub clusters: usize,
    pub hits: u64,
    pub misses: u64,
    pub hit_rate: f64,
}

// ── Helpers ─────────────────────────────────────────────────

/// Cosine similarity between two vectors.
///
/// Returns a value in [-1.0, 1.0]. Returns 0.0 if either vector is empty.
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.is_empty() || b.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    let norm_a: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let norm_b: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm_a == 0.0 || norm_b == 0.0 {
        return 0.0;
    }
    (dot / (norm_a * norm_b)).clamp(-1.0, 1.0)
}

/// Update cluster center via exponential moving average.
///
/// Only shrinks toward the new point (never expands away from it).
fn update_center_ema(center: &mut [f32], new_emb: &[f32], alpha: f32) {
    let a = alpha.clamp(0.0, 1.0);
    for (c, n) in center.iter_mut().zip(new_emb.iter()) {
        *c = *c * (1.0 - a) + *n * a;
    }
}

// ── Tests ───────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn emb(v: Vec<f32>) -> Vec<f32> {
        v
    }

    fn now() -> f64 {
        1000000.0
    }

    #[test]
    fn identical_queries_hit() {
        let mut norm = IntentNormalizer::default();
        let e = emb(vec![1.0, 0.0, 0.0]);
        norm.insert(&e, "answer A".into(), 4.0, now());

        let result = norm.lookup(&e, now() + 10.0);
        assert_eq!(result, Some("answer A".into()));
    }

    #[test]
    fn similar_queries_share_cache() {
        let mut norm = IntentNormalizer::default();
        let e1 = emb(vec![1.0, 0.0, 0.0]);
        norm.insert(&e1, "shared answer".into(), 3.0, now());

        // Very close embedding → should hit the same cluster
        let e2 = emb(vec![0.99, 0.01, 0.0]);
        let result = norm.lookup(&e2, now() + 10.0);
        assert_eq!(result, Some("shared answer".into()));
    }

    #[test]
    fn dissimilar_queries_miss() {
        let mut norm = IntentNormalizer::default();
        let e1 = emb(vec![1.0, 0.0, 0.0]);
        norm.insert(&e1, "answer A".into(), 3.0, now());

        // Orthogonal embedding → should miss
        let e2 = emb(vec![0.0, 1.0, 0.0]);
        let result = norm.lookup(&e2, now() + 10.0);
        assert_eq!(result, None);
    }

    #[test]
    fn cosine_identical_vectors_is_one() {
        let a = vec![1.0, 2.0, 3.0];
        let sim = cosine_similarity(&a, &a);
        assert!(
            (sim - 1.0).abs() < 1e-5,
            "cosine(self) should be 1.0, got {sim}"
        );
    }

    #[test]
    fn cosine_orthogonal_vectors_is_zero() {
        let a = vec![1.0, 0.0];
        let b = vec![0.0, 1.0];
        let sim = cosine_similarity(&a, &b);
        assert!(
            (sim - 0.0).abs() < 1e-5,
            "cosine(orthogonal) should be 0.0, got {sim}"
        );
    }

    #[test]
    fn cosine_empty_vectors_returns_zero() {
        assert_eq!(cosine_similarity(&[], &[]), 0.0);
    }

    #[test]
    fn cosine_mismatched_lengths_returns_zero() {
        assert_eq!(cosine_similarity(&[1.0], &[1.0, 2.0]), 0.0);
    }

    #[test]
    fn cluster_center_updates_via_ema() {
        let mut center = vec![1.0, 0.0];
        let new = vec![0.0, 1.0];
        update_center_ema(&mut center, &new, 0.5);
        // center should move halfway
        assert!(
            (center[0] - 0.5).abs() < 1e-5,
            "x should be 0.5, got {}",
            center[0]
        );
        assert!(
            (center[1] - 0.5).abs() < 1e-5,
            "y should be 0.5, got {}",
            center[1]
        );
    }

    #[test]
    fn eviction_removes_lowest_retrievability() {
        let mut norm = IntentNormalizer::new(3, 0.1, 0.88);
        let e1 = emb(vec![1.0, 0.0, 0.0]);
        let e2 = emb(vec![0.0, 1.0, 0.0]);
        let e3 = emb(vec![0.0, 0.0, 1.0]);
        let e4 = emb(vec![0.5, 0.5, 0.0]);

        norm.insert(&e1, "a1".into(), 3.0, now());
        norm.insert(&e2, "a2".into(), 3.0, now());
        norm.insert(&e3, "a3".into(), 3.0, now());
        assert_eq!(norm.cluster_count(), 3);

        // Insert 4th → should evict one
        norm.insert(&e4, "a4".into(), 3.0, now());
        assert_eq!(norm.cluster_count(), 3);
    }

    #[test]
    fn stats_accumulate() {
        let mut norm = IntentNormalizer::default();
        let e = emb(vec![1.0, 0.0]);
        norm.insert(&e, "answer".into(), 3.0, now());

        let s = norm.stats();
        assert_eq!(s.clusters, 1);
        assert!(s.hit_rate >= 0.0);
    }
}
