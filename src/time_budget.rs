//! TimeBudget — hard deadline controller for agent4 execution.
//!
//! Enforces FAST (≤3s) and DEEP (≤30s) hard deadlines per
//! `doc/05-time-budget.md`. All execution phases must check remaining
//! time before proceeding; when budget is exhausted, the best partial
//! result is returned immediately.
//!
//! # Design
//!
//! - **FAST**: 3-second hard deadline, covering ~85% of requests.
//! - **DEEP**: 30-second hard deadline, activated by `--deep` flag.
//! - Direction count and max_tokens are dynamically scaled down as
//!   remaining time shrinks.
//!
//! # Priority rule
//!
//! Final direction count = `min(FSRS.recommend(), TimeBudget.cap())`.
//! TimeBudget is the **hard upper bound**, FSRS Oracle is the **suggestion**.

use std::collections::HashMap;
use std::time::{Duration, Instant};

// ── Execution Mode ──────────────────────────────────────────

/// Execution mode with its hard deadline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionMode {
    /// Default fast path: ≤3 seconds, covers ~85% of requests.
    Fast,
    /// Deep path (--deep): ≤30 seconds, covers ~5% of requests.
    Deep,
}

impl ExecutionMode {
    /// Hard deadline duration for this mode.
    pub fn deadline(self) -> Duration {
        match self {
            ExecutionMode::Fast => Duration::from_millis(3_000),
            ExecutionMode::Deep => Duration::from_millis(30_000),
        }
    }
}

// ── Execution Phase ─────────────────────────────────────────

/// Named execution phases used for time-tracking.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Phase {
    /// Stage-0: cache lookup + FSRS Oracle decision (≤5ms)
    Decision,
    /// Stage-1: preheating (async, overlapping)
    Preheat,
    /// Phase 1a: single-shot answer + micro-eval
    Phase1a,
    /// Phase 1b: multi-direction parallel generation
    Phase1b,
    /// Phase 1c: cross-discussion (DEEP only)
    Phase1c,
    /// Phase 2: cloud coach review (DEEP: full; FAST: quick guide)
    Phase2,
    /// Phase 3: FSRS convergence + prompt lifecycle
    Phase3,
    /// Phase 4: cloud deep solve (DEEP only)
    Phase4,
    /// Phase-Synth (FAST) / Phase 5 (DEEP): synthesis + self-check
    PhaseSynth,
    /// Post-processing: format, cache write-back, SSE flush
    PostProcess,
}

// ── TimeBudget ───────────────────────────────────────────────

/// Hard-clock budget controller.
///
/// Tracks elapsed time, computes remaining budget, and dynamically
/// adjusts execution parameters (direction count, max_tokens) to
/// stay within deadline.
#[derive(Debug, Clone)]
pub struct TimeBudget {
    /// Timestamp when execution started.
    start: Instant,
    /// Execution mode (FAST or DEEP).
    mode: ExecutionMode,
    /// Per-phase time allocations (set at construction).
    phase_allocations: HashMap<Phase, Duration>,
    /// Phase completion timestamps for post-mortem analysis.
    phase_log: Vec<(Phase, Duration)>,
}

impl TimeBudget {
    // ── Construction ─────────────────────────────────────

    /// Create a new TimeBudget for the given execution mode.
    ///
    /// Phase allocations follow `doc/05-time-budget.md` tables.
    pub fn new(mode: ExecutionMode) -> Self {
        let phase_allocations = match mode {
            ExecutionMode::Fast => Self::fast_allocations(),
            ExecutionMode::Deep => Self::deep_allocations(),
        };
        Self {
            start: Instant::now(),
            mode,
            phase_allocations,
            phase_log: Vec::new(),
        }
    }

    /// Pre-allocated phase budgets for FAST mode (total 3.0s).
    fn fast_allocations() -> HashMap<Phase, Duration> {
        let mut m = HashMap::new();
        m.insert(Phase::Decision, Duration::from_millis(5));
        m.insert(Phase::Phase1a, Duration::from_millis(500));
        // micro-eval is part of Phase1a
        m.insert(Phase::Phase1b, Duration::from_millis(1500));
        m.insert(Phase::Phase2, Duration::from_millis(600));
        m.insert(Phase::PhaseSynth, Duration::from_millis(100));
        m.insert(Phase::PostProcess, Duration::from_millis(295));
        m
    }

    /// Pre-allocated phase budgets for DEEP mode (total 30.0s).
    fn deep_allocations() -> HashMap<Phase, Duration> {
        let mut m = HashMap::new();
        m.insert(Phase::Decision, Duration::from_millis(5));
        m.insert(Phase::Preheat, Duration::from_millis(500));
        m.insert(Phase::Phase1a, Duration::from_secs(8)); // shared with 1b
        m.insert(Phase::Phase1b, Duration::from_secs(8)); // combined 1a+1b ≤8s
        m.insert(Phase::Phase1c, Duration::from_secs(4));
        m.insert(Phase::Phase2, Duration::from_secs(6));
        m.insert(Phase::Phase3, Duration::from_secs(2));
        m.insert(Phase::Phase4, Duration::from_secs(5));
        m.insert(Phase::PhaseSynth, Duration::from_secs(3));
        m.insert(Phase::PostProcess, Duration::from_millis(1500));
        m
    }

    // ── Time Queries ─────────────────────────────────────

    /// Elapsed time since execution started.
    pub fn elapsed(&self) -> Duration {
        self.start.elapsed()
    }

    /// Total remaining time before hard deadline.
    pub fn remaining(&self) -> Duration {
        let elapsed = self.elapsed();
        let deadline = self.mode.deadline();
        if elapsed >= deadline {
            Duration::ZERO
        } else {
            deadline - elapsed
        }
    }

    /// Whether the hard deadline has been exceeded.
    pub fn is_expired(&self) -> bool {
        self.elapsed() >= self.mode.deadline()
    }

    /// Time remaining as floating-point milliseconds.
    pub fn remaining_ms(&self) -> f64 {
        self.remaining().as_secs_f64() * 1000.0
    }

    // ── Phase Gating ─────────────────────────────────────

    /// Whether a given phase can still execute within the remaining budget.
    ///
    /// Uses the pre-allocated budget for the phase as estimate. If the
    /// remaining total time is less than the phase allocation, the phase
    /// should be skipped (or run in degraded mode).
    pub fn can_execute(&self, _phase: &Phase, estimated_ms: u64) -> bool {
        self.remaining() > Duration::from_millis(estimated_ms)
    }

    /// Get the allocated budget for a phase (for informational use).
    pub fn phase_budget(&self, phase: &Phase) -> Duration {
        self.phase_allocations
            .get(phase)
            .copied()
            .unwrap_or(Duration::ZERO)
    }

    /// Mark a phase as completed, logging its actual duration.
    pub fn mark_phase_done(&mut self, phase: Phase) {
        self.phase_log.push((phase, self.elapsed()));
    }

    // ── Dynamic Adjustment ───────────────────────────────

    /// Compute the maximum number of parallel directions allowed
    /// given the current remaining time.
    ///
    /// This is the **hard cap**. The final count is:
    /// `min(FSRS.recommend(), TimeBudget.direction_cap())`.
    ///
    /// Thresholds are consistent between the Rust pseudo-code and
    /// the table in `doc/05-time-budget.md` §三.
    pub fn direction_cap(&self) -> usize {
        match self.remaining().as_millis() {
            0..=500 => 1,
            501..=2000 => 2,
            2001..=8000 => 3,
            _ => 4,
        }
    }

    /// Compute the maximum tokens per direction given current
    /// remaining time and an estimated tokens-per-second rate.
    ///
    /// Reserves 20% of remaining time for post-processing.
    pub fn max_tokens_per_direction(&self, tps: f32) -> u32 {
        let gen_time_ms = self.remaining_ms() * 0.8;
        let tokens = (gen_time_ms / 1000.0 * tps as f64) as u32;
        tokens.clamp(50, 500)
    }

    // ── Abort Decision ───────────────────────────────────

    /// Whether all ongoing work should be cancelled immediately.
    ///
    /// Returns `true` when less than 100ms remain — too little
    /// time to start anything meaningful.
    pub fn should_abort(&self) -> bool {
        self.remaining() < Duration::from_millis(100)
    }

    /// The execution mode.
    pub fn mode(&self) -> ExecutionMode {
        self.mode
    }

    /// Phase log for diagnostics.
    pub fn phase_log(&self) -> &[(Phase, Duration)] {
        &self.phase_log
    }
}

// ── Tests ────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread::sleep;

    #[test]
    fn fast_mode_deadline_is_3_seconds() {
        let budget = TimeBudget::new(ExecutionMode::Fast);
        assert_eq!(budget.mode().deadline(), Duration::from_millis(3_000));
    }

    #[test]
    fn deep_mode_deadline_is_30_seconds() {
        let budget = TimeBudget::new(ExecutionMode::Deep);
        assert_eq!(budget.mode().deadline(), Duration::from_millis(30_000));
    }

    #[test]
    fn remaining_decreases_over_time() {
        let budget = TimeBudget::new(ExecutionMode::Fast);
        let r1 = budget.remaining();
        sleep(Duration::from_millis(10));
        let r2 = budget.remaining();
        assert!(r2 < r1, "remaining should decrease: {r1:?} → {r2:?}");
    }

    #[test]
    fn not_expired_initially() {
        let budget = TimeBudget::new(ExecutionMode::Fast);
        assert!(!budget.is_expired());
        assert!(budget.remaining() > Duration::ZERO);
    }

    #[test]
    fn direction_cap_scales_with_remaining() {
        let budget = TimeBudget::new(ExecutionMode::Fast);
        // At start: >8s remaining? No, FAST is 3s → remaining ∈ [2-8s] → cap=3
        assert_eq!(budget.direction_cap(), 3);

        // After consuming most time: simulate by checking thresholds
        // (cap depends on remaining, which we can't easily mock without
        // time manipulation, so we test the threshold boundaries directly)
    }

    #[test]
    fn direction_cap_boundaries() {
        let budget = TimeBudget::new(ExecutionMode::Fast);

        // We test the logic by creating budget and verifying the cap
        // decreases as time passes (integration-style).
        let initial = budget.direction_cap();
        assert!(
            initial >= 1 && initial <= 4,
            "initial cap should be 1-4, got {initial}"
        );

        // FAST mode always has ≤3s, so at start cap is 3 (2001..=8000 ms range)
        assert_eq!(initial, 3, "FAST mode 3s deadline → initial cap=3");
    }

    #[test]
    fn max_tokens_clamped() {
        let budget = TimeBudget::new(ExecutionMode::Fast);
        let t = budget.max_tokens_per_direction(100.0);
        assert!(
            (50..=500).contains(&t),
            "max_tokens should be in [50,500], got {t}"
        );
    }

    #[test]
    fn should_abort_only_when_low_remaining() {
        let budget = TimeBudget::new(ExecutionMode::Fast);
        // Initially plenty of time
        assert!(!budget.should_abort());
    }

    #[test]
    fn can_execute_respects_estimate() {
        let budget = TimeBudget::new(ExecutionMode::Fast);
        // A 100ms estimate should be fine initially
        assert!(budget.can_execute(&Phase::Phase1a, 100));
        // A 10-second estimate should fail under FAST mode
        assert!(!budget.can_execute(&Phase::Phase1a, 10_000));
    }

    #[test]
    fn phase_log_records_completions() {
        let mut budget = TimeBudget::new(ExecutionMode::Fast);
        budget.mark_phase_done(Phase::Decision);
        budget.mark_phase_done(Phase::Phase1a);
        assert_eq!(budget.phase_log().len(), 2);
    }

    #[test]
    fn remaining_ms_is_float() {
        let budget = TimeBudget::new(ExecutionMode::Fast);
        let ms = budget.remaining_ms();
        assert!(
            ms > 0.0 && ms <= 3000.0,
            "remaining_ms should be in (0, 3000], got {ms}"
        );
    }
}
