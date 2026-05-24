use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

/// A node in the MCTS tree
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MctsNode {
    pub id: String,
    pub label: String,
    /// Which flow node this MCTS node represents
    pub flow_node_id: Option<String>,
    /// Parent node ID (None for root)
    pub parent_id: Option<String>,
    /// Children node IDs
    pub children_ids: Vec<String>,
    /// Exploration statistics
    pub visits: u32,
    pub total_value: f32,
    pub avg_value: f32,
    /// UCB1 exploration bonus
    pub exploration_bonus: f32,
    /// Is this node terminal (output)?
    pub is_terminal: bool,
    /// Is this node manually locked (user pinned)?
    pub locked: bool,
    /// FSRS-enhanced prior probability
    pub fsrs_prior: f32,
    /// Depth from root
    pub depth: u32,
    /// Position for visualization
    pub position: (f64, f64),
    /// Color/type hint
    pub node_type: MctsNodeType,
    /// Custom metadata
    pub metadata: HashMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum MctsNodeType {
    Root,
    Decision,
    Expansion,
    Simulation,
    Backprop,
    Terminal,
    CacheHit,
    Pruned,
    UserPinned,
    Growing,
}

/// The full MCTS tree
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MctsTree {
    pub nodes: HashMap<String, MctsNode>,
    pub root_id: String,
    pub config: MctsTreeConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MctsTreeConfig {
    pub exploration_constant: f32,
    pub max_rollouts: usize,
    pub max_depth: usize,
}

impl Default for MctsTreeConfig {
    fn default() -> Self {
        Self {
            exploration_constant: 1.41,
            max_rollouts: 50,
            max_depth: 10,
        }
    }
}

impl MctsTree {
    pub fn new(root_label: &str, config: MctsTreeConfig) -> Self {
        let root_id = Uuid::new_v4().to_string();
        let mut nodes = HashMap::new();
        nodes.insert(
            root_id.clone(),
            MctsNode {
                id: root_id.clone(),
                label: root_label.to_string(),
                flow_node_id: None,
                parent_id: None,
                children_ids: Vec::new(),
                visits: 0,
                total_value: 0.0,
                avg_value: 0.0,
                exploration_bonus: 0.0,
                is_terminal: false,
                locked: false,
                fsrs_prior: 1.0,
                depth: 0,
                position: (400.0, 50.0),
                node_type: MctsNodeType::Root,
                metadata: HashMap::new(),
            },
        );
        Self {
            nodes,
            root_id,
            config,
        }
    }

    /// UCB1 value for a node
    pub fn ucb1(&self, node: &MctsNode, parent_visits: u32) -> f32 {
        if node.visits == 0 {
            return f32::MAX; // Always explore unvisited nodes
        }
        let exploitation = node.avg_value;
        let exploration = self.config.exploration_constant * (parent_visits as f32).ln().sqrt()
            / (1.0 + node.visits as f32).sqrt();
        // FSRS-enhanced prior bonus
        let prior_bonus = node.fsrs_prior * 0.1;
        exploitation + exploration + prior_bonus
    }

    /// Select the best child using UCB1
    pub fn select_child(&self, node_id: &str) -> Option<String> {
        let node = self.nodes.get(node_id)?;
        let parent_visits = node.visits.max(1);

        node.children_ids
            .iter()
            .filter_map(|child_id| {
                let child = self.nodes.get(child_id)?;
                let ucb = self.ucb1(child, parent_visits);
                Some((child_id.clone(), ucb))
            })
            .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(id, _)| id)
    }

    /// Add a child node
    pub fn add_child(
        &mut self,
        parent_id: &str,
        label: &str,
        node_type: MctsNodeType,
        fsrs_prior: f32,
    ) -> Option<String> {
        let parent = self.nodes.get(parent_id)?;
        let depth = parent.depth + 1;

        if depth >= self.config.max_depth as u32 {
            return None;
        }

        let child_id = Uuid::new_v4().to_string();
        let parent_pos = parent.position;
        let child_count = parent.children_ids.len() as f64;

        let child = MctsNode {
            id: child_id.clone(),
            label: label.to_string(),
            flow_node_id: None,
            parent_id: Some(parent_id.to_string()),
            children_ids: Vec::new(),
            visits: 0,
            total_value: 0.0,
            avg_value: 0.0,
            exploration_bonus: 0.0,
            is_terminal: node_type == MctsNodeType::Terminal,
            locked: false,
            fsrs_prior,
            depth,
            position: (
                parent_pos.0 - 150.0 + child_count * 200.0,
                parent_pos.1 + 120.0,
            ),
            node_type,
            metadata: HashMap::new(),
        };

        let child_id_clone = child_id.clone();
        self.nodes.insert(child_id, child);

        if let Some(p) = self.nodes.get_mut(parent_id) {
            p.children_ids.push(child_id_clone.clone());
        }

        Some(child_id_clone)
    }

    /// Backpropagate a value from a leaf node up to the root
    pub fn backpropagate(&mut self, leaf_id: &str, value: f32) {
        let mut current_id = Some(leaf_id.to_string());
        while let Some(id) = current_id {
            if let Some(node) = self.nodes.get_mut(&id) {
                node.visits += 1;
                node.total_value += value;
                node.avg_value = node.total_value / node.visits as f32;
                current_id = node.parent_id.clone();
            } else {
                break;
            }
        }
    }

    /// Run rollouts from a given node
    pub fn rollout(&mut self, start_id: &str, max_depth: u32) -> f32 {
        let mut current_id = start_id.to_string();
        let mut depth = 0;

        while depth < max_depth {
            if let Some(node) = self.nodes.get(&current_id) {
                if node.is_terminal || node.children_ids.is_empty() {
                    // Terminal node or leaf: return simulated value based on depth
                    return 1.0 - (depth as f32 / max_depth as f32) * 0.3;
                }
                // Select random child for rollout
                let child_id = node
                    .children_ids
                    .first()
                    .or_else(|| node.children_ids.last())
                    .cloned();
                match child_id {
                    Some(id) => current_id = id,
                    None => break,
                }
            } else {
                break;
            }
            depth += 1;
        }
        0.5 // Default value
    }

    /// Run full MCTS from root
    pub fn run_mcts(&mut self, iterations: usize) {
        for _ in 0..iterations {
            // Selection
            let mut current = self.root_id.clone();
            while let Some(child) = self.select_child(&current) {
                current = child;
                if let Some(node) = self.nodes.get(&current) {
                    if node.children_ids.is_empty() && !node.is_terminal {
                        break; // Expand at leaf
                    }
                    if node.is_terminal {
                        break;
                    }
                }
            }

            // Expansion: add a child
            let child_id = self.add_child(
                &current,
                &format!("rollout_{}", rand_id(4)),
                MctsNodeType::Simulation,
                0.5,
            );
            let leaf = child_id.unwrap_or_else(|| current.clone());

            // Simulation (rollout)
            let value = self.rollout(&leaf, self.config.max_depth as u32);

            // Backpropagation
            self.backpropagate(&leaf, value);
        }
    }

    /// Get the best path from root to terminal
    pub fn best_path(&self) -> Vec<String> {
        let mut path = Vec::new();
        let mut current = self.root_id.clone();

        loop {
            path.push(current.clone());
            if let Some(node) = self.nodes.get(&current) {
                if node.is_terminal || node.children_ids.is_empty() {
                    break;
                }
                // Pick child with highest avg_value
                let best = node
                    .children_ids
                    .iter()
                    .filter_map(|id| {
                        let child = self.nodes.get(id)?;
                        Some((id.clone(), child.avg_value))
                    })
                    .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));

                match best {
                    Some((id, _)) => current = id,
                    None => break,
                }
            } else {
                break;
            }
        }
        path
    }

    /// Get serializable tree data for the frontend
    pub fn visualization_data(&self) -> MctsVisData {
        let nodes: Vec<MctsNodeVis> = self
            .nodes
            .values()
            .map(|n| MctsNodeVis {
                id: n.id.clone(),
                label: n.label.clone(),
                parent_id: n.parent_id.clone(),
                visits: n.visits,
                avg_value: n.avg_value,
                depth: n.depth,
                x: n.position.0,
                y: n.position.1,
                node_type: format!("{:?}", n.node_type).to_lowercase(),
                locked: n.locked,
                is_terminal: n.is_terminal,
            })
            .collect();

        let edges: Vec<MctsEdgeVis> = self
            .nodes
            .values()
            .flat_map(|n| {
                n.children_ids
                    .iter()
                    .map(|child_id| MctsEdgeVis {
                        source: n.id.clone(),
                        target: child_id.clone(),
                        visits: n.visits,
                        value: n.avg_value,
                    })
                    .collect::<Vec<_>>()
            })
            .collect();

        MctsVisData {
            nodes,
            edges,
            root_id: self.root_id.clone(),
        }
    }

    /// Manually prune a subtree
    pub fn prune(&mut self, node_id: &str) {
        // Remove children recursively
        let children: Vec<String> = self
            .nodes
            .get(node_id)
            .map(|n| n.children_ids.clone())
            .unwrap_or_default();

        for child_id in children {
            self.prune(&child_id);
        }

        // Mark node as pruned
        if let Some(node) = self.nodes.get_mut(node_id) {
            node.node_type = MctsNodeType::Pruned;
            node.children_ids.clear();
        }
    }

    /// Pin/lock a node so MCTS won't explore alternatives at this level
    pub fn lock_node(&mut self, node_id: &str) {
        if let Some(node) = self.nodes.get_mut(node_id) {
            node.locked = true;
            node.node_type = MctsNodeType::UserPinned;
        }
    }

    /// Unlock a node
    pub fn unlock_node(&mut self, node_id: &str) {
        if let Some(node) = self.nodes.get_mut(node_id) {
            node.locked = false;
            node.node_type = MctsNodeType::Decision;
        }
    }
}

fn rand_id(len: usize) -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("{:x}", seed).chars().take(len).collect()
}

// Visualization types for frontend

#[derive(Debug, Clone, Serialize)]
pub struct MctsVisData {
    pub nodes: Vec<MctsNodeVis>,
    pub edges: Vec<MctsEdgeVis>,
    pub root_id: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct MctsNodeVis {
    pub id: String,
    pub label: String,
    pub parent_id: Option<String>,
    pub visits: u32,
    pub avg_value: f32,
    pub depth: u32,
    pub x: f64,
    pub y: f64,
    pub node_type: String,
    pub locked: bool,
    pub is_terminal: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct MctsEdgeVis {
    pub source: String,
    pub target: String,
    pub visits: u32,
    pub value: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_tree() -> MctsTree {
        MctsTree::new("test_root", MctsTreeConfig::default())
    }

    /// Add a child to the tree's root, avoiding the self-borrow issue.
    fn add_root_child(t: &mut MctsTree, label: &str, nt: MctsNodeType, prior: f32) -> String {
        let rid = t.root_id.clone();
        t.add_child(&rid, label, nt, prior).unwrap()
    }

    #[test]
    fn new_tree_has_root() {
        let t = make_tree();
        assert!(t.nodes.contains_key(&t.root_id));
        let root = t.nodes.get(&t.root_id).unwrap();
        assert_eq!(root.label, "test_root");
        assert_eq!(root.depth, 0);
        assert_eq!(root.node_type, MctsNodeType::Root);
    }

    #[test]
    fn add_child_links_parent() {
        let mut t = make_tree();
        let child_id = add_root_child(&mut t, "child_a", MctsNodeType::Decision, 0.8);
        let root = t.nodes.get(&t.root_id).unwrap();
        assert!(root.children_ids.contains(&child_id));
        let child = t.nodes.get(&child_id).unwrap();
        assert_eq!(child.parent_id.as_deref(), Some(t.root_id.as_str()));
        assert_eq!(child.depth, 1);
        assert_eq!(child.fsrs_prior, 0.8);
    }

    #[test]
    fn add_child_respects_max_depth() {
        // root at depth 0 → max_depth=2 allows children at depth 1 but not 2
        let mut t = MctsTree::new(
            "r",
            MctsTreeConfig {
                max_depth: 2,
                ..Default::default()
            },
        );
        let c1 = add_root_child(&mut t, "c1", MctsNodeType::Decision, 0.5);
        assert!(!c1.is_empty());
        // c1 is at depth 1, adding another child would put it at depth 2 (== max_depth) → rejected
        let c2 = t.add_child(&c1, "c2", MctsNodeType::Decision, 0.5);
        assert!(c2.is_none(), "should not add child at depth >= max_depth");
    }

    #[test]
    fn backprop_increments_ancestors() {
        let mut t = make_tree();
        let c1 = add_root_child(&mut t, "c1", MctsNodeType::Decision, 0.5);
        let c2 = t
            .add_child(&c1, "c2", MctsNodeType::Simulation, 0.5)
            .unwrap();

        t.backpropagate(&c2, 0.8);

        for id in [&t.root_id, &c1, &c2] {
            let node = t.nodes.get(id).unwrap();
            assert_eq!(node.visits, 1, "{id} should have 1 visit");
            assert_eq!(node.total_value, 0.8, "{id} should have 0.8 total");
            assert!(
                (node.avg_value - 0.8).abs() < 0.001,
                "{id} avg should be 0.8"
            );
        }
    }

    #[test]
    fn backprop_aggregates_multiple_values() {
        let mut t = make_tree();
        let c1 = add_root_child(&mut t, "c1", MctsNodeType::Decision, 0.5);
        t.backpropagate(&c1, 1.0);
        t.backpropagate(&c1, 0.0);

        let root = t.nodes.get(&t.root_id).unwrap();
        assert_eq!(root.visits, 2);
        assert!((root.avg_value - 0.5).abs() < 0.001);
    }

    #[test]
    fn ucb1_prefers_unvisited() {
        let mut t = make_tree();
        let visited_id = add_root_child(&mut t, "visited", MctsNodeType::Decision, 0.5);
        add_root_child(&mut t, "unvisited", MctsNodeType::Decision, 0.5);

        t.backpropagate(&visited_id, 0.5);

        let best = t.select_child(&t.root_id).unwrap();
        let best_node = t.nodes.get(&best).unwrap();
        assert_eq!(best_node.visits, 0, "should prefer unvisited child");
    }

    #[test]
    fn rollout_returns_value_for_terminal() {
        let mut t = make_tree();
        let leaf = add_root_child(&mut t, "leaf", MctsNodeType::Terminal, 0.5);
        {
            let n = t.nodes.get_mut(&leaf).unwrap();
            n.is_terminal = true;
        }
        let val = t.rollout(&leaf, 5);
        assert!(val > 0.6, "terminal should return high value, got {val}");
    }

    #[test]
    fn best_path_follows_highest_avg() {
        let mut t = make_tree();
        let hi = add_root_child(&mut t, "hi", MctsNodeType::Decision, 0.5);
        let lo = add_root_child(&mut t, "lo", MctsNodeType::Decision, 0.5);
        t.backpropagate(&hi, 1.0);
        t.backpropagate(&lo, 0.1);

        let path = t.best_path();
        assert!(path.contains(&hi));
        assert!(!path.contains(&lo));
    }

    #[test]
    fn prune_clears_subtree() {
        let mut t = make_tree();
        let c1 = add_root_child(&mut t, "c1", MctsNodeType::Decision, 0.5);
        t.add_child(&c1, "c2", MctsNodeType::Simulation, 0.5);
        t.prune(&c1);

        let pruned = t.nodes.get(&c1).unwrap();
        assert_eq!(pruned.node_type, MctsNodeType::Pruned);
        assert!(pruned.children_ids.is_empty());
    }

    #[test]
    fn lock_unlock_toggles() {
        let mut t = make_tree();
        let c1 = add_root_child(&mut t, "c1", MctsNodeType::Decision, 0.5);

        t.lock_node(&c1);
        let locked = t.nodes.get(&c1).unwrap();
        assert!(locked.locked);
        assert_eq!(locked.node_type, MctsNodeType::UserPinned);

        t.unlock_node(&c1);
        let unlocked = t.nodes.get(&c1).unwrap();
        assert!(!unlocked.locked);
        assert_eq!(unlocked.node_type, MctsNodeType::Decision);
    }
}
