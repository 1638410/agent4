//! WebSocket handler — real-time event stream.
//!
//! Pushes FSRS stats and MCTS tree snapshots on connect and periodically.

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::IntoResponse;
use std::sync::Arc;

use crate::config::AppState;

pub async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_socket(socket, state))
}

async fn handle_socket(mut socket: WebSocket, state: Arc<AppState>) {
    // Send initial state on connect
    let _ = send_stats(&mut socket, &state).await;
    let _ = send_mcts(&mut socket, &state).await;

    // Heartbeat + periodic updates
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(5));
    loop {
        tokio::select! {
            msg = socket.recv() => {
                match msg {
                    Some(Ok(Message::Text(t))) => {
                        if t == "stats" {
                            let _ = send_stats(&mut socket, &state).await;
                        } else if t == "mcts" {
                            let _ = send_mcts(&mut socket, &state).await;
                        } else if t == "ping" {
                            let _ = socket.send(Message::Text("pong".into())).await;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    _ => {}
                }
            }
            _ = tick.tick() => {
                // Periodic heartbeat
                if socket.send(Message::Text("heartbeat".into())).await.is_err() {
                    break;
                }
            }
        }
    }
}

async fn send_stats(socket: &mut WebSocket, state: &Arc<AppState>) -> Result<(), axum::Error> {
    let cache = state.ngram_cache.stats();
    let fsrs = state.fsrs_oracle.stats();
    let payload = serde_json::json!({
        "type": "stats",
        "cache": {
            "l0_hits": cache.l0_hits,
            "l1_hits": cache.l1_hits,
            "l0_entries": cache.l0_entries,
            "l1_entries": cache.l1_entries,
            "hit_rate": cache.hit_rate,
        },
        "fsrs": {
            "total_decisions": fsrs.total_decisions,
            "cache_hits": fsrs.cache_hits,
            "hit_rate": fsrs.hit_rate,
            "node_count": fsrs.node_count,
        },
    });
    socket.send(Message::Text(payload.to_string())).await
}

async fn send_mcts(socket: &mut WebSocket, state: &Arc<AppState>) -> Result<(), axum::Error> {
    let vis = {
        let tree = state.mcts_tree.read();
        tree.visualization_data()
    }; // lock released here, before await
    let payload = serde_json::json!({
        "type": "mcts",
        "nodes": vis.nodes,
        "edges": vis.edges,
        "root_id": vis.root_id,
    });
    socket.send(Message::Text(payload.to_string())).await
}
