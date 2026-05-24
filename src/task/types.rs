//! Task system data types — DAG-based project task management.
//!
//! Replaces linear TODO lists with dependency-aware task graphs.
//! See `doc/11-task-system-design.md`.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A single task node in a project.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub description: String,
    pub dependencies: Vec<String>,
    pub blockers: Vec<Blocker>,
    pub status: TaskStatus,
    pub priority: u8,
    pub assigned_to: Option<String>,
    pub estimated_difficulty: f32,
    pub estimated_ms: u64,
    pub created_at: String,
    pub updated_at: String,
    pub completed_at: Option<String>,
    pub metadata: HashMap<String, serde_json::Value>,
}

/// A blocker preventing task progress.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Blocker {
    pub reason: String,
    pub kind: BlockerKind,
    pub unblock_condition: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum BlockerKind {
    WaitingOnDependency,
    AwaitingInput,
    ResourceConstraint,
    TechnicalBlock,
    Other,
}

/// Task lifecycle state.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Pending,
    Ready,
    Active,
    Completed,
    Failed,
    Blocked,
    Cancelled,
}

/// A project-level task collection with DAG execution order.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskList {
    pub project_id: String,
    pub project_name: String,
    pub tasks: HashMap<String, Task>,
    pub execution_order: Vec<String>,
    pub metadata: TaskListMetadata,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskListMetadata {
    pub created_at: String,
    pub updated_at: String,
    pub total_tasks: u32,
    pub completed_tasks: u32,
    pub active_tasks: u32,
    pub blocked_tasks: u32,
}

impl TaskList {
    /// Create a new empty task list.
    pub fn new(project_name: &str) -> Self {
        let now = chrono::Utc::now().to_rfc3339();
        Self {
            project_id: uuid::Uuid::new_v4().to_string(),
            project_name: project_name.to_string(),
            tasks: HashMap::new(),
            execution_order: Vec::new(),
            metadata: TaskListMetadata {
                created_at: now.clone(),
                updated_at: now,
                total_tasks: 0,
                completed_tasks: 0,
                active_tasks: 0,
                blocked_tasks: 0,
            },
        }
    }

    /// Add a task to the list.
    pub fn add_task(&mut self, task: Task) -> String {
        let id = task.id.clone();
        self.tasks.insert(id.clone(), task);
        self.recompute_order();
        self.update_metadata();
        id
    }

    /// Get tasks that are ready to execute (dependencies satisfied, no blockers).
    pub fn ready_tasks(&self) -> Vec<&Task> {
        self.tasks
            .values()
            .filter(|t| {
                t.status == TaskStatus::Ready
                    && t.blockers.is_empty()
                    && t.dependencies.iter().all(|dep_id| {
                        self.tasks
                            .get(dep_id)
                            .map(|dep| dep.status == TaskStatus::Completed)
                            .unwrap_or(false)
                    })
            })
            .collect()
    }

    /// Mark a task as completed and propagate status to dependents.
    pub fn on_task_completed(&mut self, task_id: &str) {
        if let Some(task) = self.tasks.get_mut(task_id) {
            task.status = TaskStatus::Completed;
            task.completed_at = Some(chrono::Utc::now().to_rfc3339());
        }
        // Collect dependent IDs and their dep-satisfaction status before mutating
        let mut to_ready = Vec::new();
        for (dep_id, dep) in self.tasks.iter() {
            if dep.dependencies.contains(&task_id.to_string()) && dep.status == TaskStatus::Pending
            {
                let all_done = dep.dependencies.iter().all(|d| {
                    self.tasks
                        .get(d)
                        .map(|t| t.status == TaskStatus::Completed)
                        .unwrap_or(true)
                });
                if all_done {
                    to_ready.push(dep_id.clone());
                }
            }
        }
        for dep_id in to_ready {
            if let Some(dep) = self.tasks.get_mut(&dep_id) {
                dep.status = TaskStatus::Ready;
            }
        }
        self.recompute_order();
        self.update_metadata();
    }

    /// Recompute topological execution order.
    fn recompute_order(&mut self) {
        let mut order = Vec::new();
        let mut visited: HashMap<String, bool> =
            self.tasks.keys().map(|id| (id.clone(), false)).collect();

        // Simple topological sort via in-degree counting
        let mut in_degree: HashMap<String, usize> = HashMap::new();
        for task in self.tasks.values() {
            in_degree.entry(task.id.clone()).or_insert(0);
            for dep in &task.dependencies {
                let _ = *in_degree.entry(dep.clone()).or_insert(0); // ensure key exists
                *in_degree.entry(task.id.clone()).or_insert(0) += 1;
            }
        }

        let mut ready: Vec<String> = in_degree
            .iter()
            .filter(|(_, &deg)| deg == 0)
            .map(|(id, _)| id.clone())
            .collect();

        while !ready.is_empty() {
            let current = ready.remove(0);
            if visited.get(&current).copied().unwrap_or(true) {
                continue;
            }
            visited.insert(current.clone(), true);
            order.push(current.clone());
        }
        self.execution_order = order;
    }

    fn update_metadata(&mut self) {
        let total = self.tasks.len() as u32;
        let completed = self
            .tasks
            .values()
            .filter(|t| t.status == TaskStatus::Completed)
            .count() as u32;
        let active = self
            .tasks
            .values()
            .filter(|t| t.status == TaskStatus::Active)
            .count() as u32;
        let blocked = self
            .tasks
            .values()
            .filter(|t| t.status == TaskStatus::Blocked)
            .count() as u32;
        self.metadata = TaskListMetadata {
            created_at: self.metadata.created_at.clone(),
            updated_at: chrono::Utc::now().to_rfc3339(),
            total_tasks: total,
            completed_tasks: completed,
            active_tasks: active,
            blocked_tasks: blocked,
        };
    }
}
