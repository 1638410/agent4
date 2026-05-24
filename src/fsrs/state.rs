use crate::utils::now_secs;
use serde::{Deserialize, Serialize};

// FSRS v4 parameter indices (19-element weight vector)
// See FsrsConfig.w in src/config.rs for default values
const W_RATING_4_STABILITY: usize = 0;
const W_RATING_3_STABILITY: usize = 1;
const W_RATING_2_STABILITY: usize = 2;
const W_FAIL_STABILITY_DIFF: usize = 3;
const W_FAIL_STABILITY_EXP: usize = 4;
const W_FAIL_STABILITY_BASE: usize = 5;
const W_RATING_4_DIFF_A: usize = 6;
const W_RATING_4_DIFF_B: usize = 7;
const W_RATING_3_DIFF_A: usize = 8;
const W_RATING_3_DIFF_B: usize = 9;
const W_RATING_2_DIFF_A: usize = 10;
const W_RATING_2_DIFF_B: usize = 11;
const W_RATING_1_DIFF_A: usize = 12;
const W_RATING_1_DIFF_B: usize = 13;

/// Per-node FSRS state
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsrsState {
    pub difficulty: f32,     // D: 1.0..10.0
    pub stability: f32,      // S: 0.1..365.0 days
    pub retrievability: f32, // R: 0.0..1.0
    pub review_count: u32,
    pub last_review: f64, // unix timestamp
    pub avg_rating: f32,
    pub total_rating: f32,
}

impl Default for FsrsState {
    fn default() -> Self {
        Self {
            difficulty: 5.0,
            stability: 1.0,
            retrievability: 1.0,
            review_count: 0,
            last_review: now_secs(),
            avg_rating: 3.0,
            total_rating: 0.0,
        }
    }
}

impl FsrsState {
    /// Compute retrievability R at current time.
    ///
    /// Uses the simplified exponential decay formula `R = 0.9^(elapsed/S)`
    /// instead of the standard FSRS formula `R = (1 + t/(9S))^(-1)`.
    /// The two formulas are numerically close (<5% deviation) in the target
    /// operating range (t ≪ S or t ≈ S). See doc/01-fsrs-oracle.md and
    /// ERRATA E009 for rationale.
    ///
    /// Note: `_w` (19 FSRS weight parameters) is currently unused.
    /// The standard FSRS retrievability does not depend on `w`, but the
    /// parameter is kept in the signature for future compatibility with
    /// the full FSRS v4 formula.
    pub fn compute_r(&self, _w: &[f32; 19]) -> f32 {
        let elapsed = (now_secs() - self.last_review).max(0.0);
        let elapsed_days = elapsed / 86400.0;
        let s_days = self.stability.max(0.1);
        // R = 0.9 ^ (elapsed_seconds / (stability * 86400))
        let r = 0.9f32.powf((elapsed_days / s_days as f64) as f32);
        r.clamp(0.0, 1.0)
    }

    /// Update state after a rating (1-4)
    /// 4 = perfect, 3 = good, 2 = hard, 1 = again
    pub fn update(&mut self, rating: u32, w: &[f32; 19]) {
        let rating = rating.clamp(1, 4);
        let _elapsed = (now_secs() - self.last_review).max(0.0) / 86400.0;

        // Calculate new stability using FSRS v4 formula
        let new_s = match rating {
            4 => {
                self.stability
                    * (1.0 + w[W_RATING_4_STABILITY] * (1.0 - self.difficulty / 10.0)).max(1.0)
            }
            3 => {
                self.stability
                    * (1.0 + w[W_RATING_3_STABILITY] * (1.0 - self.difficulty / 10.0)).max(1.0)
            }
            2 => {
                self.stability
                    * (1.0 + w[W_RATING_2_STABILITY] * (1.0 - self.difficulty / 10.0)).max(0.1)
            }
            1 => {
                let s_after_fail = w[W_FAIL_STABILITY_DIFF]
                    * self
                        .difficulty
                        .clamp(1.0, 10.0)
                        .powf(-w[W_FAIL_STABILITY_EXP])
                    * (self.stability + 1.0).powf(w[W_FAIL_STABILITY_BASE])
                    - 1.0;
                s_after_fail.clamp(0.1, 365.0)
            }
            _ => self.stability,
        };

        // Update difficulty
        let delta_d = match rating {
            4 => -w[W_RATING_4_DIFF_A] * self.difficulty.clamp(1.0, 10.0) + w[W_RATING_4_DIFF_B],
            3 => -w[W_RATING_3_DIFF_A] * self.difficulty.clamp(1.0, 10.0) + w[W_RATING_3_DIFF_B],
            2 => w[W_RATING_2_DIFF_A] * self.difficulty.clamp(1.0, 10.0) - w[W_RATING_2_DIFF_B],
            1 => w[W_RATING_1_DIFF_A] * self.difficulty.clamp(1.0, 10.0) - w[W_RATING_1_DIFF_B],
            _ => 0.0,
        };
        let new_d = (self.difficulty + delta_d).clamp(1.0, 10.0);

        self.stability = new_s.clamp(0.1, 365.0);
        self.difficulty = new_d;
        self.review_count += 1;
        self.last_review = now_secs();
        self.total_rating += rating as f32;
        self.avg_rating = self.total_rating / self.review_count as f32;
        self.retrievability = self.compute_r(w);
    }

    /// Get the self-growth multiplier based on FSRS state
    /// Higher retrievability + higher review_count = more mature node = more children
    pub fn growth_potential(&self) -> f32 {
        let maturity = (self.review_count as f32 / 100.0).min(1.0);
        let confidence = self.avg_rating / 4.0;
        let r = self.retrievability;
        // A node with high R, high confidence, and high maturity has high growth potential
        (r * 0.4 + confidence * 0.4 + maturity * 0.2).clamp(0.0, 1.0)
    }

    /// Decide how many child nodes to spawn
    pub fn spawn_count(&self, max_children: u32) -> u32 {
        let potential = self.growth_potential();
        let base = (potential * max_children as f32).round() as u32;
        base.max(1).min(max_children)
    }
}

/// FSRS Statistics snapshot.
#[derive(Debug, Clone, Serialize)]
pub struct FsrsStats {
    pub total_decisions: u64,
    pub cache_hits: u64,
    pub hit_rate: f64,
    pub node_count: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w() -> [f32; 19] {
        [
            0.4, 0.6, 2.4, 5.8, 4.93, 0.94, 0.86, 0.01, 1.49, 0.14, 0.94, 2.18, 0.05, 0.34, 1.26,
            0.29, 2.61, 0.17, 0.0,
        ]
    }

    #[test]
    fn positive_rating_increases_stability() {
        let mut s = FsrsState::default();
        let before = s.stability;
        s.update(4, &w());
        assert!(s.stability > before, "rating=4 should increase stability");
        assert_eq!(s.review_count, 1);
    }

    #[test]
    fn negative_rating_decreases_stability() {
        let mut s = FsrsState {
            stability: 5.0,
            ..FsrsState::default()
        };
        s.update(1, &w());
        assert!(s.stability < 5.0, "rating=1 should decrease stability");
    }

    #[test]
    fn difficulty_adapts_with_ratings() {
        let mut s = FsrsState::default();
        let d0 = s.difficulty;
        s.update(4, &w());
        assert!(s.difficulty < d0, "easy rating should lower difficulty");
        // difficulty should remain clamped in [1.0, 10.0]
        assert!(s.difficulty >= 1.0 && s.difficulty <= 10.0);
    }

    #[test]
    fn retrievability_decays_over_time() {
        let s = FsrsState {
            stability: 1.0,
            last_review: now_secs() - 86400.0,
            ..FsrsState::default()
        };
        let r = s.compute_r(&w());
        assert!(r <= 0.9, "after 1 day, R should be ≤ 0.9, got {r}");
    }

    #[test]
    fn retrievability_is_one_for_fresh_review() {
        let s = FsrsState::default();
        let r = s.compute_r(&w());
        assert!((r - 1.0).abs() < 0.01, "fresh review should have R≈1.0");
    }

    #[test]
    fn growth_potential_increases_with_maturity() {
        let s = FsrsState {
            review_count: 90,
            avg_rating: 4.0,
            retrievability: 1.0,
            ..FsrsState::default()
        };
        let p = s.growth_potential();
        assert!(p > 0.8, "mature node should have high growth: {p}");
    }

    #[test]
    fn spawn_count_respects_max() {
        let s = FsrsState {
            review_count: 100,
            avg_rating: 4.0,
            retrievability: 1.0,
            ..FsrsState::default()
        };
        let count = s.spawn_count(5);
        assert!(count >= 1 && count <= 5);
    }

    #[test]
    fn stability_clamped_to_bounds() {
        let mut s = FsrsState::default();
        s.update(4, &w());
        assert!(s.stability >= 0.1);
        assert!(s.stability <= 365.0);
    }
}
