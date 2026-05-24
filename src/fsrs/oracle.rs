//! FSRS Oracle — zero-inference prediction engine.
//!
//! Predicts cache hit, difficulty, and optimal direction count *before*
//! any LLM inference starts. This is the core of agent4's speed-first
//! architecture (`doc/01-fsrs-oracle.md`).
//!
//! # Current Role
//!
//! **Oracle** — zero-inference pre-judgment of cache hits and difficulty.
//!
//! # Planned Roles (NOT YET IMPLEMENTED)
//!
//! 2. **Preheater** — predicts next request and pre-loads KV prefix + direction prompts.
//!    (See `doc/01-fsrs-oracle.md` §2.2 — `FsrsPreheater`)
//! 3. **Evictor** — traditional FSRS role: evict low-R entries from cache.
//!    (See `doc/01-fsrs-oracle.md` §2.3)
//!
//! # Decision Flow
//!
//! ```text
//! Step 1: C0 exact hash match (0.1ms)     → R_cache > 0.95 → ReturnCached
//! Step 2: C1 semantic + FSRS (5ms)        → cos>0.92, R>0.9 → ReturnCached
//! Step 3: KNN difficulty estimation (2ms) → find 5 neighbors → weighted D
//! Step 4: AutoThink rules + cacheability   → scenario + D_task
//! Step 5: Combined decision                → action + token budget
//! ```

use crate::fsrs::knn::KnnDatabase;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

// ── Predicted Action ────────────────────────────────────────

/// The action recommended by the FSRS Oracle after zero-inference analysis.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub enum PredictedAction {
    /// Return directly from C0/C0.5/C1 cache (zero inference tokens).
    ReturnCached { confidence: f32 },
    /// Generate with hint from a near-miss cache entry.
    FastGenerateWithHint {
        max_tokens: u32,
        hint: Option<String>,
    },
    /// Fast single-shot generation.
    FastGenerate { max_tokens: u32 },
    /// Generate with search tool augmentation.
    FastGenerateWithSearch { max_tokens: u32 },
    /// Multi-direction parallel generation.
    MultiDirection {
        num_directions: usize,
        max_tokens_per_dir: u32,
    },
    /// Full DEEP path (requires --deep flag).
    DeepPath {
        num_directions: usize,
        max_tokens_per_dir: u32,
    },
}

impl PredictedAction {
    /// Estimated latency for this action (milliseconds).
    pub fn estimated_ms(&self) -> f64 {
        match self {
            PredictedAction::ReturnCached { .. } => 5.0,
            PredictedAction::FastGenerateWithHint { .. } => 200.0,
            PredictedAction::FastGenerate { .. } => 500.0,
            PredictedAction::FastGenerateWithSearch { .. } => 1500.0,
            PredictedAction::MultiDirection { .. } => 3000.0,
            PredictedAction::DeepPath { .. } => 25000.0,
        }
    }
}

// ── Predict Request ─────────────────────────────────────────

/// Input parameters for [`FsrsOracle::predict`].
#[derive(Debug, Clone)]
pub struct PredictRequest<'a> {
    /// Embedding of the user query.
    pub query_emb: &'a [f32],
    /// Whether C0 (exact hash) cache was hit.
    pub c0_hit: bool,
    /// Whether C1 (semantic) cache was hit with R > 0.9.
    pub c1_hit: bool,
    /// Whether C1 near-miss (cos>0.85, R>0.7) was found.
    pub c1_near_miss: bool,
    /// AutoThink-classified scenario label.
    pub scenario: &'a str,
    /// Whether this is a cold start (no KNN history).
    pub is_cold_start: bool,
    /// Difficulty from AutoThink + KNN (1..10).
    pub estimated_difficulty: f32,
}

// ── FSRS Oracle ─────────────────────────────────────────────

/// Zero-inference prediction engine with KNN difficulty estimation.
///
/// # Thread Safety
///
/// Uses `parking_lot::RwLock` for internal state and `AtomicU64` for stats.
/// All public methods are &self and can be called concurrently.
#[derive(Debug)]
pub struct FsrsOracle {
    /// FSRS weight vector (19 parameters).
    pub w: [f32; 19],
    /// Per-node FSRS state.
    node_states: parking_lot::RwLock<HashMap<String, super::state::FsrsState>>,
    /// KNN difficulty database.
    knn: KnnDatabase,
    /// EMA direction prior: direction → global success weight.
    direction_prior: parking_lot::RwLock<HashMap<String, f32>>,
    /// Scenario cacheability lookup (populated from AutoThink or config).
    scenario_cacheability: parking_lot::RwLock<HashMap<String, f32>>,
    /// Stats.
    total_decisions: AtomicU64,
    cache_hits: AtomicU64,
}

impl FsrsOracle {
    /// Create a new FSRS Oracle.
    pub fn new(w: [f32; 19]) -> Self {
        Self {
            w,
            node_states: parking_lot::RwLock::new(HashMap::new()),
            knn: KnnDatabase::new(10_000),
            direction_prior: parking_lot::RwLock::new(HashMap::new()),
            scenario_cacheability: parking_lot::RwLock::new(Self::default_scenario_cacheability()),
            total_decisions: AtomicU64::new(0),
            cache_hits: AtomicU64::new(0),
        }
    }

    /// Default scenario cacheability table (from `doc/04-cache-optimization.md`).
    fn default_scenario_cacheability() -> HashMap<String, f32> {
        let mut m = HashMap::new();
        m.insert("code_gen".into(), 0.05);
        m.insert("math_derivation".into(), 0.05);
        m.insert("fact_qa".into(), 0.10);
        m.insert("creative_writing".into(), 0.30);
        m.insert("news_analysis".into(), 0.50);
        m.insert("real_time_data".into(), 0.80);
        m.insert("translation".into(), 0.15);
        m.insert("summarization".into(), 0.20);
        m.insert("general_qa".into(), 0.15);
        m.insert("unknown".into(), 0.20);
        m
    }

    // ── Node State Management ───────────────────────────

    /// Get or create FSRS state for a node.
    pub fn get_or_create(&self, node_id: &str) -> super::state::FsrsState {
        self.node_states
            .read()
            .get(node_id)
            .cloned()
            .unwrap_or_default()
    }

    /// Update a node's rating after execution.
    pub fn update_rating(&self, node_id: &str, rating: u32) {
        if let Some(state) = self.node_states.write().get_mut(node_id) {
            state.update(rating, &self.w);
        }
    }

    /// Record whether a decision was a cache hit.
    pub fn record_decision(&self, was_cache_hit: bool) {
        self.total_decisions.fetch_add(1, Ordering::Relaxed);
        if was_cache_hit {
            self.cache_hits.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Suggest whether a node should expand more children.
    pub fn should_expand(&self, node_id: &str) -> (bool, u32) {
        let state = self.get_or_create(node_id);
        let _potential = state.growth_potential();
        let r = state.retrievability;
        let should = r > 0.7 && state.review_count >= 3;
        let count = if should { state.spawn_count(5) } else { 0 };
        (should, count)
    }

    // ── KNN Difficulty Estimation ───────────────────────

    /// Estimate difficulty for a query embedding using K-nearest neighbors.
    ///
    /// Delegates to `KnnDatabase::estimate_difficulty`.
    pub fn estimate_difficulty_knn(&self, query_emb: &[f32], k: usize) -> f32 {
        self.knn.estimate_difficulty(query_emb, k)
    }

    /// Record a new KNN entry after execution completes.
    ///
    /// Delegates to `KnnDatabase::record`.
    pub fn record_knn_entry(&self, query_emb: Vec<f32>, observed_difficulty: f32) {
        self.knn.record(query_emb, observed_difficulty);
    }

    /// Number of KNN entries.
    pub fn knn_size(&self) -> usize {
        self.knn.len()
    }

    // ── Direction Prior (EMA) ───────────────────────────

    /// Get the EMA prior weight for a direction.
    pub fn direction_weight(&self, direction: &str) -> f32 {
        self.direction_prior
            .read()
            .get(direction)
            .copied()
            .unwrap_or(0.5)
    }

    /// Update direction prior after execution (EMA).
    pub fn update_direction_prior(&self, direction: &str, success: bool) {
        let mut prior = self.direction_prior.write();
        let current = prior.get(direction).copied().unwrap_or(0.5);
        let target = if success { 1.0 } else { 0.0 };
        let alpha = 0.1; // EMA smoothing factor
        let updated = current * (1.0 - alpha) + target * alpha;
        prior.insert(direction.to_string(), updated);
    }

    /// Get top-N directions by EMA prior weight.
    pub fn top_directions(&self, n: usize) -> Vec<(String, f32)> {
        let prior = self.direction_prior.read();
        let mut sorted: Vec<(String, f32)> = prior.iter().map(|(k, v)| (k.clone(), *v)).collect();
        sorted.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        sorted.truncate(n);
        sorted
    }

    // ── Scenario Cacheability ───────────────────────────

    /// Get cacheability for a scenario label.
    pub fn scenario_cacheability(&self, scenario: &str) -> f32 {
        self.scenario_cacheability
            .read()
            .get(scenario)
            .copied()
            .unwrap_or(0.15)
    }

    /// Update scenario cacheability from observed data.
    pub fn update_scenario_cacheability(&self, scenario: &str, hit: bool) {
        let mut sc = self.scenario_cacheability.write();
        let current = sc.get(scenario).copied().unwrap_or(0.15);
        let target = if hit { 1.0 } else { 0.0 };
        let alpha = 0.05;
        sc.insert(
            scenario.to_string(),
            current * (1.0 - alpha) + target * alpha,
        );
    }

    // ── Core Predict Method ─────────────────────────────

    /// Zero-inference prediction: determine the optimal action for a query
    /// *before* any LLM inference starts.
    ///
    /// This is the main entry point for the FSRS Oracle.
    ///
    /// # Arguments
    ///
    /// - `req`: [`PredictRequest`] with all prediction inputs.
    pub fn predict(&self, req: PredictRequest) -> PredictedAction {
        self.total_decisions.fetch_add(1, Ordering::Relaxed);

        // Step 1: C0 exact match → direct return
        if req.c0_hit {
            self.cache_hits.fetch_add(1, Ordering::Relaxed);
            return PredictedAction::ReturnCached { confidence: 0.98 };
        }

        // Step 2: C1 semantic match → direct return
        if req.c1_hit {
            self.cache_hits.fetch_add(1, Ordering::Relaxed);
            return PredictedAction::ReturnCached { confidence: 0.92 };
        }

        // Step 2b: C1 near-miss → generate with hint
        if req.c1_near_miss {
            return PredictedAction::FastGenerateWithHint {
                max_tokens: 300,
                hint: None, // filled in by cache layer
            };
        }

        // Step 3: KNN difficulty estimation
        let d_knn = self.estimate_difficulty_knn(req.query_emb, 5);

        // Step 4: Scenario cacheability adjustment
        let cacheability = self.scenario_cacheability(req.scenario);

        // Step 5: Combined difficulty with cold-start bias
        // On cold start, use AutoThink difficulty +1 for conservatism
        // but still route by difficulty — don't blindly pick DeepPath.
        let d = if req.is_cold_start {
            (req.estimated_difficulty + 1.0).clamp(1.0, 10.0)
        } else {
            ((d_knn + req.estimated_difficulty) / 2.0).clamp(1.0, 10.0)
        };

        match d as i32 {
            d if d < 3 => PredictedAction::FastGenerate { max_tokens: 200 },
            d if d < 5 && cacheability > 0.6 => {
                PredictedAction::FastGenerateWithSearch { max_tokens: 500 }
            }
            d if d < 6 => PredictedAction::MultiDirection {
                num_directions: 2,
                max_tokens_per_dir: 200,
            },
            d if d < 8 => PredictedAction::MultiDirection {
                num_directions: 3,
                max_tokens_per_dir: 250,
            },
            _ => PredictedAction::DeepPath {
                num_directions: 4,
                max_tokens_per_dir: 300,
            },
        }
    }

    // ── Statistics ──────────────────────────────────────

    /// Current FSRS statistics.
    pub fn stats(&self) -> super::state::FsrsStats {
        super::state::FsrsStats {
            total_decisions: self.total_decisions.load(Ordering::Relaxed),
            cache_hits: self.cache_hits.load(Ordering::Relaxed),
            hit_rate: if self.total_decisions.load(Ordering::Relaxed) > 0 {
                self.cache_hits.load(Ordering::Relaxed) as f64
                    / self.total_decisions.load(Ordering::Relaxed) as f64
            } else {
                0.0
            },
            node_count: self.node_states.read().len() as u64,
        }
    }
}

// ── Tests ───────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn oracle() -> FsrsOracle {
        let w = [
            0.4, 0.6, 2.4, 5.8, 4.93, 0.94, 0.86, 0.01, 1.49, 0.14, 0.94, 2.18, 0.05, 0.34, 1.26,
            0.29, 2.61, 0.17, 0.0,
        ];
        FsrsOracle::new(w)
    }

    fn emb(v: Vec<f32>) -> Vec<f32> {
        v
    }

    #[test]
    fn c0_hit_returns_cached() {
        let o = oracle();
        let action = o.predict(PredictRequest {
            query_emb: &emb(vec![1.0]),
            c0_hit: true,
            c1_hit: false,
            c1_near_miss: false,
            scenario: "general_qa",
            is_cold_start: false,
            estimated_difficulty: 5.0,
        });
        assert!(matches!(action, PredictedAction::ReturnCached { .. }));
    }

    #[test]
    fn c1_hit_returns_cached() {
        let o = oracle();
        let action = o.predict(PredictRequest {
            query_emb: &emb(vec![1.0]),
            c0_hit: false,
            c1_hit: true,
            c1_near_miss: false,
            scenario: "general_qa",
            is_cold_start: false,
            estimated_difficulty: 5.0,
        });
        assert!(matches!(action, PredictedAction::ReturnCached { .. }));
    }

    #[test]
    fn c1_near_miss_generates_with_hint() {
        let o = oracle();
        let action = o.predict(PredictRequest {
            query_emb: &emb(vec![1.0]),
            c0_hit: false,
            c1_hit: false,
            c1_near_miss: true,
            scenario: "general_qa",
            is_cold_start: false,
            estimated_difficulty: 5.0,
        });
        assert!(matches!(
            action,
            PredictedAction::FastGenerateWithHint { .. }
        ));
    }

    #[test]
    fn cold_start_goes_deep() {
        let o = oracle();
        // cold_start with HIGH difficulty → DeepPath
        let action = o.predict(PredictRequest {
            query_emb: &emb(vec![1.0]),
            c0_hit: false,
            c1_hit: false,
            c1_near_miss: false,
            scenario: "math",
            is_cold_start: true,
            estimated_difficulty: 9.0,
        });
        assert!(
            matches!(action, PredictedAction::DeepPath { .. }),
            "high-difficulty cold start should go deep, got {:?}",
            action
        );
    }

    // Cold start with low difficulty → FastGenerate (not DeepPath)
    #[test]
    fn cold_start_with_low_difficulty_goes_fast() {
        let o = oracle();
        let action = o.predict(PredictRequest {
            query_emb: &emb(vec![1.0]),
            c0_hit: false,
            c1_hit: false,
            c1_near_miss: false,
            scenario: "general_qa",
            is_cold_start: true,
            estimated_difficulty: 1.5,
        });
        assert!(
            matches!(action, PredictedAction::FastGenerate { .. }),
            "low-difficulty cold start should be fast, got {:?}",
            action
        );
    }

    #[test]
    fn knn_empty_returns_conservative() {
        let o = oracle();
        let d = o.estimate_difficulty_knn(&emb(vec![1.0, 0.0]), 5);
        assert_eq!(d, 8.0, "cold start should return 8.0 → DeepPath");
    }

    #[test]
    fn knn_learns_and_predicts() {
        let o = oracle();
        // Seed KNN with some data
        o.record_knn_entry(emb(vec![1.0, 0.0, 0.0]), 2.0);
        o.record_knn_entry(emb(vec![0.9, 0.1, 0.0]), 2.5);
        o.record_knn_entry(emb(vec![0.8, 0.2, 0.0]), 3.0);

        // Query near the cluster → should predict low difficulty
        let d = o.estimate_difficulty_knn(&emb(vec![0.95, 0.05, 0.0]), 3);
        assert!(d < 5.0, "near easy cluster should predict easy: got {d}");
    }

    #[test]
    fn direction_prior_updates() {
        let o = oracle();
        assert_eq!(o.direction_weight("direct_answer"), 0.5);

        o.update_direction_prior("direct_answer", true);
        assert!(o.direction_weight("direct_answer") > 0.5);

        o.update_direction_prior("direct_answer", false);
        let after = o.direction_weight("direct_answer");
        assert!(after < 1.0, "should decrease after failure, got {after}");
    }

    #[test]
    fn scenario_cacheability_defaults() {
        let o = oracle();
        assert!(o.scenario_cacheability("code_gen") < 0.1);
        assert!(o.scenario_cacheability("news_analysis") > 0.4);
        assert_eq!(o.scenario_cacheability("nonexistent"), 0.15);
    }

    #[test]
    fn predicted_action_has_estimated_ms() {
        let actions = vec![
            PredictedAction::ReturnCached { confidence: 0.9 },
            PredictedAction::FastGenerate { max_tokens: 200 },
            PredictedAction::DeepPath {
                num_directions: 4,
                max_tokens_per_dir: 300,
            },
        ];
        for action in actions {
            let ms = action.estimated_ms();
            assert!(ms > 0.0, "estimated_ms should be positive for {action:?}");
        }
    }
}
