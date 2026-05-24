//! Stage-0 decision router — reusable zero-inference pipeline.
//!
//! Owns references to all cache, classification, and FSRS components,
//! runs the Stage-0 pipeline (C0 → C0.5 → AutoThink → FsrsOracle) and
//! returns a structured decision for downstream consumers (FlowEngine,
//! TaskEngine, API handlers, frontend).

use crate::cache::intent_normalizer::IntentNormalizer;
use crate::cache::ngram::NgramCache;
use crate::fsrs::oracle::{FsrsOracle, PredictedAction};
use crate::models::auto_think::AutoThink;
use crate::models::registry::ModelRegistry;
use crate::utils::now_secs;
use serde::Serialize;
use std::sync::Arc;

// ── Cache Hit Level ──────────────────────────────────────────

/// Which cache layer produced a hit (or none).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheHitLevel {
    /// C0 — exact DJB2 hash match.
    C0,
    /// C0.5 — intent normalization (semantically equivalent query).
    C05,
    /// C1 — semantic cosine > 0.92 match.
    C1,
    /// No cache layer hit — fall through to generation.
    Miss,
}

// ── Stage Decision ───────────────────────────────────────────

/// Structured result of the Stage-0 zero-inference pipeline.
/// Consumed by FlowEngine, TaskEngine, and the frontend dashboard.
#[derive(Debug, Clone, Serialize)]
pub struct StageDecision {
    /// The FSRS Oracle recommended action.
    pub action: PredictedAction,
    /// AutoThink-classified scenario label.
    pub scenario: String,
    /// Which cache layer provided a hit (if any).
    pub cache_hit: CacheHitLevel,
    /// KNN-estimated difficulty (1.0..10.0).
    pub estimated_difficulty: f32,
    /// True if no KNN history exists yet.
    pub is_cold_start: bool,
    /// Cached response text (if any).
    pub cached_response: Option<String>,
}

// ── Stage Router ─────────────────────────────────────────────

/// Reusable Stage-0 decision engine.
///
/// Holds shared references to all zero-inference components.
/// Designed to be used by FlowEngine now, and by TaskEngine later.
#[derive(Debug, Clone)]
pub struct StageRouter {
    pub ngram_cache: Arc<NgramCache>,
    pub intent_normalizer: Arc<parking_lot::RwLock<IntentNormalizer>>,
    pub auto_think: Arc<parking_lot::RwLock<AutoThink>>,
    pub fsrs_oracle: Arc<FsrsOracle>,
    pub model_registry: Arc<ModelRegistry>,
}

impl StageRouter {
    /// Create a new StageRouter from shared components.
    pub fn new(
        ngram_cache: Arc<NgramCache>,
        intent_normalizer: Arc<parking_lot::RwLock<IntentNormalizer>>,
        auto_think: Arc<parking_lot::RwLock<AutoThink>>,
        fsrs_oracle: Arc<FsrsOracle>,
        model_registry: Arc<ModelRegistry>,
    ) -> Self {
        Self {
            ngram_cache,
            intent_normalizer,
            auto_think,
            fsrs_oracle,
            model_registry,
        }
    }

    /// Run the full Stage-0 zero-inference pipeline.
    ///
    /// Steps:
    ///   1. C0 — exact hash match (ngram cache)
    ///   2. C0.5 — intent normalization lookup (needs embed model)
    ///   3. AutoThink — heuristic scenario classification + difficulty
    ///   4. FsrsOracle — zero-inference routing decision
    ///
    /// Returns a `StageDecision` with the recommended action and metadata.
    /// Callers should check `cached_response` before starting Stage-2.
    pub async fn decide(&self, query: &str) -> StageDecision {
        // ── Step 1: C0 — exact hash match ──
        if let Some(cached) = self.ngram_cache.get(query) {
            return StageDecision {
                action: PredictedAction::ReturnCached { confidence: 0.98 },
                scenario: "cached".into(),
                cache_hit: CacheHitLevel::C0,
                estimated_difficulty: 0.0,
                is_cold_start: false,
                cached_response: Some(cached),
            };
        }

        // ── Step 2: C0.5 — intent normalization ──
        let models = self.model_registry.list();
        let embed_model = models.iter().find(|m| m.model_type == "embed");
        let query_emb: Option<Vec<f32>> = if let Some(em) = embed_model {
            self.model_registry.embed(&em.id, query).await.ok()
        } else {
            None
        };

        if let Some(ref emb) = query_emb {
            let now = now_secs();
            let mut norm = self.intent_normalizer.write();
            if let Some(detail) = norm.lookup_detail(emb, now) {
                if detail.is_c1 {
                    // C1 semantic cache hit: cos > 0.92, R > 0.9
                    return StageDecision {
                        action: PredictedAction::ReturnCached { confidence: 0.92 },
                        scenario: "cached".into(),
                        cache_hit: CacheHitLevel::C1,
                        estimated_difficulty: 0.0,
                        is_cold_start: false,
                        cached_response: Some(detail.response),
                    };
                }
                // C0.5 or C1 near-miss from IntentNormalizer
                // C0.5 hit: return cached (lower confidence than C1)
                // C1 near-miss: still return cached but the Oracle will see it as a hint
                return StageDecision {
                    action: if detail.is_c1_near_miss {
                        PredictedAction::FastGenerateWithHint {
                            max_tokens: 300,
                            hint: Some(detail.response.clone()),
                        }
                    } else {
                        PredictedAction::ReturnCached { confidence: 0.95 }
                    },
                    scenario: "normalized".into(),
                    cache_hit: if detail.is_c1_near_miss {
                        CacheHitLevel::Miss
                    } else {
                        CacheHitLevel::C05
                    },
                    estimated_difficulty: 0.0,
                    is_cold_start: false,
                    cached_response: if detail.is_c1_near_miss {
                        None
                    } else {
                        Some(detail.response)
                    },
                };
            }
        }

        // ── Step 3: AutoThink classification ──
        let classify = self.auto_think.write().classify(query);
        let scenario = format!("{:?}", classify.scenario).to_lowercase();
        let at_difficulty = classify.estimated_difficulty;
        let _confidence = classify.confidence;

        // ── Step 4: FsrsOracle predict ──
        let is_cold = self.fsrs_oracle.knn_size() == 0;
        let emb_for_oracle = query_emb.as_deref().unwrap_or(&[]);
        let knn_d = if emb_for_oracle.is_empty() {
            5.0
        } else {
            self.fsrs_oracle.estimate_difficulty_knn(emb_for_oracle, 5)
        };
        let final_d = if is_cold {
            at_difficulty
        } else {
            (at_difficulty + knn_d) / 2.0
        };
        let clamped_d = final_d.clamp(1.0, 10.0);

        // c0/c1/c1_near_miss are all false here because we already handled
        // cache hits above (C0, C0.5, C1, C1 near-miss). The Oracle's predict()
        // is only called when no cache layer produced a direct hit.
        let action = self
            .fsrs_oracle
            .predict(crate::fsrs::oracle::PredictRequest {
                query_emb: emb_for_oracle,
                c0_hit: false,       // already checked in Step 1
                c1_hit: false,       // already checked in Step 2
                c1_near_miss: false, // already handled in Step 2
                scenario: &scenario,
                is_cold_start: is_cold,
                estimated_difficulty: clamped_d,
            });

        StageDecision {
            action,
            scenario,
            cache_hit: CacheHitLevel::Miss,
            estimated_difficulty: clamped_d,
            is_cold_start: is_cold,
            cached_response: None,
        }
    }
}
