//! OpenAI-compatible API endpoint.
//!
//! Provides `/v1/chat/completions` so that external tools can treat
//! agent4 as a drop-in replacement for the OpenAI chat API.

use axum::{extract::State, response::Json};
use serde::Deserialize;
use std::sync::Arc;

use crate::config::AppState;
use crate::models::registry::ChatMessage;

#[derive(Deserialize)]
pub struct ChatCompletionRequest {
    pub model: String,
    pub messages: Vec<ChatCompletionMessage>,
    #[serde(default)]
    pub stream: bool,
    #[serde(default = "default_temperature")]
    pub temperature: f32,
    #[serde(default = "default_max_tokens")]
    pub max_tokens: u32,
}

#[derive(Deserialize)]
pub struct ChatCompletionMessage {
    pub role: String,
    pub content: String,
}

fn default_temperature() -> f32 {
    0.7
}
fn default_max_tokens() -> u32 {
    1024
}

pub async fn chat_completions(
    State(state): State<Arc<AppState>>,
    Json(body): Json<ChatCompletionRequest>,
) -> Result<Json<serde_json::Value>, crate::error::Agent4Error> {
    // Convert OpenAI messages to agent4 ChatMessage
    let messages: Vec<ChatMessage> = body
        .messages
        .iter()
        .map(|m| match m.role.as_str() {
            "system" => ChatMessage::system(&m.content),
            "assistant" => ChatMessage::assistant(&m.content),
            _ => ChatMessage::user(&m.content),
        })
        .collect();

    // Find the model (use body.model or fall back to first registered chat model)
    let models = state.model_registry.list();
    let model_id = if state.model_registry.get(&body.model).is_some() {
        body.model.clone()
    } else {
        models
            .iter()
            .find(|m| m.model_type == "chat")
            .map(|m| m.id.clone())
            .ok_or_else(|| {
                crate::error::Agent4Error::NotFound(format!(
                    "No chat model available (requested '{}')",
                    body.model
                ))
            })?
    };

    let answer = state
        .model_registry
        .chat_completion(&model_id, &messages, body.temperature, body.max_tokens)
        .await?;

    // Run Stage-0 decision for dashboard display + cache writeback
    let last_msg = body
        .messages
        .last()
        .map(|m| m.content.as_str())
        .unwrap_or("");
    let stage = state.stage_router.decide(last_msg).await;
    let stage_json = serde_json::to_value(&stage).unwrap_or_default();

    // Async cache writeback for subsequent requests
    if stage.cache_hit == crate::pipeline::stage_router::CacheHitLevel::Miss && !answer.is_empty() {
        let cache = state.stage_router.ngram_cache.clone();
        let query_owned = last_msg.to_string();
        let answer_clone = answer.clone();
        tokio::spawn(async move {
            cache.set(&query_owned, answer_clone, "agent4");
        });
    }

    // Expand MCTS tree on first request so dashboard shows nodes
    {
        let mut tree = state.mcts_tree.write();
        if tree.nodes.len() <= 1 {
            tree.run_mcts(10);
        }
    }

    let content_len = answer.len() as u32;
    let prompt_tokens: u32 = messages.iter().map(|m| m.content.len() as u32).sum();

    Ok(Json(serde_json::json!({
        "id": format!("chatcmpl-{}", uuid::Uuid::new_v4().to_string().split('-').next().unwrap_or("")),
        "object": "chat.completion",
        "created": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs(),
        "model": model_id,
        "choices": [{
            "index": 0,
            "message": {
                "role": "assistant",
                "content": answer
            },
            "finish_reason": "stop"
        }],
        "usage": {
            "prompt_tokens": prompt_tokens,
            "completion_tokens": content_len,
            "total_tokens": prompt_tokens + content_len
        },
        "stage0_decision": stage_json
    })))
}
