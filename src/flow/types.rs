use crate::error::Agent4Error;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

/// A flow is a directed graph of nodes connected by edges.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Flow {
    pub id: String,
    pub name: String,
    pub description: String,
    pub nodes: Vec<FlowNode>,
    pub edges: Vec<FlowEdge>,
    pub metadata: FlowMetadata,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowMetadata {
    pub created_at: String,
    pub updated_at: String,
    pub version: u32,
    pub tags: Vec<String>,
}

/// A node in the flow graph
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowNode {
    pub id: String,
    #[serde(rename = "type")]
    pub node_type: NodeType,
    pub label: String,
    pub position: NodePosition,
    pub config: NodeConfig,
    pub fsrs_state: Option<FsrsNodeState>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum NodeType {
    /// Input: receives user message
    Input,
    /// Output: sends to OpenAI-compatible endpoint
    Output,
    /// LLM Call: calls a model
    LlmCall,
    /// Embedding: compute embedding
    Embedding,
    /// Rerank: rerank results
    Rerank,
    /// Cache: ngram cache lookup
    Cache,
    /// Router: route based on condition
    Router,
    /// Parallel: fan-out to multiple branches
    Parallel,
    /// Merge: combine multiple inputs
    Merge,
    /// Transformer: transform data
    Transformer,
    /// MCTS Node: MCTS tree expansion point
    MctsNode,
    /// FSRS Grow: self-growing node
    FsrsGrow,
    /// Custom: user-defined
    Custom(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodePosition {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeConfig {
    pub model_id: Option<String>,
    pub system_prompt: Option<String>,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
    pub parallel_branches: Option<Vec<String>>,
    pub condition: Option<String>,
    pub transform_template: Option<String>,
    pub cache_ttl: Option<u64>,
    pub custom_params: HashMap<String, serde_json::Value>,
}

impl Default for NodeConfig {
    fn default() -> Self {
        Self {
            model_id: None,
            system_prompt: None,
            temperature: Some(0.7),
            max_tokens: Some(2048),
            parallel_branches: None,
            condition: None,
            transform_template: None,
            cache_ttl: None,
            custom_params: HashMap::new(),
        }
    }
}

/// FSRS state attached to a growing node
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsrsNodeState {
    pub difficulty: f32,
    pub stability_days: f32,
    pub retrievability: f32,
    pub review_count: u32,
    pub last_review: f64,
    pub child_count: u32,
    pub avg_rating: f32,
}

/// An edge connecting two nodes
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowEdge {
    pub id: String,
    pub source: String,
    pub target: String,
    pub label: Option<String>,
    pub condition: Option<String>,
    pub data_transform: Option<String>,
}

/// Result of executing a flow
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowResult {
    pub flow_id: String,
    pub execution_id: String,
    pub node_results: HashMap<String, NodeResult>,
    pub final_output: Option<String>,
    pub stage0_decision: Option<serde_json::Value>,
    pub metadata: ExecutionMetadata,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NodeResult {
    pub node_id: String,
    pub node_type: String,
    pub status: NodeStatus,
    pub output: Option<String>,
    pub latency_ms: u64,
    pub token_usage: TokenUsage,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
pub enum NodeStatus {
    #[default]
    Pending,
    Running,
    Completed,
    Failed,
    Skipped,
    Cached,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TokenUsage {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub total_tokens: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionMetadata {
    pub started_at: String,
    pub finished_at: String,
    pub total_latency_ms: u64,
    pub total_tokens: u32,
    pub parallel_groups: u32,
    pub cache_hits: u32,
}

impl Flow {
    pub fn new(name: &str) -> Self {
        let now = chrono::Utc::now().to_rfc3339();
        Self {
            id: Uuid::new_v4().to_string(),
            name: name.to_string(),
            description: String::new(),
            nodes: Vec::new(),
            edges: Vec::new(),
            metadata: FlowMetadata {
                created_at: now.clone(),
                updated_at: now,
                version: 1,
                tags: Vec::new(),
            },
        }
    }

    /// Topological sort of nodes based on edges
    pub fn topological_layers(&self) -> Vec<Vec<String>> {
        let mut in_degree: HashMap<String, usize> = HashMap::new();
        let mut adjacency: HashMap<String, Vec<String>> = HashMap::new();

        for node in &self.nodes {
            in_degree.entry(node.id.clone()).or_insert(0);
            adjacency.entry(node.id.clone()).or_default();
        }
        for edge in &self.edges {
            adjacency
                .entry(edge.source.clone())
                .or_default()
                .push(edge.target.clone());
            *in_degree.entry(edge.target.clone()).or_insert(0) += 1;
        }

        let mut layers = Vec::new();
        let mut current: Vec<String> = in_degree
            .iter()
            .filter(|(_, &deg)| deg == 0)
            .map(|(id, _)| id.clone())
            .collect();

        while !current.is_empty() {
            layers.push(current.clone());
            let next = Self::decrement_in_degree(&current, &adjacency, &mut in_degree);
            current = next;
        }
        layers
    }

    /// Decrement in-degree for nodes reachable from `current`,
    /// returning nodes whose in-degree dropped to zero.
    fn decrement_in_degree(
        current: &[String],
        adjacency: &HashMap<String, Vec<String>>,
        in_degree: &mut HashMap<String, usize>,
    ) -> Vec<String> {
        let mut next = Vec::new();
        for node_id in current {
            if let Some(neighbors) = adjacency.get(node_id) {
                for neighbor in neighbors {
                    if let Some(deg) = in_degree.get_mut(neighbor) {
                        *deg -= 1;
                        if *deg == 0 {
                            next.push(neighbor.clone());
                        }
                    }
                }
            }
        }
        next
    }

    /// Check if the flow is valid (all edges reference existing nodes)
    pub fn validate(&self) -> Result<(), Agent4Error> {
        let node_ids: std::collections::HashSet<String> =
            self.nodes.iter().map(|n| n.id.clone()).collect();

        for edge in &self.edges {
            if !node_ids.contains(&edge.source) {
                return Err(Agent4Error::BadRequest(format!(
                    "Edge {} references unknown source node: {}",
                    edge.id, edge.source
                )));
            }
            if !node_ids.contains(&edge.target) {
                return Err(Agent4Error::BadRequest(format!(
                    "Edge {} references unknown target node: {}",
                    edge.id, edge.target
                )));
            }
        }
        // Check for at least one input and one output
        let has_input = self.nodes.iter().any(|n| n.node_type == NodeType::Input);
        let has_output = self.nodes.iter().any(|n| n.node_type == NodeType::Output);
        if !has_input {
            return Err(Agent4Error::BadRequest(
                "Flow must have at least one Input node".into(),
            ));
        }
        if !has_output {
            return Err(Agent4Error::BadRequest(
                "Flow must have at least one Output node".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_node(id: &str, nt: NodeType) -> FlowNode {
        FlowNode {
            id: id.to_string(),
            node_type: nt,
            label: id.to_string(),
            position: NodePosition { x: 0.0, y: 0.0 },
            config: NodeConfig::default(),
            fsrs_state: None,
        }
    }

    fn make_flow(nodes: Vec<FlowNode>, edges: Vec<FlowEdge>) -> Flow {
        Flow {
            id: Uuid::new_v4().to_string(),
            name: "test".to_string(),
            description: String::new(),
            nodes,
            edges,
            metadata: FlowMetadata {
                created_at: String::new(),
                updated_at: String::new(),
                version: 1,
                tags: vec![],
            },
        }
    }

    fn make_edge(id: &str, source: &str, target: &str) -> FlowEdge {
        FlowEdge {
            id: id.into(),
            source: source.into(),
            target: target.into(),
            label: None,
            condition: None,
            data_transform: None,
        }
    }

    #[test]
    fn validate_rejects_missing_input() {
        let f = make_flow(vec![make_node("out", NodeType::Output)], vec![]);
        assert!(f.validate().is_err());
    }

    #[test]
    fn validate_rejects_missing_output() {
        let f = make_flow(vec![make_node("in", NodeType::Input)], vec![]);
        assert!(f.validate().is_err());
    }

    #[test]
    fn validate_rejects_dangling_edge() {
        let f = make_flow(
            vec![
                make_node("in", NodeType::Input),
                make_node("out", NodeType::Output),
            ],
            vec![make_edge("e1", "in", "missing")],
        );
        assert!(f.validate().is_err());
    }

    #[test]
    fn validate_accepts_valid_flow() {
        let f = make_flow(
            vec![
                make_node("in", NodeType::Input),
                make_node("out", NodeType::Output),
            ],
            vec![make_edge("e1", "in", "out")],
        );
        assert!(f.validate().is_ok());
    }

    #[test]
    fn topological_layers_linear_chain() {
        let f = make_flow(
            vec![
                make_node("a", NodeType::Input),
                make_node("b", NodeType::LlmCall),
                make_node("c", NodeType::Output),
            ],
            vec![make_edge("ab", "a", "b"), make_edge("bc", "b", "c")],
        );
        let layers = f.topological_layers();
        assert_eq!(layers.len(), 3, "linear chain should have 3 layers");
        assert_eq!(layers[0], vec!["a"]);
        assert_eq!(layers[1], vec!["b"]);
        assert_eq!(layers[2], vec!["c"]);
    }

    #[test]
    fn topological_layers_diamond() {
        let f = make_flow(
            vec![
                make_node("in", NodeType::Input),
                make_node("left", NodeType::LlmCall),
                make_node("right", NodeType::LlmCall),
                make_node("out", NodeType::Output),
            ],
            vec![
                make_edge("il", "in", "left"),
                make_edge("ir", "in", "right"),
                make_edge("lo", "left", "out"),
                make_edge("ro", "right", "out"),
            ],
        );
        let layers = f.topological_layers();
        assert_eq!(layers.len(), 3);
        assert_eq!(layers[0], vec!["in"]);
        assert_eq!(
            layers[1].len(),
            2,
            "middle layer should have 2 parallel nodes"
        );
        assert_eq!(layers[2], vec!["out"]);
    }

    #[test]
    fn topological_layers_isolated_node() {
        let f = make_flow(
            vec![
                make_node("a", NodeType::Input),
                make_node("b", NodeType::Output),
                make_node("c", NodeType::LlmCall),
            ],
            vec![make_edge("ab", "a", "b")],
        );
        let layers = f.topological_layers();
        assert!(layers[0].contains(&"a".to_string()) || layers[0].contains(&"c".to_string()));
    }
}
