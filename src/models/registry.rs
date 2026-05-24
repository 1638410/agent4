use crate::config::ModelDef;
use dashmap::DashMap;
use reqwest::Client as HttpClient;
use serde::{Deserialize, Serialize};

/// Model registry — manages all registered models
#[derive(Debug)]
pub struct ModelRegistry {
    models: DashMap<String, ModelDef>,
    http_client: HttpClient,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub model_type: String,
    pub provider: String,
    pub tags: Vec<String>,
    pub priority: u32,
    pub base_url: Option<String>,
}

impl ModelDef {
    pub fn to_info(&self) -> ModelInfo {
        ModelInfo {
            id: self.id.clone(),
            name: self.name.clone(),
            model_type: format!("{:?}", self.model_type).to_lowercase(),
            provider: self.provider.clone(),
            tags: self.tags.clone(),
            priority: self.priority,
            base_url: self.base_url.clone(),
        }
    }
}

impl Default for ModelRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ModelRegistry {
    pub fn new() -> Self {
        Self {
            models: DashMap::new(),
            http_client: HttpClient::new(),
        }
    }

    pub fn register(&self, def: ModelDef) {
        self.models.insert(def.id.clone(), def);
    }

    pub fn register_many(&self, defs: Vec<ModelDef>) {
        for def in defs {
            self.register(def);
        }
    }

    pub fn unregister(&self, id: &str) -> Option<ModelDef> {
        self.models.remove(id).map(|(_, v)| v)
    }

    pub fn get(&self, id: &str) -> Option<ModelDef> {
        self.models.get(id).map(|r| r.clone())
    }

    pub fn list(&self) -> Vec<ModelInfo> {
        self.models.iter().map(|r| r.value().to_info()).collect()
    }

    pub fn list_by_tag(&self, tag: &str) -> Vec<ModelInfo> {
        self.models
            .iter()
            .filter(|r| r.tags.contains(&tag.to_string()))
            .map(|r| r.value().to_info())
            .collect()
    }

    pub fn list_by_type(&self, model_type: &str) -> Vec<ModelInfo> {
        let target = model_type.to_lowercase();
        self.models
            .iter()
            .filter(|r| format!("{:?}", r.model_type).to_lowercase() == target)
            .map(|r| r.value().to_info())
            .collect()
    }

    /// Call an OpenAI-compatible API and return parsed JSON response
    async fn call_api(
        &self,
        model_id: &str,
        endpoint: &str,
        body: serde_json::Value,
    ) -> Result<serde_json::Value, crate::error::Agent4Error> {
        let def = self.get(model_id).ok_or_else(|| {
            crate::error::Agent4Error::NotFound(format!("Model '{}' not found", model_id))
        })?;

        let base_url = def.base_url.as_deref().unwrap_or("http://127.0.0.1:8081");
        let api_key = def.api_key.as_deref().unwrap_or("not-needed");
        let model_name = def.model_name.as_deref().unwrap_or("default");

        let mut body = body;
        if !body.as_object().is_some_and(|o| o.contains_key("model")) {
            if let Some(o) = body.as_object_mut() {
                o.insert("model".into(), serde_json::json!(model_name));
            }
        }

        let url = format!("{}/v1/{}", base_url.trim_end_matches('/'), endpoint);

        let resp = self
            .http_client
            .post(&url)
            .header("Authorization", format!("Bearer {}", api_key))
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                tracing::warn!(%url, "HTTP request failed: {e}");
                crate::error::Agent4Error::ModelError(format!("HTTP request failed: {}", e))
            })?;

        resp.json().await.map_err(|e| {
            tracing::warn!(%url, "JSON parse failed: {e}");
            crate::error::Agent4Error::ModelError(format!("JSON parse failed: {}", e))
        })
    }

    /// Call a chat model via OpenAI-compatible API
    pub async fn chat_completion(
        &self,
        model_id: &str,
        messages: &[ChatMessage],
        temperature: f32,
        max_tokens: u32,
    ) -> Result<String, crate::error::Agent4Error> {
        let def = self.get(model_id).ok_or_else(|| {
            crate::error::Agent4Error::NotFound(format!("Model '{}' not found", model_id))
        })?;
        let model_name = def.model_name.as_deref().unwrap_or("default");

        let body = serde_json::json!({
            "model": model_name,
            "messages": messages,
            "temperature": temperature,
            "max_tokens": max_tokens,
            "stream": false,
        });

        let data = self.call_api(model_id, "chat/completions", body).await?;
        let content = data["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or("")
            .to_string();
        Ok(content)
    }

    /// Call embedding model
    pub async fn embed(
        &self,
        model_id: &str,
        text: &str,
    ) -> Result<Vec<f32>, crate::error::Agent4Error> {
        let def = self.get(model_id).ok_or_else(|| {
            crate::error::Agent4Error::NotFound(format!("Embed model '{}' not found", model_id))
        })?;
        let model_name = def.model_name.as_deref().unwrap_or("default");

        let body = serde_json::json!({
            "model": model_name,
            "input": text,
        });

        let data = self.call_api(model_id, "embeddings", body).await?;
        let embedding: Vec<f32> = data["data"][0]["embedding"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_f64().map(|f| f as f32))
                    .collect()
            })
            .unwrap_or_default();
        Ok(embedding)
    }

    /// Rerank: call a rerank model API
    pub async fn rerank(
        &self,
        model_id: &str,
        query: &str,
        documents: &[String],
    ) -> Result<Vec<(usize, f32)>, crate::error::Agent4Error> {
        let def = self.get(model_id).ok_or_else(|| {
            crate::error::Agent4Error::NotFound(format!("Rerank model '{}' not found", model_id))
        })?;
        let model_name = def.model_name.as_deref().unwrap_or("default");

        let body = serde_json::json!({
            "model": model_name,
            "query": query,
            "documents": documents,
        });

        let data = self.call_api(model_id, "rerank", body).await?;
        let results: Vec<(usize, f32)> = data["results"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| {
                        let idx = v["index"].as_u64()? as usize;
                        let score = v["relevance_score"].as_f64()? as f32;
                        Some((idx, score))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(results)
    }

    pub fn http_client(&self) -> &HttpClient {
        &self.http_client
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

impl ChatMessage {
    pub fn user(content: &str) -> Self {
        Self {
            role: "user".to_string(),
            content: content.to_string(),
        }
    }
    pub fn system(content: &str) -> Self {
        Self {
            role: "system".to_string(),
            content: content.to_string(),
        }
    }
    pub fn assistant(content: &str) -> Self {
        Self {
            role: "assistant".to_string(),
            content: content.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ModelDef, ModelType};

    fn registry() -> ModelRegistry {
        let r = ModelRegistry::new();
        r.register(ModelDef {
            id: "model-a".into(),
            name: "Model A".into(),
            model_type: ModelType::Chat,
            provider: "openai".into(),
            base_url: None,
            api_key: None,
            model_name: None,
            tags: vec!["fast".into(), "local".into()],
            priority: 10,
        });
        r.register(ModelDef {
            id: "model-b".into(),
            name: "Model B".into(),
            model_type: ModelType::Embed,
            provider: "local".into(),
            base_url: None,
            api_key: None,
            model_name: None,
            tags: vec!["embed".into()],
            priority: 5,
        });
        r
    }

    #[test]
    fn list_returns_all() {
        let r = registry();
        let models = r.list();
        assert_eq!(models.len(), 2);
    }

    #[test]
    fn list_by_tag_filters() {
        let r = registry();
        let fast = r.list_by_tag("fast");
        assert_eq!(fast.len(), 1);
        assert_eq!(fast[0].id, "model-a");
    }

    #[test]
    fn list_by_tag_no_match() {
        let r = registry();
        let none = r.list_by_tag("nonexistent");
        assert!(none.is_empty());
    }

    #[test]
    fn list_by_type_filters() {
        let r = registry();
        let chat = r.list_by_type("chat");
        assert_eq!(chat.len(), 1);
        assert_eq!(chat[0].id, "model-a");
    }

    #[test]
    fn unregister_removes() {
        let r = registry();
        assert!(r.get("model-a").is_some());
        r.unregister("model-a");
        assert!(r.get("model-a").is_none());
    }

    #[test]
    fn to_info_consistent() {
        let r = registry();
        let models = r.list();
        let by_tag = r.list_by_tag("fast");
        assert_eq!(by_tag.len(), 1);
        // find the matching model in list()
        let found = models.iter().find(|m| m.id == by_tag[0].id);
        assert!(
            found.is_some(),
            "list() should contain the same model as list_by_tag()"
        );
    }
}
