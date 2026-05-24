use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub server: ServerConfig,
    pub models: Vec<ModelDef>,
    pub cache: CacheConfig,
    pub fsrs: FsrsConfig,
    pub mcts: MctsConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    pub static_dir: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelDef {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub model_type: ModelType,
    pub provider: String,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub model_name: Option<String>,
    pub tags: Vec<String>,
    pub priority: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum ModelType {
    Chat,
    Embed,
    Rerank,
    Image,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheConfig {
    pub ngram_n: usize,
    pub l0_ttl_secs: u64,
    pub l1_ttl_secs: u64,
    pub max_l0_entries: usize,
    pub max_l1_entries: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsrsConfig {
    pub default_difficulty: f32,
    pub default_stability_days: f32,
    pub w: [f32; 19],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MctsConfig {
    pub exploration_constant: f32,
    pub max_rollouts: usize,
    pub max_depth: usize,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            server: ServerConfig {
                host: "0.0.0.0".to_string(),
                port: 8080,
                static_dir: PathBuf::from("static"),
            },
            models: vec![ModelDef {
                id: "local-llama".to_string(),
                name: "Local Llama.cpp".to_string(),
                model_type: ModelType::Chat,
                provider: "llama.cpp".to_string(),
                base_url: Some("http://127.0.0.1:8081".to_string()),
                api_key: None,
                model_name: Some("default".to_string()),
                tags: vec!["fast".to_string(), "local".to_string()],
                priority: 10,
            }],
            cache: CacheConfig {
                ngram_n: 3,
                l0_ttl_secs: 300,
                l1_ttl_secs: 3600,
                max_l0_entries: 1024,
                max_l1_entries: 8192,
            },
            fsrs: FsrsConfig {
                default_difficulty: 5.0,
                default_stability_days: 1.0,
                w: [
                    0.4, 0.6, 2.4, 5.8, 4.93, 0.94, 0.86, 0.01, 1.49, 0.14, 0.94, 2.18, 0.05, 0.34,
                    1.26, 0.29, 2.61, 0.17, 0.0,
                ],
            },
            mcts: MctsConfig {
                exploration_constant: 1.41,
                max_rollouts: 50,
                max_depth: 10,
            },
        }
    }
}

impl AppConfig {
    pub fn load(path: &str) -> Self {
        match std::fs::read_to_string(path) {
            Ok(content) => match serde_json::from_str(&content) {
                Ok(config) => config,
                Err(e) => {
                    tracing::warn!("failed to parse config at {path}: {e}, using defaults");
                    Self::default()
                }
            },
            Err(e) => {
                tracing::warn!("cannot read config at {path}: {e}, using defaults");
                Self::default()
            }
        }
    }

    pub fn save(&self, path: &str) -> crate::error::Result<()> {
        let content = serde_json::to_string_pretty(self)?;
        std::fs::write(path, content)?;
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct AppState {
    pub config: Arc<parking_lot::RwLock<AppConfig>>,
    pub flow_engine: Arc<super::flow::engine::FlowEngine>,
    pub model_registry: Arc<super::models::registry::ModelRegistry>,
    pub ngram_cache: Arc<super::cache::ngram::NgramCache>,
    pub fsrs_oracle: Arc<super::fsrs::oracle::FsrsOracle>,
    pub mcts_tree: Arc<parking_lot::RwLock<super::mcts::tree::MctsTree>>,
    pub stage_router: Arc<super::pipeline::stage_router::StageRouter>,
    /// Default execution mode (FAST or DEEP). Set from CLI --deep flag.
    pub execution_mode: Arc<parking_lot::RwLock<super::time_budget::ExecutionMode>>,
}
