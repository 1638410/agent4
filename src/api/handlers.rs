use axum::{
    extract::{Path, Query, State},
    response::{
        sse::{Event, KeepAlive, Sse},
        Json,
    },
};
use futures::stream::Stream;
use serde::Deserialize;
use std::convert::Infallible;
use std::sync::Arc;
use tokio::sync::mpsc;
use tracing;
use uuid::Uuid;

use crate::config::AppState;
use crate::error::{Agent4Error, Result};
use crate::flow::types::Flow;
use crate::models::registry::ModelInfo;

// ─── Flow CRUD ────────────────────────────────────────────

pub async fn list_flows(
    State(state): State<Arc<AppState>>,
) -> Json<Vec<crate::flow::engine::FlowSummary>> {
    Json(state.flow_engine.list_flows())
}

#[tracing::instrument(skip(state, flow))]
pub async fn create_flow(
    State(state): State<Arc<AppState>>,
    Json(flow): Json<Flow>,
) -> Result<Json<serde_json::Value>> {
    let id = state.flow_engine.save_flow(flow)?;
    tracing::info!(flow_id = %id, "flow created");
    Ok(Json(serde_json::json!({ "id": id, "status": "created" })))
}

pub async fn get_flow(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Flow>> {
    state
        .flow_engine
        .get_flow(&id)
        .ok_or_else(|| Agent4Error::NotFound(format!("Flow '{}' not found", id)))
        .map(Json)
}

#[tracing::instrument(skip(state, flow), fields(flow_id = %id))]
pub async fn update_flow(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(flow): Json<Flow>,
) -> Result<Json<serde_json::Value>> {
    let mut updated = flow;
    updated.id = id.clone();
    let id = state.flow_engine.save_flow(updated)?;
    tracing::info!(flow_id = %id, "flow updated");
    Ok(Json(serde_json::json!({ "id": id, "status": "updated" })))
}

#[tracing::instrument(skip(state), fields(flow_id = %id))]
pub async fn delete_flow(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>> {
    if state.flow_engine.delete_flow(&id) {
        tracing::info!("flow deleted");
        Ok(Json(serde_json::json!({ "status": "deleted" })))
    } else {
        Err(Agent4Error::NotFound(format!("Flow '{}' not found", id)))
    }
}

// ─── Flow Export / Import ───────────────────────────────────

pub async fn export_flow(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<crate::flow::types::Flow>> {
    state
        .flow_engine
        .get_flow(&id)
        .ok_or_else(|| Agent4Error::NotFound(format!("Flow '{}' not found", id)))
        .map(Json)
}

pub async fn import_flow(
    State(state): State<Arc<AppState>>,
    Json(flow): Json<crate::flow::types::Flow>,
) -> Result<Json<serde_json::Value>> {
    let id = state.flow_engine.save_flow(flow)?;
    tracing::info!(flow_id = %id, "flow imported");
    Ok(Json(serde_json::json!({ "id": id, "status": "imported" })))
}

// ─── Flow Templates ────────────────────────────────────────

const TEMPLATE_DIR: &str = "config/flows";

pub async fn list_templates() -> Result<Json<Vec<serde_json::Value>>> {
    let mut templates = Vec::new();
    let dir = match std::fs::read_dir(TEMPLATE_DIR) {
        Ok(d) => d,
        Err(_) => return Ok(Json(templates)),
    };
    for entry in dir.filter_map(|r| r.ok()) {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "json") {
            if let Ok(content) = std::fs::read_to_string(&path) {
                if let Ok(flow) = serde_json::from_str::<serde_json::Value>(&content) {
                    let name = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("unknown");
                    templates.push(serde_json::json!({
                        "name": name,
                        "label": flow.get("name").and_then(|v| v.as_str()).unwrap_or(name),
                        "description": flow.get("description").and_then(|v| v.as_str()).unwrap_or(""),
                        "flow": flow,
                    }));
                }
            }
        }
    }
    Ok(Json(templates))
}

pub async fn create_flow_from_template(
    State(state): State<Arc<AppState>>,
    Path(template_name): Path<String>,
) -> Result<Json<serde_json::Value>> {
    let path = format!("{}/{}.json", TEMPLATE_DIR, template_name);
    // Sanitize: only allow alphanumeric + dash
    if template_name
        .chars()
        .any(|c| !c.is_alphanumeric() && c != '-' && c != '_')
    {
        return Err(Agent4Error::BadRequest("invalid template name".into()));
    }
    let content = std::fs::read_to_string(&path)
        .map_err(|_| Agent4Error::NotFound(format!("Template '{}' not found", template_name)))?;
    let mut flow: crate::flow::types::Flow = serde_json::from_str(&content)
        .map_err(|e| Agent4Error::BadRequest(format!("invalid template JSON: {e}")))?;

    // Assign a new ID so copies are independent
    flow.id = uuid::Uuid::new_v4().to_string();
    flow.metadata.tags.retain(|t| t != "template");
    flow.metadata.version = 1;
    let now = chrono::Utc::now().to_rfc3339();
    flow.metadata.created_at = now.clone();
    flow.metadata.updated_at = now;

    let id = state.flow_engine.save_flow(flow)?;
    tracing::info!(flow_id = %id, template = %template_name, "flow created from template");
    Ok(Json(
        serde_json::json!({ "id": id, "status": "created", "from_template": template_name }),
    ))
}

// ─── Flow Execution ───────────────────────────────────────

#[derive(Deserialize)]
pub struct ExecuteFlowBody {
    pub input: String,
}

#[tracing::instrument(skip(state, body), fields(flow_id = %id))]
pub async fn execute_flow(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<ExecuteFlowBody>,
) -> Result<Json<crate::flow::types::FlowResult>> {
    let mode = *state.execution_mode.read();
    let result = state
        .flow_engine
        .execute_flow(&id, &body.input, mode)
        .await?;
    tracing::info!(execution_id = %result.execution_id, mode = ?mode, "flow executed");
    Ok(Json(result))
}

#[derive(Deserialize)]
pub struct StreamQuery {
    #[serde(default)]
    stream: bool,
}

/// Execute a flow with SSE streaming of per-node progress.
pub async fn execute_flow_stream(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(q): Query<StreamQuery>,
    Json(body): Json<ExecuteFlowBody>,
) -> std::result::Result<Sse<impl Stream<Item = std::result::Result<Event, Infallible>>>, Agent4Error>
{
    if !q.stream {
        return Err(crate::error::Agent4Error::BadRequest(
            "use POST /api/flows/{id}/execute for non-streaming".into(),
        ));
    }

    let (tx, mut rx) = mpsc::channel::<String>(32);
    let engine = state.flow_engine.clone();
    let input = body.input.clone();
    let mode = *state.execution_mode.read();

    tokio::spawn(async move {
        match engine.execute_flow(&id, &input, mode).await {
            Ok(result) => {
                let _ = tx
                    .send(
                        serde_json::json!({
                            "event": "complete",
                            "execution_id": result.execution_id,
                            "final_output": result.final_output,
                            "metadata": result.metadata,
                        })
                        .to_string(),
                    )
                    .await;
            }
            Err(e) => {
                let _ = tx
                    .send(
                        serde_json::json!({
                            "event": "error",
                            "message": e.to_string(),
                        })
                        .to_string(),
                    )
                    .await;
            }
        }
    });

    let stream = async_stream::stream! {
        while let Some(msg) = rx.recv().await {
            yield Ok(Event::default().data(msg));
        }
    };

    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}

pub async fn get_execution(
    State(state): State<Arc<AppState>>,
    Path((_flow_id, exec_id)): Path<(String, String)>,
) -> Result<Json<crate::flow::types::FlowResult>> {
    state
        .flow_engine
        .get_execution(&exec_id)
        .ok_or_else(|| Agent4Error::NotFound(format!("Execution '{}' not found", exec_id)))
        .map(Json)
}

// ─── Model Management ─────────────────────────────────────

pub async fn list_models(State(state): State<Arc<AppState>>) -> Json<Vec<ModelInfo>> {
    Json(state.model_registry.list())
}

pub async fn get_model(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<ModelInfo>> {
    state
        .model_registry
        .get(&id)
        .map(|def| ModelInfo {
            id: def.id.clone(),
            name: def.name.clone(),
            model_type: format!("{:?}", def.model_type).to_lowercase(),
            provider: def.provider.clone(),
            tags: def.tags.clone(),
            priority: def.priority,
            base_url: def.base_url.clone(),
        })
        .ok_or_else(|| Agent4Error::NotFound(format!("Model '{}' not found", id)))
        .map(Json)
}

#[derive(Deserialize)]
pub struct RegisterModelBody {
    pub id: String,
    pub name: String,
    pub model_type: String,
    pub provider: String,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub model_name: Option<String>,
    pub tags: Option<Vec<String>>,
    pub priority: Option<u32>,
}

#[tracing::instrument(skip(state, body), fields(model_id = %body.id))]
pub async fn register_model(
    State(state): State<Arc<AppState>>,
    Json(body): Json<RegisterModelBody>,
) -> Result<Json<serde_json::Value>> {
    let model_type = match body.model_type.to_lowercase().as_str() {
        "chat" => crate::config::ModelType::Chat,
        "embed" => crate::config::ModelType::Embed,
        "rerank" => crate::config::ModelType::Rerank,
        "image" => crate::config::ModelType::Image,
        _ => {
            return Err(Agent4Error::BadRequest(format!(
                "Unknown model type: {}",
                body.model_type
            )))
        }
    };

    let def = crate::config::ModelDef {
        id: body.id.clone(),
        name: body.name,
        model_type,
        provider: body.provider,
        base_url: body.base_url,
        api_key: body.api_key,
        model_name: body.model_name,
        tags: body.tags.unwrap_or_default(),
        priority: body.priority.unwrap_or(5),
    };

    state.model_registry.register(def);

    if let Some(mut config) = state.config.try_write() {
        config.models = state
            .model_registry
            .list()
            .iter()
            .map(|info| crate::config::ModelDef {
                id: info.id.clone(),
                name: info.name.clone(),
                model_type: match info.model_type.as_str() {
                    "chat" => crate::config::ModelType::Chat,
                    "embed" => crate::config::ModelType::Embed,
                    "rerank" => crate::config::ModelType::Rerank,
                    "image" => crate::config::ModelType::Image,
                    _ => crate::config::ModelType::Chat,
                },
                provider: info.provider.clone(),
                base_url: info.base_url.clone(),
                api_key: None,
                model_name: Some(info.id.clone()),
                tags: info.tags.clone(),
                priority: info.priority,
            })
            .collect();
        if let Err(e) = config.save("config/models.json") {
            tracing::warn!("failed to persist model registration: {e}");
        }
    }

    tracing::info!(model_id = %body.id, "model registered");
    Ok(Json(
        serde_json::json!({ "id": body.id, "status": "registered" }),
    ))
}

#[tracing::instrument(skip(state), fields(model_id = %id))]
pub async fn delete_model(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>> {
    if state.model_registry.unregister(&id).is_some() {
        Ok(Json(serde_json::json!({ "status": "deleted" })))
    } else {
        Err(Agent4Error::NotFound(format!("Model '{}' not found", id)))
    }
}

// ─── MCTS Tree Control ────────────────────────────────────

pub async fn get_mcts_tree(
    State(state): State<Arc<AppState>>,
) -> Json<crate::mcts::tree::MctsVisData> {
    let tree = state.mcts_tree.read();
    Json(tree.visualization_data())
}

#[derive(Deserialize)]
pub struct MctsActionBody {
    pub action: String,
    pub node_id: Option<String>,
    pub iterations: Option<usize>,
}

#[tracing::instrument(skip(state, body), fields(action = %body.action))]
pub async fn mcts_action(
    State(state): State<Arc<AppState>>,
    Json(body): Json<MctsActionBody>,
) -> Result<Json<serde_json::Value>> {
    let mut tree = state.mcts_tree.write();
    match body.action.as_str() {
        "run" => {
            let iters = body.iterations.unwrap_or(50);
            tree.run_mcts(iters);
            Ok(Json(
                serde_json::json!({ "status": "completed", "iterations": iters }),
            ))
        }
        "prune" => {
            if let Some(node_id) = &body.node_id {
                tree.prune(node_id);
                Ok(Json(
                    serde_json::json!({ "status": "pruned", "node_id": node_id }),
                ))
            } else {
                Err(Agent4Error::BadRequest(
                    "node_id required for prune".to_string(),
                ))
            }
        }
        "lock" => {
            if let Some(node_id) = &body.node_id {
                tree.lock_node(node_id);
                Ok(Json(
                    serde_json::json!({ "status": "locked", "node_id": node_id }),
                ))
            } else {
                Err(Agent4Error::BadRequest(
                    "node_id required for lock".to_string(),
                ))
            }
        }
        "unlock" => {
            if let Some(node_id) = &body.node_id {
                tree.unlock_node(node_id);
                Ok(Json(
                    serde_json::json!({ "status": "unlocked", "node_id": node_id }),
                ))
            } else {
                Err(Agent4Error::BadRequest(
                    "node_id required for unlock".to_string(),
                ))
            }
        }
        "expand" => {
            if let Some(node_id) = &body.node_id {
                let new_id = tree.add_child(
                    node_id,
                    &format!("manual_{}", &Uuid::new_v4().to_string()[..8]),
                    crate::mcts::tree::MctsNodeType::Expansion,
                    0.5,
                );
                match new_id {
                    Some(id) => Ok(Json(
                        serde_json::json!({ "status": "expanded", "new_node_id": id }),
                    )),
                    None => Err(Agent4Error::BadRequest(
                        "Max depth reached or node not found".to_string(),
                    )),
                }
            } else {
                Err(Agent4Error::BadRequest(
                    "node_id required for expand".to_string(),
                ))
            }
        }
        _ => Err(Agent4Error::BadRequest(format!(
            "Unknown action: {}",
            body.action
        ))),
    }
}

// ─── FSRS Stats ────────────────────────────────────────────

pub async fn get_fsrs_stats(
    State(state): State<Arc<AppState>>,
) -> Json<crate::fsrs::state::FsrsStats> {
    Json(state.fsrs_oracle.stats())
}

// ─── Cache Stats ──────────────────────────────────────────

pub async fn get_cache_stats(
    State(state): State<Arc<AppState>>,
) -> Json<crate::cache::ngram::CacheStats> {
    Json(state.ngram_cache.stats())
}

// ─── Health ────────────────────────────────────────────────

pub async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "status": "ok",
        "version": "0.1.0",
        "service": "agent4-visual-connector"
    }))
}

// ─── Task Management ────────────────────────────────────────

pub async fn create_task_project(
    State(_state): State<Arc<AppState>>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>> {
    let name = body
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("untitled");
    let list = crate::task::types::TaskList::new(name);
    list.save()?;
    Ok(Json(serde_json::json!({
        "project_id": list.project_id,
        "name": list.project_name,
        "status": "created"
    })))
}

pub async fn list_task_projects() -> Result<Json<Vec<serde_json::Value>>> {
    let projects = crate::task::types::TaskList::list_projects()?;
    let mut result = Vec::new();
    for pid in &projects {
        if let Ok(list) = crate::task::types::TaskList::load(pid) {
            result.push(serde_json::json!({
                "project_id": list.project_id,
                "name": list.project_name,
                "metadata": list.metadata,
            }));
        }
    }
    Ok(Json(result))
}

pub async fn get_task_project(
    Path(project_id): Path<String>,
) -> Result<Json<crate::task::types::TaskList>> {
    let list = crate::task::types::TaskList::load(&project_id)?;
    Ok(Json(list))
}

#[derive(Deserialize)]
pub struct AddTaskBody {
    pub description: String,
    #[serde(default)]
    pub dependencies: Vec<String>,
}

pub async fn add_task(
    Path(project_id): Path<String>,
    Json(body): Json<AddTaskBody>,
) -> Result<Json<serde_json::Value>> {
    let mut list = crate::task::types::TaskList::load(&project_id)?;
    let task = crate::task::engine::new_task(&body.description, &body.dependencies);
    let task_id = task.id.clone();
    list.add_task(task);
    list.save()?;
    Ok(Json(
        serde_json::json!({ "task_id": task_id, "status": "added" }),
    ))
}

pub async fn update_task_status(
    Path((project_id, task_id)): Path<(String, String)>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>> {
    let mut list = crate::task::types::TaskList::load(&project_id)?;
    let new_status = body
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or("active");
    if let Some(task) = list.tasks.get_mut(&task_id) {
        task.updated_at = chrono::Utc::now().to_rfc3339();
        match new_status {
            "completed" => list.on_task_completed(&task_id),
            "active" => task.status = crate::task::types::TaskStatus::Active,
            "failed" => task.status = crate::task::types::TaskStatus::Failed,
            "cancelled" => task.status = crate::task::types::TaskStatus::Cancelled,
            "blocked" => task.status = crate::task::types::TaskStatus::Blocked,
            _ => {}
        }
    }
    list.save()?;
    Ok(Json(serde_json::json!({ "status": "updated" })))
}

pub async fn delete_task_project(
    Path(project_id): Path<String>,
) -> Result<Json<serde_json::Value>> {
    let path = format!("tasks/{}.json", project_id);
    std::fs::remove_file(&path)
        .map_err(|_| Agent4Error::NotFound(format!("Project '{}' not found", project_id)))?;
    Ok(Json(serde_json::json!({ "status": "deleted" })))
}
