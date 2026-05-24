//! AutoThink — heuristic rule engine for scenario classification.
//!
//! Replaces expensive LLM-based classification with a keyword-driven
//! rule engine that runs in <1ms with zero inference tokens.
//!
//! # Design (`doc/01-fsrs-oracle.md` Step 4)
//!
//! 1. Match query against keyword rules to determine scenario label.
//! 2. Estimate D_task (difficulty) from scenario fallback tables.
//! 3. When confidence is low, fall back to CPU LLM classification (async).
//!
//! # Rule Coverage
//!
//! Current rules cover ~85% of common scenarios. Unknown scenarios
//! default to `GeneralQA` with conservative difficulty estimate.
//! Rules are periodically updated from LLM classification results
//! (offline learning).
//!
//! # Known Gaps (see `doc/appendices/known-defects.md` §二)
//!
//! - New domains / novel phrasings may misclassify (~10-15%).
//! - Mitigation: low-confidence fallback to CPU LLM; new scenarios
//!   auto-assigned to `GeneralQA` (most conservative path).

use std::collections::HashMap;

// ── Scenario Labels ─────────────────────────────────────────

/// Classification label for a user query.
///
/// Determines cacheability, difficulty prior, and default phase path.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Scenario {
    /// Code generation / review / debugging.
    CodeGen,
    /// Mathematical derivation / proof.
    MathDerivation,
    /// Factual knowledge questions.
    FactQA,
    /// Creative writing / brainstorming.
    CreativeWriting,
    /// News analysis / current events.
    NewsAnalysis,
    /// Real-time data / financial quotes.
    RealTimeData,
    /// Translation between languages.
    Translation,
    /// Summarization of given text.
    Summarization,
    /// General Q&A (catch-all, most conservative path).
    GeneralQA,
    /// Unknown / unclassified (treated as GeneralQA).
    Unknown,
}

impl Scenario {
    /// Default cacheability for this scenario (0.0 = never cache, 1.0 = highly cacheable).
    ///
    /// From `doc/04-cache-optimization.md` §三.
    pub fn cacheability(&self) -> f32 {
        match self {
            Scenario::CodeGen => 0.05,
            Scenario::MathDerivation => 0.05,
            Scenario::FactQA => 0.10,
            Scenario::CreativeWriting => 0.30,
            Scenario::NewsAnalysis => 0.50,
            Scenario::RealTimeData => 0.80,
            Scenario::Translation => 0.15,
            Scenario::Summarization => 0.20,
            Scenario::GeneralQA => 0.15,
            Scenario::Unknown => 0.20,
        }
    }

    /// Default difficulty estimate for this scenario (1..10).
    ///
    /// Used when KNN has no history for this query.
    pub fn default_difficulty(&self) -> f32 {
        match self {
            Scenario::CodeGen => 5.0,
            Scenario::MathDerivation => 7.0,
            Scenario::FactQA => 3.0,
            Scenario::CreativeWriting => 4.0,
            Scenario::NewsAnalysis => 6.0,
            Scenario::RealTimeData => 5.0,
            Scenario::Translation => 3.5,
            Scenario::Summarization => 3.0,
            Scenario::GeneralQA => 5.0,
            Scenario::Unknown => 5.0,
        }
    }
}

// ── Classification Result ───────────────────────────────────

/// Result of AutoThink rule classification.
#[derive(Debug, Clone)]
pub struct AutoThinkResult {
    /// Classified scenario label.
    pub scenario: Scenario,
    /// Estimated D_task (1..10) from rule fallback.
    pub estimated_difficulty: f32,
    /// Confidence in this classification (0.0..1.0).
    ///
    /// Low confidence (<0.6) triggers CPU LLM fallback.
    pub confidence: f32,
    /// Which rule matched (for debugging).
    pub matched_rule: Option<String>,
}

// ── AutoThink Engine ────────────────────────────────────────

/// Heuristic rule engine for zero-token scenario classification.
///
/// # Performance
///
/// - Latency: <1ms (string matching, no network calls).
/// - Token cost: 0 (no LLM inference).
/// - Coverage: ~85% of common queries.
#[derive(Debug)]
pub struct AutoThink {
    /// Keyword → scenario rules, ordered by priority.
    rules: Vec<Rule>,
    /// Scenario cacheability lookup.
    cacheability_table: HashMap<Scenario, f32>,
    /// Scenario default difficulty lookup.
    difficulty_table: HashMap<Scenario, f32>,
    /// Total classifications performed.
    total_classifications: u64,
    /// Number of low-confidence classifications.
    low_confidence_count: u64,
}

/// A single keyword-matching rule.
#[derive(Debug, Clone)]
struct Rule {
    /// Keywords that trigger this rule (lowercased).
    keywords: Vec<String>,
    /// The scenario this rule maps to.
    scenario: Scenario,
    /// Difficulty adjustment for this rule (-2.0..+2.0 from scenario default).
    difficulty_delta: f32,
    /// Rule priority (higher = checked first).
    priority: u32,
    /// Human-readable rule name.
    name: String,
}

impl AutoThink {
    /// Create a new AutoThink engine with default rules.
    pub fn new() -> Self {
        let mut rules = Self::default_rules();
        // Sort by priority descending so classify iterates in the right order.
        rules.sort_by_key(|r| std::cmp::Reverse(r.priority));
        let mut cacheability_table = HashMap::new();
        let mut difficulty_table = HashMap::new();

        // Populate lookup tables from Scenario enum (must cover all variants)
        for scenario in &[
            Scenario::CodeGen,
            Scenario::MathDerivation,
            Scenario::FactQA,
            Scenario::CreativeWriting,
            Scenario::NewsAnalysis,
            Scenario::RealTimeData,
            Scenario::Translation,
            Scenario::Summarization,
            Scenario::GeneralQA,
            Scenario::Unknown,
        ] {
            cacheability_table.insert(scenario.clone(), scenario.cacheability());
            difficulty_table.insert(scenario.clone(), scenario.default_difficulty());
        }

        Self {
            rules,
            cacheability_table,
            difficulty_table,
            total_classifications: 0,
            low_confidence_count: 0,
        }
    }

    /// Classify a user query using heuristic rules.
    ///
    /// Returns `AutoThinkResult` with scenario label, difficulty estimate,
    /// and confidence. If no rule matches with sufficient confidence,
    /// returns `GeneralQA` with `confidence=0.3`.
    pub fn classify(&mut self, query: &str) -> AutoThinkResult {
        self.total_classifications += 1;
        let lower = query.to_lowercase();

        // Try each rule in priority order
        for rule in &self.rules {
            let match_count = rule
                .keywords
                .iter()
                .filter(|kw| lower.contains(kw.as_str()))
                .count();

            if match_count > 0 {
                // Confidence scales with match count (1 keyword = 0.5, 2+ = 0.85)
                let confidence = if match_count >= 2 {
                    0.85
                } else {
                    0.5 + 0.1 * match_count.min(3) as f32
                };
                let base_d = self
                    .difficulty_table
                    .get(&rule.scenario)
                    .copied()
                    .unwrap_or(5.0);
                let d = (base_d + rule.difficulty_delta).clamp(1.0, 10.0);

                return AutoThinkResult {
                    scenario: rule.scenario.clone(),
                    estimated_difficulty: d,
                    confidence,
                    matched_rule: Some(rule.name.clone()),
                };
            }
        }

        // No rule matched → low-confidence fallback
        self.low_confidence_count += 1;
        AutoThinkResult {
            scenario: Scenario::GeneralQA,
            estimated_difficulty: 5.0,
            confidence: 0.3, // triggers CPU LLM fallback in caller
            matched_rule: None,
        }
    }

    /// Get cacheability for a scenario.
    pub fn cacheability(&self, scenario: &Scenario) -> f32 {
        self.cacheability_table
            .get(scenario)
            .copied()
            .unwrap_or(0.15)
    }

    /// Get default difficulty for a scenario.
    pub fn default_difficulty(&self, scenario: &Scenario) -> f32 {
        self.difficulty_table.get(scenario).copied().unwrap_or(5.0)
    }

    /// Statistics for monitoring.
    pub fn stats(&self) -> AutoThinkStats {
        AutoThinkStats {
            total_classifications: self.total_classifications,
            low_confidence_count: self.low_confidence_count,
            low_confidence_rate: if self.total_classifications > 0 {
                self.low_confidence_count as f64 / self.total_classifications as f64
            } else {
                0.0
            },
            rule_count: self.rules.len(),
        }
    }

    /// Build the default rule set.
    ///
    /// Rules are ordered by priority. More specific rules should have
    /// higher priority and appear earlier.
    fn default_rules() -> Vec<Rule> {
        vec![
            // ── Code Generation (priority 100) ──
            Rule {
                keywords: words(&[
                    "code",
                    "function",
                    "implement",
                    "program",
                    "script",
                    "debug",
                    "bug",
                    "error",
                    "compile",
                    "refactor",
                    "class",
                    "struct",
                    "trait",
                    "impl",
                    "async",
                    "await",
                    "api",
                    "endpoint",
                    "rust",
                    "python",
                    "javascript",
                    "golang",
                    "java",
                    "c++",
                ]),
                scenario: Scenario::CodeGen,
                difficulty_delta: 0.0,
                priority: 100,
                name: "code_gen".into(),
            },
            // ── Math (priority 90) ──
            Rule {
                keywords: words(&[
                    "math",
                    "calculate",
                    "equation",
                    "proof",
                    "theorem",
                    "derivative",
                    "integral",
                    "algebra",
                    "geometry",
                    "statistics",
                    "probability",
                    "optimization",
                ]),
                scenario: Scenario::MathDerivation,
                difficulty_delta: 2.0, // math is harder than default
                priority: 90,
                name: "math".into(),
            },
            // ── News / Current Events (priority 80) ──
            Rule {
                keywords: words(&[
                    "news",
                    "today",
                    "latest",
                    "recent",
                    "current event",
                    "breaking",
                    "update on",
                    "happening",
                ]),
                scenario: Scenario::NewsAnalysis,
                difficulty_delta: 0.0,
                priority: 80,
                name: "news".into(),
            },
            // ── Real-time Data (priority 85) ──
            Rule {
                keywords: words(&[
                    "stock",
                    "price",
                    "market",
                    "crypto",
                    "bitcoin",
                    "exchange rate",
                    "weather",
                    "temperature",
                ]),
                scenario: Scenario::RealTimeData,
                difficulty_delta: 0.0,
                priority: 85,
                name: "realtime".into(),
            },
            // ── Translation (priority 70) ──
            Rule {
                keywords: words(&[
                    "translate",
                    "translation",
                    "in english",
                    "in chinese",
                    "in french",
                    "in german",
                    "in japanese",
                    "in spanish",
                ]),
                scenario: Scenario::Translation,
                difficulty_delta: -1.0, // easier than default
                priority: 70,
                name: "translation".into(),
            },
            // ── Summarization (priority 70) ──
            Rule {
                keywords: words(&[
                    "summarize",
                    "summary",
                    "tldr",
                    "in short",
                    "key points",
                    "bullet points",
                    "overview",
                ]),
                scenario: Scenario::Summarization,
                difficulty_delta: -1.0,
                priority: 70,
                name: "summarization".into(),
            },
            // ── Creative Writing (priority 65) ──
            Rule {
                keywords: words(&[
                    "story",
                    "poem",
                    "creative",
                    "write a",
                    "imagine",
                    "fiction",
                    "character",
                    "plot",
                    "narrative",
                ]),
                scenario: Scenario::CreativeWriting,
                difficulty_delta: -0.5,
                priority: 65,
                name: "creative".into(),
            },
            // ── Fact QA catch-all (priority 50) ──
            Rule {
                keywords: words(&[
                    "what is",
                    "who is",
                    "when did",
                    "where is",
                    "why does",
                    "how does",
                    "define",
                    "definition",
                    "explain",
                    "meaning of",
                ]),
                scenario: Scenario::FactQA,
                difficulty_delta: -1.0,
                priority: 50,
                name: "fact_qa".into(),
            },
        ]
    }
}

impl Default for AutoThink {
    fn default() -> Self {
        Self::new()
    }
}

// ── Stats ───────────────────────────────────────────────────

/// Statistics for the AutoThink engine.
#[derive(Debug, Clone)]
pub struct AutoThinkStats {
    pub total_classifications: u64,
    pub low_confidence_count: u64,
    pub low_confidence_rate: f64,
    pub rule_count: usize,
}

// ── Helper ──────────────────────────────────────────────────

/// Split a space-separated string into a Vec<String>.
fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_lowercase()).collect()
}

// ── Tests ───────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_query_classifies_as_codegen() {
        let mut at = AutoThink::new();
        let result = at.classify("Write a Rust function to sort a list");
        assert_eq!(result.scenario, Scenario::CodeGen);
        assert!(result.confidence > 0.5);
    }

    #[test]
    fn math_query_classifies_as_math() {
        let mut at = AutoThink::new();
        let result = at.classify("Prove the Pythagorean theorem using calculus");
        assert_eq!(result.scenario, Scenario::MathDerivation);
        assert!(result.estimated_difficulty > 5.0); // math is harder
    }

    #[test]
    fn translation_query_classifies_correctly() {
        let mut at = AutoThink::new();
        let result = at.classify("translate hello to French");
        assert_eq!(result.scenario, Scenario::Translation);
    }

    #[test]
    fn unknown_query_falls_back_to_general_qa() {
        let mut at = AutoThink::new();
        let result = at.classify("xyzzy flurbo glorp");
        assert_eq!(result.scenario, Scenario::GeneralQA);
        assert!(result.confidence < 0.5); // low confidence
    }

    #[test]
    fn cacheability_table_is_populated() {
        let at = AutoThink::new();
        assert!(at.cacheability(&Scenario::CodeGen) < 0.1);
        assert!(at.cacheability(&Scenario::NewsAnalysis) > 0.4);
    }

    #[test]
    fn stats_track_classifications() {
        let mut at = AutoThink::new();
        at.classify("rust code example");
        at.classify("xyzzy");
        let s = at.stats();
        assert_eq!(s.total_classifications, 2);
        assert!(s.low_confidence_count >= 1);
    }

    #[test]
    fn multiple_keyword_matches_increase_confidence() {
        let mut at = AutoThink::new();
        let r1 = at.classify("rust code");
        let r2 = at.classify("rust code function implement async");
        assert!(
            r2.confidence >= r1.confidence,
            "more keywords should increase confidence: {} vs {}",
            r1.confidence,
            r2.confidence
        );
    }
}
