//! agent4 — Dify-like Visual Model Connector
//!
//! A visual flow engine that connects LLM models, embeddings, caches,
//! routers, and MCTS decision trees into executable DAG pipelines.
//!
//! # Architecture
//!
//! ```text
//! Request → Stage-0 (C0/C0.5/C1 cache) → Stage-1 (preheat) →
//!           Stage-2 (FAST/DEEP generation) → Stage-3 (post-process) → Response
//! ```
//!
//! # Modules
//!
//! - `flow` — DAG execution engine with topological layer scheduling
//! - `cache` — C0/C1 ngram cache + C0.5 intent normalizer
//! - `fsrs` — FSRS Oracle: zero-inference decision + KNN difficulty
//! - `mcts` — MCTS decision tree
//! - `models` — Model registry (chat/embed/rerank)
//! - `embed` — Embedding registry
//! - `api` — Axum HTTP handlers
//! - `config` — AppConfig + AppState
//! - `error` — Agent4Error + Result alias
//! - `time_budget` — TimeBudget hard deadline controller

pub mod api;
pub mod cache;
pub mod config;
pub mod embed;
pub mod error;
pub mod flow;
pub mod fsrs;
pub mod mcts;
pub mod models;
pub mod pipeline;
pub mod task;
pub mod time_budget;
pub mod utils;
