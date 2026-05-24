use crate::flow::types::*;
use crate::mcts::tree::MctsTree;
use crate::models::registry::{ChatMessage, ModelRegistry};
use crate::pipeline::stage_router::StageRouter;
use crate::time_budget::{ExecutionMode, TimeBudget};
use dashmap::DashMap;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

/// Cache of flow definitions (from user's visual editor).
///
/// The cache/FSRS/model/MCTS references are kept for the
/// upcoming async DAG execution refactor (S1 roadmap).
#[derive(Debug)]
pub struct FlowEngine {
    flows: DashMap<String, Flow>,
    stage_router: Arc<StageRouter>,
    model_registry: Arc<ModelRegistry>,
    #[allow(dead_code)]
    mcts_tree: Arc<parking_lot::RwLock<MctsTree>>,
    execution_results: DashMap<String, FlowResult>,
}

impl FlowEngine {
    pub fn new(
        stage_router: Arc<StageRouter>,
        model_registry: Arc<ModelRegistry>,
        mcts_tree: Arc<parking_lot::RwLock<MctsTree>>,
    ) -> Self {
        Self {
            flows: DashMap::new(),
            stage_router,
            model_registry,
            mcts_tree,
            execution_results: DashMap::new(),
        }
    }

    pub fn save_flow(&self, flow: Flow) -> Result<String, crate::error::Agent4Error> {
        flow.validate()?;
        let id = flow.id.clone();
        self.flows.insert(id.clone(), flow);
        Ok(id)
    }

    pub fn get_flow(&self, id: &str) -> Option<Flow> {
        self.flows.get(id).map(|f| f.clone())
    }

    pub fn list_flows(&self) -> Vec<FlowSummary> {
        self.flows
            .iter()
            .map(|f| {
                let flow = f.value();
                FlowSummary {
                    id: flow.id.clone(),
                    name: flow.name.clone(),
                    description: flow.description.clone(),
                    node_count: flow.nodes.len(),
                    edge_count: flow.edges.len(),
                    updated_at: flow.metadata.updated_at.clone(),
                }
            })
            .collect()
    }

    pub fn delete_flow(&self, id: &str) -> bool {
        self.flows.remove(id).is_some()
    }

    /// Execute a flow through the full speed-first pipeline.
    ///
    /// Stage-0: Cache check → IntentNormalizer → AutoThink → FsrsOracle predict
    /// Stage-1: [TODO: async KV Prefix preheat — S1 roadmap]
    /// Stage-2: DAG topological execution with TimeBudget gating
    /// Stage-3: Async cache writeback + FSRS KNN update
    pub async fn execute_flow(
        &self,
        flow_id: &str,
        input: &str,
        mode: ExecutionMode,
    ) -> Result<FlowResult, crate::error::Agent4Error> {
        let flow = self.get_flow(flow_id).ok_or_else(|| {
            crate::error::Agent4Error::NotFound(format!("Flow '{}' not found", flow_id))
        })?;
        flow.validate()?;

        let execution_id = uuid::Uuid::new_v4().to_string();
        let started_at = chrono::Utc::now().to_rfc3339();
        let start = Instant::now();

        // ── Stage-0: Zero-inference decision ──
        let decision = self.stage_router.decide(input).await;
        tracing::info!(
            action = ?decision.action,
            scenario = %decision.scenario,
            cache = ?decision.cache_hit,
            difficulty = %decision.estimated_difficulty,
            cold_start = decision.is_cold_start,
            "[Stage-0] decision"
        );

        // If cache hit at Stage-0, return immediately
        if let Some(cached) = &decision.cached_response {
            let result = FlowResult {
                flow_id: flow_id.to_string(),
                execution_id: execution_id.clone(),
                node_results: HashMap::new(),
                final_output: Some(cached.clone()),
                stage0_decision: Some(serde_json::to_value(&decision).unwrap_or_default()),
                metadata: ExecutionMetadata {
                    started_at,
                    finished_at: chrono::Utc::now().to_rfc3339(),
                    total_latency_ms: start.elapsed().as_millis() as u64,
                    total_tokens: 0,
                    parallel_groups: 0,
                    cache_hits: 1,
                },
            };
            self.execution_results.insert(execution_id, result.clone());
            return Ok(result);
        }

        // ── Stage-1: Preheating (TODO: async KV Prefix — S1 roadmap) ──

        // ── Stage-2: DAG topological execution with TimeBudget ──
        let budget = TimeBudget::new(mode);
        let layers = flow.topological_layers();
        let node_map: HashMap<String, &FlowNode> =
            flow.nodes.iter().map(|n| (n.id.clone(), n)).collect();

        let mut node_outputs: HashMap<String, String> = HashMap::new();
        // Seed the input node's output with the user's input
        for node in &flow.nodes {
            if node.node_type == NodeType::Input {
                node_outputs.insert(node.id.clone(), input.to_string());
            }
        }

        let mut node_results: HashMap<String, NodeResult> = HashMap::new();
        let mut cache_hits: u32 = 0;
        let mut total_tokens: u32 = 0;

        for layer in &layers {
            if budget.should_abort() {
                tracing::warn!("[TimeBudget] abort — remaining {:?}", budget.remaining());
                break;
            }
            for node_id in layer {
                let node = match node_map.get(node_id) {
                    Some(n) => n,
                    None => continue,
                };
                if node.node_type == NodeType::Input {
                    continue;
                }

                if budget.should_abort() {
                    tracing::warn!("[TimeBudget] abort before node {node_id}");
                    node_results.insert(
                        node_id.clone(),
                        NodeResult {
                            node_id: node_id.clone(),
                            node_type: format!("{:?}", node.node_type),
                            status: NodeStatus::Skipped,
                            output: None,
                            latency_ms: 0,
                            token_usage: TokenUsage::default(),
                            error: Some("time budget exhausted".into()),
                        },
                    );
                    continue;
                }

                let node_start = Instant::now();
                let input_text = self.collect_input(node_id, &flow.edges, &node_outputs);

                let (output, status, error, tokens) = match node.node_type {
                    NodeType::LlmCall => {
                        let model_id = node.config.model_id.as_deref().unwrap_or("local-llama");
                        let temp = node.config.temperature.unwrap_or(0.7);
                        let max_t = node.config.max_tokens.unwrap_or(512);
                        let sys = node.config.system_prompt.clone().unwrap_or_default();
                        let mut msgs = vec![];
                        if !sys.is_empty() {
                            msgs.push(ChatMessage::system(&sys));
                        }
                        msgs.push(ChatMessage::user(&input_text));
                        let chars_before = input_text.len() as u32;
                        match self
                            .model_registry
                            .chat_completion(model_id, &msgs, temp, max_t)
                            .await
                        {
                            Ok(text) => {
                                let chars = text.len() as u32;
                                (text, NodeStatus::Completed, None, chars_before + chars)
                            }
                            Err(e) => (
                                String::new(),
                                NodeStatus::Failed,
                                Some(e.to_string()),
                                chars_before,
                            ),
                        }
                    }
                    NodeType::Cache => {
                        if let Some(cached) = self.stage_router.ngram_cache.get(&input_text) {
                            cache_hits += 1;
                            (cached, NodeStatus::Cached, None, 0)
                        } else {
                            (input_text.clone(), NodeStatus::Completed, None, 0)
                        }
                    }
                    NodeType::Output => (input_text.clone(), NodeStatus::Completed, None, 0),
                    _ => (input_text.clone(), NodeStatus::Completed, None, 0),
                };
                total_tokens += tokens;

                if status != NodeStatus::Failed {
                    node_outputs.insert(node_id.clone(), output.clone());
                }

                node_results.insert(
                    node_id.clone(),
                    NodeResult {
                        node_id: node_id.clone(),
                        node_type: format!("{:?}", node.node_type),
                        status,
                        output: Some(output),
                        latency_ms: node_start.elapsed().as_millis() as u64,
                        token_usage: TokenUsage {
                            total_tokens: tokens,
                            ..Default::default()
                        },
                        error,
                    },
                );
            }
        }

        let final_output = flow
            .nodes
            .iter()
            .find(|n| n.node_type == NodeType::Output)
            .and_then(|n| node_outputs.get(&n.id))
            .cloned();

        // ── Stage-3: Async writeback ──
        let cache = self.stage_router.ngram_cache.clone();
        let input_owned = input.to_string();
        let output_for_cache = final_output.clone().unwrap_or_default();
        tokio::spawn(async move {
            cache.set(&input_owned, output_for_cache, "agent4");
        });

        let result = FlowResult {
            flow_id: flow_id.to_string(),
            execution_id: execution_id.clone(),
            node_results,
            final_output,
            stage0_decision: Some(serde_json::to_value(&decision).unwrap_or_default()),
            metadata: ExecutionMetadata {
                started_at,
                finished_at: chrono::Utc::now().to_rfc3339(),
                total_latency_ms: start.elapsed().as_millis() as u64,
                total_tokens,
                parallel_groups: layers.len() as u32,
                cache_hits,
            },
        };

        self.execution_results.insert(execution_id, result.clone());
        Ok(result)
    }

    /// Collect input text for a node from its incoming edges.
    fn collect_input(
        &self,
        node_id: &str,
        edges: &[FlowEdge],
        outputs: &HashMap<String, String>,
    ) -> String {
        let incoming: Vec<&FlowEdge> = edges.iter().filter(|e| e.target == node_id).collect();
        if incoming.is_empty() {
            // No incoming edges: use the first Output node's result, or empty
            outputs.values().next().cloned().unwrap_or_default()
        } else if incoming.len() == 1 {
            outputs
                .get(&incoming[0].source)
                .cloned()
                .unwrap_or_default()
        } else {
            // Merge multiple inputs with newlines
            incoming
                .iter()
                .filter_map(|e| outputs.get(&e.source))
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        }
    }

    pub fn get_execution(&self, execution_id: &str) -> Option<FlowResult> {
        self.execution_results.get(execution_id).map(|r| r.clone())
    }

    pub fn list_executions(&self, flow_id: &str) -> Vec<FlowResult> {
        self.execution_results
            .iter()
            .filter(|r| r.flow_id == flow_id)
            .map(|r| r.clone())
            .collect()
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct FlowSummary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub node_count: usize,
    pub edge_count: usize,
    pub updated_at: String,
}
