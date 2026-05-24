//! agent4 — Dify-like Visual Model Connector.
//!
//! Binary entry point. Use subcommands:
//!   agent4 init           — scaffold config directory with defaults
//!   agent4 serve          — start the HTTP API server
//!   agent4 ask "query"    — single-shot question answering

use std::sync::Arc;

use axum::{
    routing::{get, post},
    Router,
};
use clap::{Parser, Subcommand};
use tower_http::cors::CorsLayer;
use tower_http::services::ServeDir;
use tracing_subscriber::EnvFilter;

use agent4::api::{handlers, openai, ws};
use agent4::cache::intent_normalizer::IntentNormalizer;
use agent4::cache::ngram::NgramCache;
use agent4::config::{AppConfig, AppState};
use agent4::flow::engine::FlowEngine;
use agent4::fsrs::oracle::FsrsOracle;
use agent4::mcts::tree::{MctsTree, MctsTreeConfig};
use agent4::models::auto_think::AutoThink;
use agent4::models::registry::{ChatMessage, ModelRegistry};
use agent4::pipeline::stage_router::StageRouter;

#[derive(Parser)]
#[command(
    name = "agent4",
    about = "Dify-like Visual Model Connector with FSRS + MCTS"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Start the HTTP API server
    Serve {
        /// Enable DEEP mode (30s deadline instead of FAST 3s)
        #[arg(short, long)]
        deep: bool,
        /// Config file path
        #[arg(short, long, default_value = "config/app.json")]
        config: String,
        /// Bind port (overrides config)
        #[arg(short = 'P', long, default_value_t = 0)]
        port: u16,
        /// Bind address (overrides config)
        #[arg(short = 'H', long)]
        host: Option<String>,
    },
    /// Ask a single question — FSRS Oracle checks cache, then calls the model
    Ask {
        /// Your question
        query: String,
        /// Show the FSRS Oracle decision chain
        #[arg(short, long)]
        verbose: bool,
        /// Use DEEP mode (full pipeline with more directions, up to 30s)
        #[arg(short, long)]
        deep: bool,
    },
    /// Initialize the working directory with default configuration
    Init {
        /// Overwrite existing files
        #[arg(short, long)]
        force: bool,
        /// Target root directory (default: current directory)
        #[arg(short, long, default_value = ".")]
        dir: String,
    },
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let cli = Cli::parse();

    match cli.command {
        Commands::Serve {
            deep,
            config,
            port,
            host,
        } => run_server(&config, deep, port, host).await,
        Commands::Ask {
            query,
            verbose,
            deep,
        } => run_ask(query, verbose, deep).await,
        Commands::Init { force, dir } => run_init(&dir, force),
    }
}

// ── Server ──────────────────────────────────────────────────

/// Shared initialisation: load config + build all shared state.
fn build_state(config_path: &str, deep: bool) -> Arc<AppState> {
    let config = AppConfig::load(config_path);
    let config = Arc::new(parking_lot::RwLock::new(config));

    let model_registry = Arc::new(ModelRegistry::new());
    {
        let cfg = config.read();
        model_registry.register_many(cfg.models.clone());
    }

    let ngram_cache = Arc::new(NgramCache::new(
        config.read().cache.ngram_n,
        config.read().cache.l0_ttl_secs,
        config.read().cache.l1_ttl_secs,
        config.read().cache.max_l0_entries,
        config.read().cache.max_l1_entries,
    ));

    let intent_normalizer = Arc::new(parking_lot::RwLock::new(IntentNormalizer::new(
        256, 0.1, 0.88,
    )));

    let auto_think = Arc::new(parking_lot::RwLock::new(AutoThink::new()));

    let fsrs_oracle = Arc::new(FsrsOracle::new(config.read().fsrs.w));

    let mcts_tree = Arc::new(parking_lot::RwLock::new(MctsTree::new(
        "agent4_root",
        MctsTreeConfig {
            exploration_constant: config.read().mcts.exploration_constant,
            max_rollouts: config.read().mcts.max_rollouts,
            max_depth: config.read().mcts.max_depth,
        },
    )));

    let stage_router = Arc::new(StageRouter::new(
        ngram_cache.clone(),
        intent_normalizer.clone(),
        auto_think.clone(),
        fsrs_oracle.clone(),
        model_registry.clone(),
    ));

    let flow_engine = Arc::new(FlowEngine::new(
        stage_router.clone(),
        model_registry.clone(),
        mcts_tree.clone(),
    ));

    Arc::new(AppState {
        config: config.clone(),
        flow_engine,
        model_registry,
        ngram_cache,
        fsrs_oracle,
        mcts_tree,
        stage_router,
        execution_mode: Arc::new(parking_lot::RwLock::new(if deep {
            agent4::time_budget::ExecutionMode::Deep
        } else {
            agent4::time_budget::ExecutionMode::Fast
        })),
    })
}

fn build_router(state: Arc<AppState>) -> Router {
    let api = Router::new()
        .route(
            "/api/flows",
            get(handlers::list_flows).post(handlers::create_flow),
        )
        .route(
            "/api/flows/{id}",
            get(handlers::get_flow)
                .put(handlers::update_flow)
                .delete(handlers::delete_flow),
        )
        .route("/api/flows/{id}/export", get(handlers::export_flow))
        .route("/api/flows/import", post(handlers::import_flow))
        .route("/api/flows/templates", get(handlers::list_templates))
        .route(
            "/api/flows/from-template/{name}",
            post(handlers::create_flow_from_template),
        )
        // Task management
        .route(
            "/api/task/projects",
            get(handlers::list_task_projects).post(handlers::create_task_project),
        )
        .route(
            "/api/task/projects/{project_id}",
            get(handlers::get_task_project).delete(handlers::delete_task_project),
        )
        .route(
            "/api/task/projects/{project_id}/tasks",
            post(handlers::add_task),
        )
        .route(
            "/api/task/projects/{project_id}/tasks/{task_id}",
            post(handlers::update_task_status),
        )
        .route("/api/flows/{id}/execute", post(handlers::execute_flow))
        .route(
            "/api/flows/{id}/execute/stream",
            post(handlers::execute_flow_stream),
        )
        .route(
            "/api/flows/{flow_id}/executions/{exec_id}",
            get(handlers::get_execution),
        )
        .route(
            "/api/models",
            get(handlers::list_models).post(handlers::register_model),
        )
        .route(
            "/api/models/{id}",
            get(handlers::get_model).delete(handlers::delete_model),
        )
        .route(
            "/api/mcts/tree",
            get(handlers::get_mcts_tree).post(handlers::mcts_action),
        )
        .route("/api/fsrs/stats", get(handlers::get_fsrs_stats))
        .route("/api/cache/stats", get(handlers::get_cache_stats))
        .route("/api/health", get(handlers::health))
        .route("/ws", get(ws::ws_handler))
        // OpenAI compatible
        .route("/v1/chat/completions", post(openai::chat_completions))
        .with_state(state);

    api.layer(CorsLayer::permissive())
}

async fn run_server(config_path: &str, deep: bool, cli_port: u16, cli_host: Option<String>) {
    let state = build_state(config_path, deep);

    // CLI args override config
    if cli_port != 0 {
        state.config.write().server.port = cli_port;
    }
    if let Some(host) = &cli_host {
        state.config.write().server.host = host.clone();
    }

    if deep {
        tracing::info!("server starting in DEEP mode (30s deadline)");
    }
    let api = build_router(state.clone());

    let static_dir = state.config.read().server.static_dir.clone();
    let app = Router::new()
        .merge(api)
        .fallback_service(ServeDir::new(static_dir));

    let addr = format!(
        "{}:{}",
        state.config.read().server.host,
        state.config.read().server.port
    );

    tracing::info!(
        "agent4 starting on {}:{}",
        state.config.read().server.host,
        state.config.read().server.port
    );
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .expect("failed to bind TCP listener");
    tracing::info!("listening on {addr}");

    axum::serve(listener, app)
        .await
        .expect("server exited with error");
}

// ── Ask (single-shot CLI) ───────────────────────────────────

async fn run_ask(query: String, verbose: bool, deep: bool) {
    let state = build_state("config/app.json", deep);
    let q = query.trim();

    if verbose {
        eprintln!("[MODE] {}", if deep { "DEEP (30s)" } else { "FAST (3s)" });
    }

    // 1. Check cache via StageRouter
    let stage = state.stage_router.decide(q).await;

    if let Some(cached) = &stage.cached_response {
        if verbose {
            eprintln!("[CACHE] {:?} HIT — returned", stage.cache_hit);
        }
        println!("{cached}");
        return;
    }

    if verbose {
        eprintln!(
            "[STAGE-0] {:?} — scenario={} difficulty={:.1} cold_start={}",
            stage.action, stage.scenario, stage.estimated_difficulty, stage.is_cold_start
        );
    }

    // 2. Find a chat model
    let models = state.model_registry.list();
    let chat_model = models
        .iter()
        .find(|m| m.model_type == "chat")
        .or_else(|| models.first());

    let model_id = match chat_model {
        Some(m) => m.id.clone(),
        None => {
            eprintln!(
                "error: no chat model registered — use POST /api/models or edit config/app.json"
            );
            std::process::exit(1);
        }
    };

    if verbose {
        eprintln!("[MODEL] calling {model_id} …");
    }

    // 3. Call model
    let mode = if deep {
        agent4::time_budget::ExecutionMode::Deep
    } else {
        agent4::time_budget::ExecutionMode::Fast
    };
    let max_tokens = match mode {
        agent4::time_budget::ExecutionMode::Deep => 4096,
        agent4::time_budget::ExecutionMode::Fast => 1024,
    };
    let messages = vec![ChatMessage::user(q)];
    match state
        .model_registry
        .chat_completion(&model_id, &messages, 0.7, max_tokens)
        .await
    {
        Ok(answer) => {
            if verbose {
                eprintln!("[MODEL] response received ({} chars)", answer.len());
            }

            // Cache writeback — next identical query hits C0
            if !answer.is_empty() {
                state.ngram_cache.set(q, answer.clone(), "agent4");
            }
            println!("{answer}");
        }
        Err(e) => {
            eprintln!("error: {e}");
            eprintln!(
                "hint: is the model server running? Check config/app.json or set API credentials."
            );
            std::process::exit(1);
        }
    }
}

// ── Init (scaffold config directory) ────────────────────────

/// Embedded flow templates so `init` works from anywhere.
const TEMPLATE_CODE_REVIEW: &str = include_str!("../config/flows/code-review.json");
const TEMPLATE_QA: &str = include_str!("../config/flows/qa.json");
const TEMPLATE_SEARCH_ENHANCED: &str = include_str!("../config/flows/search-enhanced.json");
const TEMPLATE_TRANSLATE: &str = include_str!("../config/flows/translate.json");

fn run_init(root: &str, force: bool) {
    use std::path::PathBuf;

    let root = PathBuf::from(root);
    let config_dir = root.join("config");
    let flows_dir = config_dir.join("flows");
    let static_dir = root.join("static");
    let app_json = config_dir.join("app.json");

    /// Helper: create dir if missing, print status.
    macro_rules! ensure_dir {
        ($dir:expr) => {
            if !$dir.exists() {
                std::fs::create_dir_all(&$dir).unwrap_or_else(|e| {
                    eprintln!("error: cannot create {}: {e}", $dir.display());
                    std::process::exit(1);
                });
                println!("  create  {}/", $dir.display());
            } else {
                println!("  exists  {}/", $dir.display());
            }
        };
    }

    /// Helper: write a file unless it exists (and force is false).
    macro_rules! write_file {
        ($path:expr, $content:expr) => {{
            let p: PathBuf = $path;
            if p.exists() && !force {
                println!(
                    "  skip    {} (already exists, use --force to overwrite)",
                    p.display()
                );
            } else {
                let existed = p.exists();
                std::fs::write(&p, $content).unwrap_or_else(|e| {
                    eprintln!("error: cannot write {}: {e}", p.display());
                    std::process::exit(1);
                });
                if existed {
                    println!("  overwrite {}", p.display());
                } else {
                    println!("  create  {}", p.display());
                }
            }
        }};
    }

    println!("agent4 init — scaffold config under {}", root.display());
    println!();

    // 1. Create directories
    ensure_dir!(config_dir);
    ensure_dir!(flows_dir);
    ensure_dir!(static_dir);

    // 2. Write config/app.json (use AppConfig::default serialized)
    let default_config = AppConfig::default();
    let config_json = serde_json::to_string_pretty(&default_config).unwrap();
    write_file!(app_json, config_json);

    // 3. Write flow templates
    write_file!(flows_dir.join("code-review.json"), TEMPLATE_CODE_REVIEW);
    write_file!(flows_dir.join("qa.json"), TEMPLATE_QA);
    write_file!(flows_dir.join("search-enhanced.json"), TEMPLATE_SEARCH_ENHANCED);
    write_file!(flows_dir.join("translate.json"), TEMPLATE_TRANSLATE);

    println!();
    println!("Done! Start the server with:");
    println!("  agent4 serve");
    println!();
    println!("Or ask a single question:");
    println!("  agent4 ask \"hello\"");
}
