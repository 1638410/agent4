//! Task engine — persistence and lifecycle management.

use crate::task::types::{Task, TaskList};
use std::path::PathBuf;

const TASK_DIR: &str = "tasks";

impl TaskList {
    /// Persist to JSON file.
    pub fn save(&self) -> Result<(), crate::error::Agent4Error> {
        let dir = Self::task_dir();
        std::fs::create_dir_all(&dir).map_err(crate::error::Agent4Error::Io)?;
        let path = dir.join(format!("{}.json", self.project_id));
        let content = serde_json::to_string_pretty(self)?;
        std::fs::write(&path, &content)?;
        Ok(())
    }

    /// Load from JSON file.
    pub fn load(project_id: &str) -> Result<Self, crate::error::Agent4Error> {
        let path = Self::task_dir().join(format!("{}.json", project_id));
        let content = std::fs::read_to_string(&path).map_err(|_| {
            crate::error::Agent4Error::NotFound(format!("Task project '{}' not found", project_id))
        })?;
        let list = serde_json::from_str(&content)?;
        Ok(list)
    }

    /// List all saved project IDs.
    pub fn list_projects() -> Result<Vec<String>, crate::error::Agent4Error> {
        let dir = Self::task_dir();
        if !dir.exists() {
            return Ok(vec![]);
        }
        let mut projects = Vec::new();
        for entry in std::fs::read_dir(&dir).map_err(crate::error::Agent4Error::Io)? {
            let entry = entry.map_err(crate::error::Agent4Error::Io)?;
            if let Some(stem) = entry.path().file_stem() {
                projects.push(stem.to_string_lossy().to_string());
            }
        }
        Ok(projects)
    }

    fn task_dir() -> PathBuf {
        PathBuf::from(TASK_DIR)
    }
}

/// Create a new task with defaults.
pub fn new_task(description: &str, dependencies: &[String]) -> Task {
    let now = chrono::Utc::now().to_rfc3339();
    Task {
        id: uuid::Uuid::new_v4().to_string(),
        description: description.to_string(),
        dependencies: dependencies.to_vec(),
        blockers: Vec::new(),
        status: if dependencies.is_empty() {
            crate::task::types::TaskStatus::Ready
        } else {
            crate::task::types::TaskStatus::Pending
        },
        priority: 5,
        assigned_to: None,
        estimated_difficulty: 5.0,
        estimated_ms: 2000,
        created_at: now.clone(),
        updated_at: now,
        completed_at: None,
        metadata: std::collections::HashMap::new(),
    }
}
